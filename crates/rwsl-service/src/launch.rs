//! Launching a process inside a WSL distribution — the replacement for the
//! `wsl.exe -d <distro> -- <command>` path.
//!
//! Flow (identical to what `wsl.exe` / `SvcComm::LaunchProcess` does):
//!
//! 1. `CreateLxProcess` on `ILxssUserSession` with the command line, working
//!    directory, environment block and the type of our standard handles.
//! 2. For WSL 2 the service starts the process inside the utility VM and
//!    returns **socket handles** (`std_in`, `std_out`, `std_err`, `control`,
//!    `interop`) instead of a process handle.
//! 3. Relay threads pump bytes between those sockets and our own standard
//!    handles; the `control` socket carries terminal-resize messages
//!    (`LxInitMessageWindowSizeChanged`).
//! 4. The `interop` socket carries `MESSAGE_HEADER`-framed messages:
//!    `LxInitMessageExitStatus` (type 9), whose 4-byte payload is the Linux
//!    exit code (we echo it back as an acknowledgement), and
//!    `LxInitMessageCreateProcessUtilityVm` (type 8), a request from the guest
//!    to run a Windows `.exe` — handed off to `interop.rs`.
//!
//! For WSL 1 the service returns a real process handle; we wait on it and
//! decode the wait status (`WIFEXITED` → `status >> 8`).

use core::ffi::c_void;
use std::ptr::null_mut;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread;
use std::time::Duration;

use rwsl_core::guid::Guid;

use crate::com::{CreateLxProcessRequest, LxProcessHandles, LxssHandleInfo, LxssStdHandles, UserSession};
use crate::console::{size_of, ConsoleGuard};
use crate::error::Error;
use crate::handle::{is_console_handle, std_handle, OwnedHandle, RawHandle};
use crate::strings::{current_directory, environment_block, expand_environment};
use crate::win32::*;

const LXSS_HANDLE_CONSOLE: i32 = 0;
const LXSS_HANDLE_INPUT: i32 = 1;
const LXSS_HANDLE_OUTPUT: i32 = 2;
const LXSS_HANDLE_USE_CONSOLE: u32 = 0;

/// `LXSS_CREATE_INSTANCE_FLAGS_*` — the bit field passed as `Flags` to
/// `CreateLxProcess` (and `CreateInstance`). Note that `wsl.exe`'s own
/// `LXSS_LAUNCH_FLAG_*` values are client-side only; before calling the
/// service it converts them into these instance flags (`svccomm.cpp`,
/// `LaunchProcess`). The meanings below were verified against WSL 3.0.1.0:
/// `0x2` (OPEN_EXISTING) → `E_NOT_SET` when the distro is not running,
/// `0x4` (IGNORE_CLIENT) → accepted, `0x8` (USE_SYSTEM_DISTRO) → jumps into
/// the WSLg system distro, `0x10` (SHELL_LOGIN) → `E_INVALIDARG` if a
/// filename is given and `-bash` (login shell) when none is.
const CREATE_INSTANCE_ALLOW_FS_UPGRADE: u32 = 0x1;
const CREATE_INSTANCE_SHELL_LOGIN: u32 = 0x10;
/// `LXSS_CREATE_INSTANCE_FLAGS_USE_SYSTEM_DISTRO`: run inside the hidden WSLg
/// system distribution (`wsl --system`) regardless of the target GUID.
const CREATE_INSTANCE_USE_SYSTEM_DISTRO: u32 = 0x8;

/// `LX_MESSAGE_TYPE` values from `src/shared/inc/lxinitshared.h`.
const LX_INIT_MESSAGE_CREATE_PROCESS_UTILITY_VM: u32 = 8;
const LX_INIT_MESSAGE_EXIT_STATUS: u32 = 9;
const LX_INIT_MESSAGE_WINDOW_SIZE_CHANGED: u32 = 10;

/// Special Linux exit codes the service uses to report errors.
const LX_INIT_USER_NOT_FOUND: i32 = 67;
const LX_INIT_TTY_LIMIT: i32 = 87;

/// What to run inside the distribution.
#[derive(Debug, Clone, Default)]
pub struct LaunchRequest {
    /// Target distribution; `None` → the default distribution.
    pub distro: Option<Guid>,
    /// Executable name (argv[0]). `None` → the user's default shell.
    pub filename: Option<String>,
    /// argv including argv[0]. Empty → interactive default shell.
    pub args: Vec<String>,
    /// Run as this user (`-u`); `None` → the distribution's default user.
    pub user: Option<String>,
    /// Working directory in Linux form (`/home/me` or `~`); `None` → inherit
    /// the Windows current directory (translated by the guest).
    pub linux_cwd: Option<String>,
    /// Start the default shell as a login shell (`--shell-type login`).
    pub shell_login: bool,
    /// Run in the hidden WSLg system distribution (`--system`). Overrides the
    /// target distribution, like `wsl.exe --system`.
    pub system: bool,
}

