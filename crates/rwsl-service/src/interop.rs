//! Windows interop for WSL 2: running `.exe` files from inside a distribution.
//!
//! When a Linux process executes a PE binary the guest's `binfmt_misc` helper
//! sends a `LxInitMessageCreateProcessUtilityVm` message over the interop
//! channel and listens on a vsock port. This is the reverse path of
//! `src/windows/common/interop.cpp` (`CreateProcessVmMode`):
//!
//! 1. Parse the message (application name, Windows command line, working
//!    directory, environment delta, console size, vsock port).
//! 2. Connect four Hyper-V sockets to `(VmId, port)`: stdin, stdout, stderr
//!    and control (responses + exit status). `VmId` is the instance id
//!    returned by `CreateLxProcess`.
//! 3. Launch the process:
//!    * **Pipe mode** (not a terminal): create anonymous pipes as the child's
//!      std handles and relay bytes between those pipes and the sockets, then
//!      `CreateProcessW(..., CREATE_UNICODE_ENVIRONMENT | CREATE_NO_WINDOW)`.
//!    * **ConPTY mode** (`CreatePseudoconsole = true`, i.e. the Linux command
//!      was started on a tty with a non-zero window size): hand the stdin and
//!      stdout sockets straight to `CreatePseudoConsole`, pass the pseudoconsole
//!      to the child through `STARTUPINFOEXW` (`PROC_THREAD_ATTRIBUTE_PSEUDOCONSOLE`)
//!      with `EXTENDED_STARTUPINFO_PRESENT`; the child then renders a real
//!      Windows console over the tty.
//! 4. Send `LxInitMessageCreateProcessResponse` (with the negated errno on
//!    failure, and the GUI-application flag when the image subsystem is GUI).
//! 5. Wait for the process. In ConPTY mode the control socket also carries
//!    `LxInitMessageWindowSizeChanged` messages while the child runs; each one
//!    is forwarded to `ResizePseudoConsole`. When the process exits,
//!    `ClosePseudoConsole` flushes pending output, then send
//!    `LxInitMessageExitStatus`.
//!
//! The worker runs on its own thread so the main interop loop in `launch.rs`
//! can keep waiting for the Linux process to finish.

use core::ffi::c_void;
use std::collections::BTreeMap;
use std::ptr::null_mut;
use std::sync::{Arc, Mutex};
use std::thread;

use rwsl_core::guid::Guid;

use crate::handle::OwnedHandle;
use crate::strings::{to_wide, ui_language_is_chinese};
use crate::win32::*;

const LX_INIT_MESSAGE_CREATE_PROCESS_UTILITY_VM: u32 = 8;
const LX_INIT_MESSAGE_EXIT_STATUS: u32 = 9;
const LX_INIT_MESSAGE_CREATE_PROCESS_RESPONSE: u32 = 11;
const LX_INIT_MESSAGE_WINDOW_SIZE_CHANGED: u32 = 10;
const LX_INIT_CREATE_PROCESS_RESULT_FLAG_GUI_APPLICATION: u32 = 0x1;

/// `sizeof(LX_INIT_WINDOW_SIZE_CHANGED)` on x64 (header 16 + rows 2 + columns 2 + padding).
const WINDOW_SIZE_MESSAGE_SIZE: usize = 20;

/// `HV_GUID_VSOCK_TEMPLATE` from `hvsocket.h`: the vsock port goes in `Data1`.
const HV_GUID_VSOCK_TEMPLATE: Guid =
    Guid::new(0x0000_0000, 0xfacb, 0x11e6, [0xbd, 0x58, 0x64, 0x00, 0x6a, 0x79, 0x86, 0xd3]);

/// `LX_ENOENT` / `LX_EACCES` / `LX_EINVAL` from `lxinitshared.h`.
const LX_ENOENT: i32 = 2;
const LX_EACCES: i32 = 13;
const LX_EINVAL: i32 = 22;

/// Fixed size of `LX_INIT_CREATE_NT_PROCESS_UTILITY_VM` up to `Common.Buffer`
/// (`sizeof(MESSAGE_HEADER)` 16 + `Port` 4 + `offsetof(COMMON, Buffer)` 25;
/// `Buffer` is a `char[]`, so it starts right after the `bool` with no
/// padding).
const MESSAGE_FIXED: usize = 45;

/// A parsed `LX_INIT_CREATE_NT_PROCESS_UTILITY_VM` request.
#[derive(Debug, Clone, PartialEq, Eq)]
struct NtProcessRequest {
    port: u32,
    filename: String,
    cwd: Option<String>,
    /// Arguments after the executable (what becomes the Windows command line).
    args: Vec<String>,
    /// Linux environment delta: `(key, value)`; an empty value removes the
    /// variable from the inherited Windows environment.
    env: Vec<(String, String)>,
    rows: u16,
    columns: u16,
    create_pseudoconsole: bool,
}

fn le_u32(b: &[u8], off: usize) -> u32 {
    u32::from_le_bytes([b[off], b[off + 1], b[off + 2], b[off + 3]])
}

fn le_u16(b: &[u8], off: usize) -> u16 {
    u16::from_le_bytes([b[off], b[off + 1]])
}

