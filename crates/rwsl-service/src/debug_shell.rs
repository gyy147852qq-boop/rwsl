//! `rwsl --debug-shell`: attach to the WSL 2 debug shell pipe.
//!
//! Mirrors `RunDebugShell()` in WSL's `WslClient.cpp`: look up the
//! per-user pipe name under `HKLM\…\Lxss\DebugShell\<SID>`, open the named
//! pipe, switch the console to raw VT mode, relay stdin/stdout, and restore
//! the console on exit. The debug shell pipe is created by WSL when the VM
//! starts; when WSL is not running there is nothing to connect to.

use std::ffi::c_void;
use std::mem::size_of;
use std::ptr::null_mut;
use std::thread;

use crate::console::ConsoleGuard;
use crate::error::Error;
use crate::handle::{std_handle, OwnedHandle, RawHandle};
use crate::registry;
use crate::strings::{from_wide_ptr, to_wide, ui_language_is_chinese};
use crate::win32::*;

fn print_message(message: &str) {
    println!("{message}");
}

fn administrator_required_message() -> &'static str {
    if ui_language_is_chinese() {
        "运行调试 shell 需要以管理员身份运行 rwsl.exe。"
    } else {
        "Running the debug shell requires rwsl.exe to be run as administrator."
    }
}

fn debug_shell_disabled_message() -> &'static str {
    if ui_language_is_chinese() {
        "调试 shell 已被策略禁用。"
    } else {
        "The debug shell is disabled."
    }
}

/// True when the current process token is elevated (UAC "Run as
/// administrator"). Used to distinguish "the pipe exists but this caller may
/// not touch it" from other failures, matching `IsTokenElevated()` in WSL.
pub fn token_is_elevated() -> bool {
    let mut token: HANDLE = null_mut();
    if unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) } == 0 {
        return false;
    }
    let Some(token) = OwnedHandle::new(token) else {
        return false;
    };
    let mut elevation = TOKEN_ELEVATION::default();
    let mut size: u32 = 0;
    let ok = unsafe {
        GetTokenInformation(
            token.raw(),
            TOKEN_ELEVATION_CLASS,
            &mut elevation as *mut TOKEN_ELEVATION as *mut c_void,
            size_of::<TOKEN_ELEVATION>() as u32,
            &mut size,
        )
    };
    ok != 0 && elevation.TokenIsElevated != 0
}

/// Current user's string SID (`S-1-5-21-…`), used as the registry value name
/// under `Lxss\DebugShell`.
fn current_user_sid_string() -> Result<String, u32> {
    let mut token: HANDLE = null_mut();
    if unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) } == 0 {
        return Err(unsafe { GetLastError() });
    }
    let Some(token) = OwnedHandle::new(token) else {
        return Err(unsafe { GetLastError() });
    };

    let mut needed: u32 = 0;
    let ok = unsafe { GetTokenInformation(token.raw(), TOKEN_USER_CLASS, null_mut(), 0, &mut needed) };
    if ok == 0 {
        let err = unsafe { GetLastError() };
        if err != ERROR_INSUFFICIENT_BUFFER || needed == 0 {
            return Err(err);
        }
    }
    // TOKEN_USER starts with a pointer; allocate 8-byte aligned storage.
    let mut buf = vec![0u64; (needed as usize).div_ceil(8)];
    let ok = unsafe {
        GetTokenInformation(
            token.raw(),
            TOKEN_USER_CLASS,
            buf.as_mut_ptr() as *mut c_void,
            (buf.len() * 8) as u32,
            &mut needed,
        )
    };
    if ok == 0 {
        return Err(unsafe { GetLastError() });
    }
    let token_user = unsafe { *(buf.as_ptr() as *const TOKEN_USER) };
    let mut sid_ptr: LPWSTR = null_mut();
    if unsafe { ConvertSidToStringSidW(token_user.User.Sid, &mut sid_ptr) } == 0 {
        return Err(unsafe { GetLastError() });
    }
    let sid = unsafe { from_wide_ptr(sid_ptr) };
    unsafe {
        LocalFree(sid_ptr as *mut c_void);
    }
    Ok(sid)
}