/// Runs the request and returns the process exit code.
pub fn launch(req: &LaunchRequest) -> Result<i32, Error> {
    // An empty `--user ""` must not fall back to the distribution's default
    // user: wsl.exe reports WSL_E_USER_NOT_FOUND for it.
    if req.user.as_deref() == Some("") {
        return Err(Error::msg(
            "the specified user does not exist inside the distribution",
        ));
    }
    let session = UserSession::connect()?;
    let console = ConsoleGuard::enter();

    let stdin = std_handle(STD_INPUT_HANDLE);
    let stdout = std_handle(STD_OUTPUT_HANDLE);
    let stderr = std_handle(STD_ERROR_HANDLE);

    let stdin_is_console = stdin.map(|h| is_console_handle(&h)).unwrap_or(false);
    let stdout_is_console = stdout.map(|h| is_console_handle(&h)).unwrap_or(false);
    let stderr_is_console = stderr.map(|h| is_console_handle(&h)).unwrap_or(false);

    let std_handles = LxssStdHandles {
        std_in: LxssHandleInfo {
            handle: if stdin_is_console { LXSS_HANDLE_USE_CONSOLE } else { handle_to_u32(stdin) },
            handle_type: if stdin_is_console { LXSS_HANDLE_CONSOLE } else { LXSS_HANDLE_INPUT },
        },
        std_out: LxssHandleInfo {
            handle: if stdout_is_console { LXSS_HANDLE_USE_CONSOLE } else { handle_to_u32(stdout) },
            handle_type: if stdout_is_console { LXSS_HANDLE_CONSOLE } else { LXSS_HANDLE_OUTPUT },
        },
        std_err: LxssHandleInfo {
            handle: if stderr_is_console { LXSS_HANDLE_USE_CONSOLE } else { handle_to_u32(stderr) },
            handle_type: if stderr_is_console { LXSS_HANDLE_CONSOLE } else { LXSS_HANDLE_OUTPUT },
        },
    };

    let (columns, rows) = console.window_size();
    let cwd = match &req.linux_cwd {
        Some(linux) => Some(linux.clone()),
        None => current_directory(),
    };
    let nt_path = expand_environment("%PATH%");
    let environment = environment_block();

    let mut flags = CREATE_INSTANCE_ALLOW_FS_UPGRADE;
    if req.shell_login {
        flags |= CREATE_INSTANCE_SHELL_LOGIN;
    }
    if req.system {
        flags |= CREATE_INSTANCE_USE_SYSTEM_DISTRO;
    }

    // When no command is given wsl.exe first calls CreateInstance so that a
    // pending filesystem upgrade surfaces before CreateLxProcess.
    if req.args.is_empty() {
        session.create_instance(req.distro.as_ref(), CREATE_INSTANCE_ALLOW_FS_UPGRADE)?;
    }

    let proc = session.create_lx_process(&CreateLxProcessRequest {
        distro: req.distro.as_ref(),
        filename: req.filename.as_deref(),
        args: &req.args,
        cwd: cwd.as_deref(),
        nt_path: nt_path.as_deref(),
        environment: Some(&environment),
        username: req.user.as_deref(),
        columns,
        rows,
        console_handle: nt_console_handle(),
        std_handles,
        flags,
    })?;

    let code = if let Some(process) = proc.process.as_ref() {
        // WSL 1: the service returns a real LX process handle.
        wait_wsl1_process(process)?
    } else {
        run_vm_mode(proc, stdin, stdout, stderr, stdout_is_console, console.output_handle())?
    };

    // Restore console modes/code pages before returning.
    drop(console);

    if code == LX_INIT_USER_NOT_FOUND {
        return Err(Error::msg("the specified user does not exist inside the distribution"));
    }
    if code == LX_INIT_TTY_LIMIT {
        return Err(Error::msg("too many terminals are attached to the distribution"));
    }
    Ok(code)
}

fn handle_to_u32(h: Option<RawHandle>) -> u32 {
    h.map(|h| h.raw() as usize as u32).unwrap_or(0)
}