/// Reads a NUL-terminated UTF-8 string at `base + offset`, advancing `cursor`.
fn read_cstr_at(message: &[u8], start: usize) -> Result<(String, usize), String> {
    if start >= message.len() {
        return Err("string offset out of range".into());
    }
    let rest = &message[start..];
    let end = rest.iter().position(|b| *b == 0).ok_or("unterminated string in interop message")?;
    Ok((String::from_utf8_lossy(&rest[..end]).into_owned(), start + end + 1))
}

fn parse_request(message: &[u8]) -> Result<NtProcessRequest, String> {
    if message.len() < MESSAGE_FIXED {
        return Err("truncated create-process message".into());
    }
    if le_u32(message, 0) != LX_INIT_MESSAGE_CREATE_PROCESS_UTILITY_VM {
        return Err("not a create-process-utility-vm message".into());
    }
    let size = le_u32(message, 4) as usize;
    if size < MESSAGE_FIXED || size > message.len() {
        return Err("malformed create-process message size".into());
    }
    let message = &message[..size];
    let port = le_u32(message, 16);

    const COMMON: usize = 20;
    let filename_off = le_u32(message, COMMON) as usize;
    let cwd_off = le_u32(message, COMMON + 4) as usize;
    let cmdline_off = le_u32(message, COMMON + 8) as usize;
    let cmdline_count = le_u16(message, COMMON + 12) as usize;
    let env_off = le_u32(message, COMMON + 16) as usize;
    let rows = le_u16(message, COMMON + 20);
    let columns = le_u16(message, COMMON + 22);
    let create_pseudoconsole = message[COMMON + 24] != 0;
    // Offsets in the message are relative to the start of `Common` (the guest
    // passes `Message.subspan(offsetof(..., Common))` to `CreateProcessParsed`).
    let base = COMMON;

    let (filename, _) = read_cstr_at(message, base + filename_off)?;
    let (cwd, _) = read_cstr_at(message, base + cwd_off)?;
    let cwd = if cwd.is_empty() { None } else { Some(cwd) };

    let (first_arg, mut cursor) = read_cstr_at(message, base + cmdline_off)?;
    let mut args = Vec::with_capacity(cmdline_count);
    args.push(first_arg);
    for _ in 1..cmdline_count {
        let (arg, next) = read_cstr_at(message, cursor)?;
        args.push(arg);
        cursor = next;
    }

    let mut env = Vec::new();
    if env_off > 0 {
        let (mut var, mut pos) = read_cstr_at(message, base + env_off)?;
        while !var.is_empty() {
            if let Some((key, value)) = var.split_once('=') {
                env.push((key.to_string(), value.to_string()));
            }
            let (next, after) = read_cstr_at(message, pos)?;
            var = next;
            pos = after;
        }
    }

    Ok(NtProcessRequest { port, filename, cwd, args, env, rows, columns, create_pseudoconsole })
}

/// Formats arguments into a Windows command line the same way `FormatCommandLine`
/// in `interop.cpp` does: arguments containing whitespace or quotes get wrapped
/// in quotes with backslashes doubled before a quote (MS C runtime rules).
fn format_command_line(args: &[String]) -> String {
    let mut out = String::new();
    for (index, arg) in args.iter().enumerate() {
        if index > 0 {
            out.push(' ');
        }
        if !arg.is_empty() && !arg.chars().any(|c| matches!(c, ' ' | '\t' | '\r' | '\n' | '"')) {
            out.push_str(arg);
        } else {
            out.push('"');
            let mut backslashes = 0usize;
            for ch in arg.chars() {
                match ch {
                    '"' => {
                        for _ in 0..(backslashes * 2 + 1) {
                            out.push('\\');
                        }
                        backslashes = 0;
                        out.push('"');
                    }
                    '\\' => backslashes += 1,
                    _ => {
                        for _ in 0..backslashes {
                            out.push('\\');
                        }
                        backslashes = 0;
                        out.push(ch);
                    }
                }
            }
            for _ in 0..(backslashes * 2) {
                out.push('\\');
            }
            out.push('"');
        }
    }
    out
}

/// Overlays the Linux environment delta onto the Windows environment, matching
/// `BuildEnvironment` in `interop.cpp` (case-insensitive names, empty value
/// deletes the variable, result sorted by upper-cased name).
fn merge_environment(current: &[(String, String)], linux: &[(String, String)]) -> Vec<(String, String)> {
    let mut map: BTreeMap<String, (String, String)> = BTreeMap::new();
    for (key, value) in current {
        map.insert(key.to_uppercase(), (key.clone(), value.clone()));
    }
    for (key, value) in linux {
        let upper = key.to_uppercase();
        if value.is_empty() {
            map.remove(&upper);
        } else {
            map.insert(upper, (key.clone(), value.clone()));
        }
    }
    map.into_values().collect()
}

fn build_environment_block(entries: &[(String, String)]) -> Vec<u16> {
    let mut out = Vec::new();
    for (key, value) in entries {
        out.extend(key.encode_utf16());
        out.push(b'=' as u16);
        out.extend(value.encode_utf16());
        out.push(0);
    }
    out.push(0);
    out
}