/// `channel` is the pipe path from the registry (`\\.\pipe\wsl_debugshell_…`).
fn open_debug_shell_pipe(path: &str) -> Result<OwnedHandle, u32> {
    let wide = to_wide(path);
    let handle = unsafe {
        CreateFileW(
            wide.as_ptr(),
            GENERIC_READ | GENERIC_WRITE,
            0,
            null_mut(),
            OPEN_EXISTING,
            // Anonymous SQOS mirrors WSL's RunDebugShell; no OVERLAPPED flag
            // because our blocking ReadFile/WriteFile loop is synchronous.
            SECURITY_SQOS_PRESENT,
            null_mut(),
        )
    };
    match OwnedHandle::new(handle) {
        Some(h) => Ok(h),
        None => Err(unsafe { GetLastError() }),
    }
}

fn relay_stdin_to_pipe(input: Option<RawHandle>, pipe: RawHandle) {
    let Some(input) = input else {
        return;
    };
    let mut buf = [0u8; 4096];
    loop {
        match input.read(&mut buf) {
            Ok(0) | Err(_) => break,
            Ok(n) => {
                if pipe.write_all(&buf[..n]).is_err() {
                    break;
                }
            }
        }
    }
}

fn relay_pipe_to_stdout(pipe: &OwnedHandle, output: Option<RawHandle>) {
    let mut buf = [0u8; 8192];
    loop {
        match pipe.read(&mut buf) {
            Ok(0) | Err(_) => break,
            Ok(n) => {
                if let Some(out) = output {
                    if out.write_all(&buf[..n]).is_err() {
                        break;
                    }
                }
            }
        }
    }
}

/// Runs `rwsl --debug-shell`; returns the process exit code.
pub fn run() -> Result<i32, String> {
    let elevated = token_is_elevated();
    let pipe_name = match current_user_sid_string()
        .and_then(|sid| registry::debug_shell_pipe_name(&sid))
    {
        Ok(Some(name)) => name,
        Ok(None) | Err(ERROR_FILE_NOT_FOUND) => {
            if !registry::debug_shell_policy_allowed() {
                print_message(debug_shell_disabled_message());
                return Ok(1);
            }
            if !elevated {
                // On a non-elevated account the DebugShell key can be
                // invisible (FILE_NOT_FOUND) rather than ACCESS_DENIED; the
                // installed wsl.exe still reports the administrator hint.
                print_message(administrator_required_message());
                return Ok(1);
            }
            return Err(Error::Win32 {
                context: "GetDebugShellPipeName",
                code: ERROR_FILE_NOT_FOUND,
            }
            .to_string());
        }
        Err(code) => {
            if code == ERROR_ACCESS_DENIED && !elevated {
                print_message(administrator_required_message());
                return Ok(1);
            }
            return Err(Error::Win32 { context: "GetDebugShellPipeName", code }.to_string());
        }
    };

    let pipe = match open_debug_shell_pipe(&pipe_name) {
        Ok(pipe) => pipe,
        Err(code) => {
            if code == ERROR_ACCESS_DENIED && !elevated {
                print_message(administrator_required_message());
                return Ok(1);
            }
            if code == ERROR_FILE_NOT_FOUND && !registry::debug_shell_policy_allowed() {
                print_message(debug_shell_disabled_message());
                return Ok(1);
            }
            return Err(Error::Win32 { context: "CreateFileW(debug shell pipe)", code }.to_string());
        }
    };

    // agetty waits for a LF before printing the prompt, so send one right
    // after connecting (same as WSL's RunDebugShell).
    pipe.write_all(b"\n").map_err(|e| format!("writing to debug shell pipe failed: {e}"))?;

    let _console = ConsoleGuard::enter();
    let output = std_handle(STD_OUTPUT_HANDLE);
    let input = std_handle(STD_INPUT_HANDLE);
    let pipe_input = pipe.borrow();
    // The input thread blocks on console/pipe input; like launch.rs we leave
    // it detached so the console guard restores immediately when the shell
    // disconnects.
    let _ = thread::spawn(move || relay_stdin_to_pipe(input, pipe_input));
    relay_pipe_to_stdout(&pipe, output);
    if let Some(out) = output {
        let _ = out.write_all(b"\r\n");
    }
    Ok(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn elevation_check_returns_a_bool() {
        let _ = token_is_elevated();
    }

    #[test]
    fn current_user_sid_has_expected_shape() {
        let sid = current_user_sid_string().expect("current user SID");
        assert!(sid.starts_with("S-1-"), "unexpected SID: {sid}");
    }
}