/// The console handle `wsl.exe` passes: `PEB->ProcessParameters->ConsoleHandle`
/// (`Reserved2[0]` in older SDK headers). Returns 0 when unavailable.
fn nt_console_handle() -> u32 {
    #[cfg(target_pointer_width = "64")]
    unsafe {
        let peb: *const u8;
        std::arch::asm!("mov {}, gs:[0x60]", out(reg) peb, options(nostack, readonly));
        if peb.is_null() {
            return 0;
        }
        let params = *(peb.add(0x20) as *const *const u8);
        if params.is_null() {
            return 0;
        }
        let console = *(params.add(0x10) as *const usize);
        console as u32
    }
    #[cfg(not(target_pointer_width = "64"))]
    {
        0
    }
}

/// `LXBUS_IPC_LX_PROCESS_IOCTL_WAIT_FOR_TERMINATION` from `lxbusapi.h`:
/// `CTL_CODE(FILE_DEVICE_UNKNOWN, 52, METHOD_NEITHER, FILE_ANY_ACCESS)`.
const IOCTL_LXBUS_WAIT_FOR_TERMINATION: u32 = 0x0022_00D3;

/// WSL 1: wait for the returned LX process handle to terminate and decode
/// its wait status.
///
/// The handle is not a regular Win32 process handle: `wsl.exe` waits on it by
/// issuing the lxbus IOCTL `LxBusClientWaitForLxProcess` (`lxssbusclient.cpp`)
/// with a 4-byte union — `Input.TimeoutMs` going in, `Output.ExitStatus`
/// coming back. `WaitForSingleObject` on this handle blocks forever.
fn wait_wsl1_process(process: &OwnedHandle) -> Result<i32, Error> {
    // union LXBUS_IPC_LX_PROCESS_WAIT_FOR_TERMINATION_PARAMETERS (4 bytes),
    // used as both the input and the output buffer.
    let mut parameters: u32 = INFINITE;
    let mut returned: u32 = 0;
    let ok = unsafe {
        DeviceIoControl(
            process.raw(),
            IOCTL_LXBUS_WAIT_FOR_TERMINATION,
            &parameters as *const u32 as *const c_void,
            4,
            &mut parameters as *mut u32 as *mut c_void,
            4,
            &mut returned,
            null_mut(),
        )
    };
    if ok == 0 {
        return Err(Error::last_win32("DeviceIoControl(LxBusClientWaitForLxProcess)"));
    }
    let status = parameters as i32;
    // LXSS_WIFEXITED(status) → LXSS_WEXITSTATUS(status)
    if status & 0x7f == 0 {
        Ok(status >> 8)
    } else {
        Ok(status)
    }
}

/// WSL 2: sit on the interop channel until the exit-status message arrives
/// while relay threads pump stdin/stdout/stderr.
fn run_vm_mode(
    proc: LxProcessHandles,
    stdin: Option<RawHandle>,
    stdout: Option<RawHandle>,
    stderr: Option<RawHandle>,
    stdout_is_console: bool,
    conout: Option<RawHandle>,
) -> Result<i32, Error> {
    let LxProcessHandles { std_in, std_out, std_err, control, interop, instance_id, .. } = proc;

    let out_thread = std_out.map(|sock| thread::spawn(move || relay_socket_to_handle(&sock, stdout)));
    let err_thread = std_err.map(|sock| thread::spawn(move || relay_socket_to_handle(&sock, stderr)));
    let in_thread = std_in.map(|sock| thread::spawn(move || relay_handle_to_socket(stdin, &sock)));

    let stop = Arc::new(AtomicBool::new(false));
    let control = control.map(Arc::new);
    let resize_thread = match (&control, conout, stdout_is_console) {
        (Some(ctl), Some(conout), true) => {
            let ctl = Arc::clone(ctl);
            let stop = Arc::clone(&stop);
            Some(thread::spawn(move || watch_console_resize(ctl.borrow(), conout, stop)))
        }
        _ => None,
    };

    let code = match interop.as_ref() {
        Some(channel) => read_exit_code(channel, instance_id),
        None => Ok(1),
    };

    stop.store(true, Ordering::SeqCst);

    if let Some(t) = out_thread {
        let _ = t.join();
    }
    if let Some(t) = err_thread {
        let _ = t.join();
    }
    if let Some(t) = resize_thread {
        let _ = t.join();
    }
    // The stdin thread blocks on console input and is intentionally detached:
    // it ends with the process. The control channel is dropped only now —
    // closing it earlier tears down the in-VM relay.
    drop(in_thread);
    drop(control);

    code
}