/// Reads the current Windows environment.
fn current_environment() -> Vec<(String, String)> {
    let mut out = Vec::new();
    unsafe {
        let block = GetEnvironmentStringsW();
        if block.is_null() {
            return out;
        }
        let mut p = block;
        while *p != 0 {
            let mut len = 0usize;
            while *p.add(len) != 0 {
                len += 1;
            }
            let entry = String::from_utf16_lossy(std::slice::from_raw_parts(p, len));
            if let Some(eq) = entry.find('=') {
                out.push((entry[..eq].to_string(), entry[eq + 1..].to_string()));
            }
            p = p.add(len + 1);
        }
        FreeEnvironmentStringsW(block);
    }
    out
}

/// Wide strings and the environment block shared by both launch paths
/// (`CreateProcessW` mutates the command line buffer, hence `cmd_w` is owned
/// and `as_mut_ptr()` is used at the call site).
struct ProcessLaunchData {
    app_w: Vec<u16>,
    cmd_w: Vec<u16>,
    cwd_w: Option<Vec<u16>>,
    env_w: Vec<u16>,
}

impl ProcessLaunchData {
    fn new(req: &NtProcessRequest) -> Self {
        let command_line = format_command_line(&req.args);
        let merged = merge_environment(&current_environment(), &req.env);
        Self {
            app_w: to_wide(&req.filename),
            cmd_w: to_wide(&command_line),
            cwd_w: req.cwd.as_ref().map(|c| to_wide(c)),
            env_w: build_environment_block(&merged),
        }
    }
}

/// Maps a `CreateProcessW` failure to the negated Linux errno sent back to the
/// guest (same mapping as `interop.cpp`).
fn create_process_failure_status(error: u32) -> i32 {
    match error {
        ERROR_FILE_NOT_FOUND => -LX_ENOENT,
        ERROR_ELEVATION_REQUIRED => -LX_EACCES,
        _ => -LX_EINVAL,
    }
}

/// True when the PE image has `IMAGE_SUBSYSTEM_WINDOWS_GUI` (2).
fn is_gui_image(path: &str) -> bool {
    let wide = to_wide(path);
    let handle = unsafe {
        CreateFileW(
            wide.as_ptr(),
            GENERIC_READ,
            FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
            null_mut(),
            OPEN_EXISTING,
            FILE_ATTRIBUTE_NORMAL,
            null_mut(),
        )
    };
    let Some(file) = OwnedHandle::new(handle) else {
        return false;
    };
    let mut buf = vec![0u8; 4096];
    let header = match file.read(&mut buf) {
        Ok(n) if n >= 0x40 => {
            buf.truncate(n);
            buf
        }
        _ => return false,
    };
    let pe_off = le_u32(&header, 0x3C) as usize;
    let Some(subsystem_at) = pe_off.checked_add(0x5C) else {
        return false;
    };
    if subsystem_at + 2 > header.len() {
        return false;
    }
    if &header[pe_off..pe_off + 4] != b"PE\0\0" {
        return false;
    }
    le_u16(&header, subsystem_at) == 2
}

/// A Hyper-V socket connected to a vsock port in the WSL 2 utility VM.
struct HvSocket {
    raw: SOCKET,
}

// Sockets are kernel handles; sharing them across threads is sound.
unsafe impl Send for HvSocket {}
unsafe impl Sync for HvSocket {}

impl HvSocket {
    fn connect(vm_id: &Guid, port: u32) -> Result<HvSocket, String> {
        unsafe {
            let s = WSASocketW(AF_HYPERV, SOCK_STREAM, HV_PROTOCOL_RAW, null_mut(), 0, WSA_FLAG_OVERLAPPED);
            if s == usize::MAX || s == 0 {
                return Err(format!("WSASocketW(AF_HYPERV) failed (WSA {})", WSAGetLastError()));
            }
            let sock = HvSocket { raw: s };
            let wildcard = SOCKADDR_HV {
                Family: AF_HYPERV as u16,
                Reserved: 0,
                VmId: Guid::ZERO,
                ServiceId: Guid::ZERO,
            };
            let addr_len = std::mem::size_of::<SOCKADDR_HV>() as i32;
            if bind(s, &wildcard as *const SOCKADDR_HV as *const _, addr_len) != 0 {
                return Err(format!("bind(AF_HYPERV) failed (WSA {})", WSAGetLastError()));
            }
            let mut target = SOCKADDR_HV {
                Family: AF_HYPERV as u16,
                Reserved: 0,
                VmId: *vm_id,
                ServiceId: HV_GUID_VSOCK_TEMPLATE,
            };
            target.ServiceId.data1 = port;
            if connect(s, &target as *const SOCKADDR_HV as *const _, addr_len) != 0 {
                return Err(format!("hvsocket connect(port {port}) failed (WSA {})", WSAGetLastError()));
            }
            Ok(sock)
        }
    }

    /// The raw socket value as a `HANDLE` (used for `CreatePseudoConsole`).
    fn handle(&self) -> HANDLE {
        self.raw as HANDLE
    }

    /// Reads up to `buf.len()` bytes; returns 0 on EOF or error.
    fn read(&self, buf: &mut [u8]) -> usize {
        let n = unsafe { recv(self.raw, buf.as_mut_ptr() as *mut i8, buf.len() as i32, 0) };
        if n <= 0 {
            0
        } else {
            n as usize
        }
    }

    /// Reads exactly `buf.len()` bytes; returns `false` on EOF or error.
    fn read_exact(&self, buf: &mut [u8]) -> bool {
        let mut filled = 0usize;
        while filled < buf.len() {
            let n = self.read(&mut buf[filled..]);
            if n == 0 {
                return false;
            }
            filled += n;
        }
        true
    }