fn read_exit_code(channel: &OwnedHandle, instance_id: Guid) -> Result<i32, Error> {
    loop {
        let mut header = [0u8; 16];
        if !read_exact(channel, &mut header)? {
            // Channel closed without an exit-status message.
            return Ok(1);
        }
        let msg_type = u32::from_le_bytes([header[0], header[1], header[2], header[3]]);
        let size = u32::from_le_bytes([header[4], header[5], header[6], header[7]]);
        if !(16..=16 * 1024 * 1024).contains(&size) {
            return Err(Error::msg("malformed message on the WSL interop channel"));
        }
        let mut body = vec![0u8; size as usize - 16];
        if !read_exact(channel, &mut body)? {
            return Ok(1);
        }

        match msg_type {
            LX_INIT_MESSAGE_EXIT_STATUS => {
                if body.len() < 4 {
                    return Err(Error::msg("truncated exit-status message on the WSL interop channel"));
                }
                let code = i32::from_le_bytes([body[0], body[1], body[2], body[3]]);
                // Echo the message back; the guest waits for this acknowledgement.
                let mut echo = Vec::with_capacity(header.len() + body.len());
                echo.extend_from_slice(&header);
                echo.extend_from_slice(&body);
                let _ = channel.write_all(&echo);
                return Ok(code);
            }
            LX_INIT_MESSAGE_CREATE_PROCESS_UTILITY_VM => {
                // Windows interop request (a Linux process is executing a
                // .exe): hand the full message (header + body) to a worker
                // thread, which connects back to the guest's vsock port and
                // launches the Windows process. The main loop keeps waiting
                // for the Linux process's exit status.
                let mut full = Vec::with_capacity(header.len() + body.len());
                full.extend_from_slice(&header);
                full.extend_from_slice(&body);
                crate::interop::handle_vm_interop(instance_id, full);
            }
            _ => {}
        }
    }
}

/// Reads exactly `buf.len()` bytes. Returns `Ok(false)` on a clean EOF before
/// any byte was read; a partial message is an error.
fn read_exact(h: &OwnedHandle, buf: &mut [u8]) -> Result<bool, Error> {
    let mut filled = 0usize;
    while filled < buf.len() {
        match h.read(&mut buf[filled..]) {
            Ok(0) => {
                if filled == 0 {
                    return Ok(false);
                }
                return Err(Error::msg("truncated message on the WSL interop channel"));
            }
            Ok(n) => filled += n,
            Err(e) => return Err(Error::msg(format!("interop channel read failed: {e}"))),
        }
    }
    Ok(true)
}

/// Copies everything from a service socket to one of our standard handles.
fn relay_socket_to_handle(sock: &OwnedHandle, out: Option<RawHandle>) {
    let mut buf = [0u8; 32 * 1024];
    loop {
        match sock.read(&mut buf) {
            Ok(0) | Err(_) => break,
            Ok(n) => {
                if let Some(out) = out {
                    if out.write_all(&buf[..n]).is_err() {
                        break;
                    }
                }
                // No destination: keep draining so the guest never blocks.
            }
        }
    }
}

/// Copies everything from one of our standard handles to the service socket.
/// When the input reaches EOF the socket is closed by the caller (dropping
/// `sock`), which makes the guest see EOF on its stdin.
fn relay_handle_to_socket(input: Option<RawHandle>, sock: &OwnedHandle) {
    let Some(input) = input else { return };
    let mut buf = [0u8; 4096];
    loop {
        match input.read(&mut buf) {
            Ok(0) | Err(_) => break,
            Ok(n) => {
                if sock.write_all(&buf[..n]).is_err() {
                    break;
                }
            }
        }
    }
}

/// Polls the console window size and forwards changes to the guest via the
/// control channel as `LxInitMessageWindowSizeChanged` messages.
fn watch_console_resize(control: RawHandle, conout: RawHandle, stop: Arc<AtomicBool>) {
    let mut last = size_of(conout);
    while !stop.load(Ordering::Relaxed) {
        thread::sleep(Duration::from_millis(200));
        if stop.load(Ordering::Relaxed) {
            break;
        }
        let now = size_of(conout);
        if now != last {
            last = now;
            // struct LX_INIT_WINDOW_SIZE_CHANGED {
            //     MESSAGE_HEADER Header;        // 16 bytes: type, size, txn id, txn step
            //     unsigned short Rows;          // offset 16
            //     unsigned short Columns;       // offset 18
            // } — sizeof == 20
            let mut msg = [0u8; 20];
            msg[0..4].copy_from_slice(&LX_INIT_MESSAGE_WINDOW_SIZE_CHANGED.to_le_bytes());
            msg[4..8].copy_from_slice(&20u32.to_le_bytes());
            msg[16..18].copy_from_slice(&(now.1 as u16).to_le_bytes());
            msg[18..20].copy_from_slice(&(now.0 as u16).to_le_bytes());
            if control.write_all(&msg).is_err() {
                break;
            }
        }
    }
}