    fn write_all(&self, mut buf: &[u8]) -> bool {
        while !buf.is_empty() {
            let n = unsafe { send(self.raw, buf.as_ptr() as *const i8, buf.len() as i32, 0) };
            if n <= 0 {
                return false;
            }
            buf = &buf[n as usize..];
        }
        true
    }

    fn shutdown_send(&self) {
        unsafe {
            shutdown(self.raw, SD_SEND);
        }
    }
}

impl Drop for HvSocket {
    fn drop(&mut self) {
        unsafe {
            closesocket(self.raw);
        }
    }
}

fn anonymous_pipe() -> Result<(OwnedHandle, OwnedHandle), String> {
    let mut read: HANDLE = null_mut();
    let mut write: HANDLE = null_mut();
    let ok = unsafe { CreatePipe(&mut read, &mut write, null_mut(), 0) };
    if ok == 0 {
        return Err(format!("CreatePipe failed ({})", unsafe { GetLastError() }));
    }
    match (OwnedHandle::new(read), OwnedHandle::new(write)) {
        (Some(r), Some(w)) => Ok((r, w)),
        _ => Err("CreatePipe returned an invalid handle".into()),
    }
}

fn make_inheritable(handle: &OwnedHandle) -> Result<(), String> {
    let ok = unsafe { SetHandleInformation(handle.raw(), HANDLE_FLAG_INHERIT, HANDLE_FLAG_INHERIT) };
    if ok == 0 {
        return Err(format!("SetHandleInformation failed ({})", unsafe { GetLastError() }));
    }
    Ok(())
}

/// Reports a failure from an interop worker on stderr.
fn report_failure(detail: &str) {
    if ui_language_is_chinese() {
        eprintln!("rwsl: Windows 互操作失败: {detail}");
    } else {
        eprintln!("rwsl: Windows interop failed: {detail}");
    }
}

/// Reports a non-fatal warning from an interop worker on stderr.
fn report_warning(detail: &str) {
    if ui_language_is_chinese() {
        eprintln!("rwsl: 警告: {detail}");
    } else {
        eprintln!("rwsl: warning: {detail}");
    }
}

/// Handles a `LxInitMessageCreateProcessUtilityVm` message on a worker thread.
pub fn handle_vm_interop(instance_id: Guid, message: Vec<u8>) {
    thread::spawn(move || {
        if let Err(e) = handle_inner(instance_id, &message) {
            report_failure(&e);
        }
    });
}

fn handle_inner(instance_id: Guid, message: &[u8]) -> Result<(), String> {
    let req = parse_request(message)?;

    // The guest is listening on the vsock port; connect the four channels in
    // order: stdin, stdout, stderr, control.
    let stdin_sock = HvSocket::connect(&instance_id, req.port)?;
    let stdout_sock = HvSocket::connect(&instance_id, req.port)?;
    let stderr_sock = HvSocket::connect(&instance_id, req.port)?;
    let control_sock = HvSocket::connect(&instance_id, req.port)?;

    // The guest only sets CreatePseudoconsole when stdin/stdout/stderr are one
    // tty with a non-zero window size; treat a zero size as "no console".
    if req.create_pseudoconsole && req.rows > 0 && req.columns > 0 {
        match create_pseudo_console(&stdin_sock, &stdout_sock, req.columns, req.rows) {
            Ok(console) => return handle_pseudoconsole(&req, stdin_sock, stdout_sock, stderr_sock, control_sock, console),
            // `CreatePseudoConsole` can fail on a broken Windows console host
            // (observed with HRESULT 0x80070006 even for plain pipes). Unlike
            // wsl.exe, which leaves the guest waiting forever, fall back to
            // the pipe mode so the .exe still runs.
            Err(detail) => report_warning(&format!("{detail}; falling back to pipe mode")),
        }
    }
    handle_pipes(&req, stdin_sock, stdout_sock, stderr_sock, control_sock)
}

/// Creates a pseudoconsole wired to the stdin/stdout sockets. On failure the
/// inherit flag set on the sockets is cleared again so the pipe-mode fallback
/// does not leak them into the child process.
fn create_pseudo_console(stdin_sock: &HvSocket, stdout_sock: &HvSocket, columns: u16, rows: u16) -> Result<Arc<PseudoConsoleState>, String> {
    // `CreatePseudoConsole` hands the console I/O handles to conhost, so they
    // must be inheritable (wsl.exe calls SetHandleInheritable on its std
    // handles before creating the pseudoconsole).
    let sockets = [stdin_sock, stdout_sock];
    for sock in sockets {
        if unsafe { SetHandleInformation(sock.handle(), HANDLE_FLAG_INHERIT, HANDLE_FLAG_INHERIT) } == 0 {
            return Err(format!("SetHandleInformation(socket) failed ({})", unsafe { GetLastError() }));
        }
    }
    let size = COORD { X: columns as i16, Y: rows as i16 };
    let mut raw_pc: HPCON = null_mut();
    // Flags = 0: standard creation. `PSEUDOCONSOLE_INHERIT_CURSOR` would make
    // ConPTY emit a cursor-position query on the output socket and wait for a
    // reply on the input socket; the Linux tty on the other end is not a
    // terminal emulator that answers it, so the query could stall startup.
    let hr = unsafe { CreatePseudoConsole(size, stdin_sock.handle(), stdout_sock.handle(), 0, &mut raw_pc) };
    if failed(hr) || raw_pc.is_null() {
        for sock in sockets {
            unsafe {
                SetHandleInformation(sock.handle(), HANDLE_FLAG_INHERIT, 0);
            }
        }
        return Err(format!("CreatePseudoConsole failed (HRESULT 0x{:08X})", hr as u32));
    }
    Ok(PseudoConsoleState::new(raw_pc))
}

/// Sends `LX_INIT_PROCESS_EXIT_STATUS` (20 bytes: header + exit code at
/// offset 16) and half-closes the control socket.
fn send_exit_status(sock: &HvSocket, exit_code: DWORD) {
    let mut exit_msg = [0u8; 20];
    exit_msg[0..4].copy_from_slice(&LX_INIT_MESSAGE_EXIT_STATUS.to_le_bytes());
    exit_msg[4..8].copy_from_slice(&20u32.to_le_bytes());
    exit_msg[16..20].copy_from_slice(&(exit_code as i32).to_le_bytes());
    let _ = sock.write_all(&exit_msg);
    sock.shutdown_send();
}

/// Pipe mode: anonymous pipes are the child's std handles and relay threads
/// pump bytes between the pipes and the Hyper-V sockets.
fn handle_pipes(req: &NtProcessRequest, stdin_sock: HvSocket, stdout_sock: HvSocket, stderr_sock: HvSocket, control_sock: HvSocket) -> Result<(), String> {
    let stdin_sock = Arc::new(stdin_sock);
    let stdout_sock = Arc::new(stdout_sock);
    let stderr_sock = Arc::new(stderr_sock);
    let mut launch = ProcessLaunchData::new(req);

    // Child stdin: we relay socket[0] → pipe write, child reads pipe read.
    let (stdin_child, stdin_worker) = anonymous_pipe()?;
    // Child stdout: child writes pipe write, we relay pipe read → socket[1].
    let (stdout_worker, stdout_child) = anonymous_pipe()?;
    let (stderr_worker, stderr_child) = anonymous_pipe()?;
    make_inheritable(&stdin_child)?;
    make_inheritable(&stdout_child)?;
    make_inheritable(&stderr_child)?;

    // Relay threads (one per data direction).
    {
        let sock = Arc::clone(&stdin_sock);
        thread::spawn(move || {
            let mut buf = [0u8; 16 * 1024];
            loop {
                let n = sock.read(&mut buf);
                if n == 0 || stdin_worker.write_all(&buf[..n]).is_err() {
                    break;
                }
            }
            // Dropping stdin_worker closes the write end → EOF to the child.
        });
    }
    let stdout_relay = {
        let sock = Arc::clone(&stdout_sock);
        thread::spawn(move || {
            let mut buf = [0u8; 16 * 1024];
            loop {
                match stdout_worker.read(&mut buf) {
                    Ok(0) | Err(_) => break,
                    Ok(n) => {
                        if !sock.write_all(&buf[..n]) {
                            break;
                        }
                    }
                }
            }
            sock.shutdown_send();
        })
    };
    let stderr_relay = {
        let sock = Arc::clone(&stderr_sock);
        thread::spawn(move || {
            let mut buf = [0u8; 16 * 1024];
            loop {
                match stderr_worker.read(&mut buf) {
                    Ok(0) | Err(_) => break,
                    Ok(n) => {
                        if !sock.write_all(&buf[..n]) {
                            break;
                        }
                    }
                }
            }
            sock.shutdown_send();
        })
    };

    // Start the Windows process.
    let mut si: STARTUPINFOW = unsafe { std::mem::zeroed() };
    si.cb = std::mem::size_of::<STARTUPINFOW>() as u32;
    si.dwFlags = STARTF_USESTDHANDLES;
    si.hStdInput = stdin_child.raw();
    si.hStdOutput = stdout_child.raw();
    si.hStdError = stderr_child.raw();
    let mut pi = PROCESS_INFORMATION::default();
    let created = unsafe {
        CreateProcessW(
            launch.app_w.as_ptr(),
            launch.cmd_w.as_mut_ptr(),
            null_mut(),
            null_mut(),
            1,
            CREATE_UNICODE_ENVIRONMENT | CREATE_NO_WINDOW,
            launch.env_w.as_ptr() as *const _ as *mut _,
            launch.cwd_w.as_ref().map_or(std::ptr::null(), |c| c.as_ptr()),
            &mut si,
            &mut pi,
        )
    };

    // The child owns its ends now; close ours so EOF propagates properly.
    drop(stdin_child);
    drop(stdout_child);
    drop(stderr_child);

    if created == 0 {
        let status = create_process_failure_status(unsafe { GetLastError() });
        send_create_process_response(&control_sock, status, 0);
        control_sock.shutdown_send();
        return Ok(());
    }

    let process = OwnedHandle::new(pi.hProcess).ok_or("CreateProcessW returned no process handle")?;
    if let Some(thread_handle) = OwnedHandle::new(pi.hThread) {
        drop(thread_handle);
    }

    let gui_flag = if is_gui_image(&req.filename) { LX_INIT_CREATE_PROCESS_RESULT_FLAG_GUI_APPLICATION } else { 0 };
    send_create_process_response(&control_sock, 0, gui_flag);

    unsafe {
        WaitForSingleObject(process.raw(), INFINITE);
    }
    let mut exit_code: DWORD = 1;
    unsafe {
        GetExitCodeProcess(process.raw(), &mut exit_code);
    }

    // Report the exit status, then let the guest drain stdout/stderr.
    send_exit_status(&control_sock, exit_code);

    let _ = stdout_relay.join();
    let _ = stderr_relay.join();
    Ok(())
}

/// ConPTY mode: the child gets a real Windows console backed by a
/// pseudoconsole. The stdin socket feeds console input and the stdout socket
/// receives rendered console output directly (no relay threads); the control
/// socket carries `LxInitMessageWindowSizeChanged` messages which are turned
/// into `ResizePseudoConsole` calls.
fn handle_pseudoconsole(
    req: &NtProcessRequest,
    _stdin_sock: HvSocket,
    _stdout_sock: HvSocket,
    _stderr_sock: HvSocket,
    control_sock: HvSocket,
    console: Arc<PseudoConsoleState>,
) -> Result<(), String> {
    let Some(raw_pc) = console.raw_handle() else {
        report_failure("pseudoconsole was already closed");
        send_create_process_response(&control_sock, -LX_EINVAL, 0);
        control_sock.shutdown_send();
        return Ok(());
    };
    let mut launch = ProcessLaunchData::new(req);

    let pi = match create_process_with_pseudo_console(raw_pc, &mut launch) {
        Ok(pi) => pi,
        Err((status, message)) => {
            report_failure(&message);
            drop(console); // closes the pseudoconsole
            send_create_process_response(&control_sock, status, 0);
            control_sock.shutdown_send();
            return Ok(());
        }
    };
    let process = OwnedHandle::new(pi.hProcess).ok_or("CreateProcessW returned no process handle")?;
    if let Some(thread_handle) = OwnedHandle::new(pi.hThread) {
        drop(thread_handle);
    }

    let gui_flag = if is_gui_image(&req.filename) { LX_INIT_CREATE_PROCESS_RESULT_FLAG_GUI_APPLICATION } else { 0 };
    send_create_process_response(&control_sock, 0, gui_flag);

    // Forward window-size changes from the guest to the pseudoconsole. The
    // thread is detached: it ends when the guest closes the control socket
    // (after the interpreter has read the exit status).
    let control = Arc::new(control_sock);
    let resize_control = Arc::clone(&control);
    let resize_console = Arc::clone(&console);
    thread::spawn(move || watch_pseudoconsole_resize(resize_control, resize_console));

    unsafe {
        WaitForSingleObject(process.raw(), INFINITE);
    }
    let mut exit_code: DWORD = 1;
    unsafe {
        GetExitCodeProcess(process.raw(), &mut exit_code);
    }

    // Closing the pseudoconsole flushes all pending output into the stdout
    // socket; do it before telling the guest that the process has exited.
    console.close();
    send_exit_status(&control, exit_code);

    // `_stdin_sock`, `_stdout_sock` and `_stderr_sock` close as they drop
    // here, which gives the guest EOF on its std handles.
    Ok(())
}

/// Owns a pseudo console handle and serialises access to it between the
/// process-exit path (`close`) and the resize thread (`resize`).
struct PseudoConsoleState {
    raw: Mutex<Option<HPCON>>,
}

// `HPCON` is a kernel handle; all access goes through the mutex.
unsafe impl Send for PseudoConsoleState {}
unsafe impl Sync for PseudoConsoleState {}

impl PseudoConsoleState {
    fn new(raw: HPCON) -> Arc<Self> {
        Arc::new(Self { raw: Mutex::new(Some(raw)) })
    }

    /// The raw handle, or `None` once closed.
    fn raw_handle(&self) -> Option<HPCON> {
        *self.raw.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    fn resize(&self, columns: u16, rows: u16) {
        let guard = self.raw.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        if let Some(pc) = *guard {
            let size = COORD { X: columns as i16, Y: rows as i16 };
            let _ = unsafe { ResizePseudoConsole(pc, size) };
        }
    }

    /// Closes the pseudoconsole if it is still open (idempotent).
    fn close(&self) {
        let pc = self.raw.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).take();
        if let Some(pc) = pc {
            unsafe { ClosePseudoConsole(pc) };
        }
    }
}

impl Drop for PseudoConsoleState {
    fn drop(&mut self) {
        self.close();
    }
}

/// Starts a process attached to `pc` through a `STARTUPINFOEXW` attribute list
/// (`PROC_THREAD_ATTRIBUTE_PSEUDOCONSOLE`). Returns `(negated errno, detail)` on failure.
fn create_process_with_pseudo_console(pc: HPCON, launch: &mut ProcessLaunchData) -> Result<PROCESS_INFORMATION, (i32, String)> {
    let mut size: usize = 0;
    unsafe {
        InitializeProcThreadAttributeList(null_mut(), 1, 0, &mut size);
    }
    if size == 0 {
        return Err((-LX_EINVAL, format!("InitializeProcThreadAttributeList returned no size ({})", unsafe { GetLastError() })));
    }
    let mut storage = vec![0usize; size.div_ceil(std::mem::size_of::<usize>())];
    let list = storage.as_mut_ptr() as *mut c_void;
    let initialized = unsafe { InitializeProcThreadAttributeList(list, 1, 0, &mut size) };
    if initialized == 0 {
        return Err((-LX_EINVAL, format!("InitializeProcThreadAttributeList failed ({})", unsafe { GetLastError() })));
    }

    let result = (|| {
        let updated = unsafe {
            UpdateProcThreadAttribute(
                list,
                0,
                PROC_THREAD_ATTRIBUTE_PSEUDOCONSOLE,
                pc,
                std::mem::size_of::<HPCON>(),
                null_mut(),
                null_mut(),
            )
        };
        if updated == 0 {
            return Err((-LX_EINVAL, format!("UpdateProcThreadAttribute failed ({})", unsafe { GetLastError() })));
        }

        let mut si: STARTUPINFOEXW = unsafe { std::mem::zeroed() };
        si.StartupInfo.cb = std::mem::size_of::<STARTUPINFOEXW>() as u32;
        // STARTF_USESTDHANDLES with NULL handles forces the child to take the
        // console handles of the pseudoconsole. Without the flag (and with all
        // handles left zero) Windows 11 25H2 copies this process's redirected
        // std handles into the child, so plain `echo` output bypasses ConPTY
        // and lands on rwsl's own stdout.
        si.StartupInfo.dwFlags = STARTF_USESTDHANDLES;
        si.lpAttributeList = list;
        let si_ptr = &mut si as *mut STARTUPINFOEXW as *mut STARTUPINFOW;
        let mut pi = PROCESS_INFORMATION::default();
        let created = unsafe {
            CreateProcessW(
                launch.app_w.as_ptr(),
                launch.cmd_w.as_mut_ptr(),
                null_mut(),
                null_mut(),
                0,
                EXTENDED_STARTUPINFO_PRESENT | CREATE_UNICODE_ENVIRONMENT,
                launch.env_w.as_ptr() as *const _ as *mut _,
                launch.cwd_w.as_ref().map_or(std::ptr::null(), |c| c.as_ptr()),
                si_ptr,
                &mut pi,
            )
        };
        if created == 0 {
            let err = unsafe { GetLastError() };
            return Err((create_process_failure_status(err), format!("CreateProcessW failed ({err})")));
        }
        Ok(pi)
    })();

    unsafe {
        DeleteProcThreadAttributeList(list);
    }
    result
}

/// Reads `LxInitMessageWindowSizeChanged` messages from the control socket and
/// resizes the pseudoconsole. Ends on EOF or on an unexpected message.
fn watch_pseudoconsole_resize(control: Arc<HvSocket>, console: Arc<PseudoConsoleState>) {
    let mut msg = [0u8; WINDOW_SIZE_MESSAGE_SIZE];
    while control.read_exact(&mut msg) {
        match parse_window_size_change(&msg) {
            Some((rows, columns)) => console.resize(columns, rows),
            None => break,
        }
    }
}

/// Parses a `LX_INIT_WINDOW_SIZE_CHANGED` message (20 bytes on x64: header at
/// 0, `Rows` at 16, `Columns` at 18). Returns `(rows, columns)`.
fn parse_window_size_change(message: &[u8]) -> Option<(u16, u16)> {
    if message.len() < WINDOW_SIZE_MESSAGE_SIZE {
        return None;
    }
    if le_u32(message, 0) != LX_INIT_MESSAGE_WINDOW_SIZE_CHANGED || le_u32(message, 4) as usize != WINDOW_SIZE_MESSAGE_SIZE {
        return None;
    }
    Some((le_u16(message, 16), le_u16(message, 18)))
}

/// Writes `LX_INIT_CREATE_PROCESS_RESPONSE` (sizeof == 40 on x64) to the
/// control socket. `result` is 0 on success or a negated Linux errno.
fn send_create_process_response(sock: &HvSocket, result: i32, flags: u32) {
    let mut msg = [0u8; 40];
    msg[0..4].copy_from_slice(&LX_INIT_MESSAGE_CREATE_PROCESS_RESPONSE.to_le_bytes());
    msg[4..8].copy_from_slice(&40u32.to_le_bytes());
    msg[16..20].copy_from_slice(&result.to_le_bytes());
    // SignalPipeId at [24..32] is unused in VM mode.
    msg[32..36].copy_from_slice(&flags.to_le_bytes());
    let _ = sock.write_all(&msg);
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Builds a message with the same layout the guest's `CreateNtProcessMessage`
    /// produces.
    fn build_message(port: u32, filename: &str, cwd: &str, args: &[&str], env: &[&str]) -> Vec<u8> {
        fn put(message: &mut Vec<u8>, offset: &mut usize, s: &[u8]) -> u32 {
            let off = *offset as u32;
            message.extend_from_slice(s);
            message.push(0);
            *offset += s.len() + 1;
            off
        }
        let mut message = vec![0u8; MESSAGE_FIXED];
        // Offsets are relative to `Common`; its `Buffer` starts at offset 25
        // of `Common`, i.e. at the end of the fixed part of the message.
        let mut offset = 25usize;
        let filename_off = put(&mut message, &mut offset, filename.as_bytes());
        let cwd_off = put(&mut message, &mut offset, cwd.as_bytes());
        let mut env_blob = Vec::new();
        for var in env {
            env_blob.extend_from_slice(var.as_bytes());
            env_blob.push(0);
        }
        let env_off = if env.is_empty() { 0 } else { put(&mut message, &mut offset, &env_blob) };
        let cmdline_off = offset as u32;
        for arg in args {
            put(&mut message, &mut offset, arg.as_bytes());
        }
        let size = message.len() as u32;
        message[0..4].copy_from_slice(&LX_INIT_MESSAGE_CREATE_PROCESS_UTILITY_VM.to_le_bytes());
        message[4..8].copy_from_slice(&size.to_le_bytes());
        message[16..20].copy_from_slice(&port.to_le_bytes());
        const COMMON: usize = 20;
        message[COMMON..COMMON + 4].copy_from_slice(&filename_off.to_le_bytes());
        message[COMMON + 4..COMMON + 8].copy_from_slice(&cwd_off.to_le_bytes());
        message[COMMON + 8..COMMON + 12].copy_from_slice(&cmdline_off.to_le_bytes());
        message[COMMON + 12..COMMON + 14].copy_from_slice(&(args.len() as u16).to_le_bytes());
        message[COMMON + 16..COMMON + 20].copy_from_slice(&env_off.to_le_bytes());
        message[COMMON + 20..COMMON + 22].copy_from_slice(&24u16.to_le_bytes());
        message[COMMON + 22..COMMON + 24].copy_from_slice(&80u16.to_le_bytes());
        message[COMMON + 24] = 1; // CreatePseudoconsole
        message
    }

    #[test]
    fn parses_create_process_message() {
        let msg = build_message(
            1234,
            "C:\\Windows\\System32\\cmd.exe",
            "C:\\Users\\me",
            &["cmd.exe", "/c", "echo hi"],
            &["FOO=bar", "PATH=/usr/bin:/bin"],
        );
        let req = parse_request(&msg).unwrap();
        assert_eq!(req.port, 1234);
        assert_eq!(req.filename, "C:\\Windows\\System32\\cmd.exe");
        assert_eq!(req.cwd.as_deref(), Some("C:\\Users\\me"));
        assert_eq!(req.args, vec!["cmd.exe", "/c", "echo hi"]);
        assert_eq!(req.env, vec![("FOO".into(), "bar".into()), ("PATH".into(), "/usr/bin:/bin".into())]);
        assert_eq!((req.rows, req.columns), (24, 80));
        assert!(req.create_pseudoconsole);
    }

    #[test]
    fn rejects_malformed_messages() {
        assert!(parse_request(&[0u8; 10]).is_err());
        let mut msg = build_message(1, "a.exe", "", &["a.exe"], &[]);
        msg[0] = 9;
        assert!(parse_request(&msg).is_err());
        let mut msg = build_message(1, "a.exe", "", &["a.exe"], &[]);
        msg[4..8].copy_from_slice(&4u32.to_le_bytes());
        assert!(parse_request(&msg).is_err());
    }

    #[test]
    fn formats_windows_command_line() {
        let args: Vec<String> = ["cmd.exe", "/c", "echo hello world", r"C:\a b\", "x\"y", ""].iter().map(|s| s.to_string()).collect();
        assert_eq!(
            format_command_line(&args),
            r#"cmd.exe /c "echo hello world" "C:\a b\\" "x\"y" """#
        );
        assert_eq!(format_command_line(&[]), "");
    }

    #[test]
    fn merges_environment_case_insensitively() {
        let current = vec![
            ("Path".to_string(), "C:\\Windows".to_string()),
            ("HOME".to_string(), "C:\\Users\\me".to_string()),
        ];
        let linux = vec![
            ("PATH".to_string(), "/usr/bin".to_string()),
            ("home".to_string(), "".to_string()),
            ("WSL_INTEROP".to_string(), "/run/WSL/1_interop".to_string()),
        ];
        let merged = merge_environment(&current, &linux);
        assert_eq!(
            merged,
            vec![
                ("PATH".to_string(), "/usr/bin".to_string()),
                ("WSL_INTEROP".to_string(), "/run/WSL/1_interop".to_string()),
            ]
        );
        let block = build_environment_block(&[("A".into(), "1".into())]);
        assert_eq!(block, vec![b'A' as u16, b'=' as u16, b'1' as u16, 0, 0]);
    }

    #[test]
    fn parses_window_size_change_messages() {
        let mut msg = [0u8; 20];
        msg[0..4].copy_from_slice(&LX_INIT_MESSAGE_WINDOW_SIZE_CHANGED.to_le_bytes());
        msg[4..8].copy_from_slice(&20u32.to_le_bytes());
        msg[16..18].copy_from_slice(&40u16.to_le_bytes());
        msg[18..20].copy_from_slice(&120u16.to_le_bytes());
        assert_eq!(parse_window_size_change(&msg), Some((40, 120)));

        let mut wrong_type = msg;
        wrong_type[0..4].copy_from_slice(&LX_INIT_MESSAGE_EXIT_STATUS.to_le_bytes());
        assert_eq!(parse_window_size_change(&wrong_type), None);

        let mut wrong_size = msg;
        wrong_size[4..8].copy_from_slice(&24u32.to_le_bytes());
        assert_eq!(parse_window_size_change(&wrong_size), None);

        assert_eq!(parse_window_size_change(&msg[..16]), None);
    }
}