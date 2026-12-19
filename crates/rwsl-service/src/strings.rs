//! Small helpers to convert between Rust strings and UTF-16 / ANSI buffers.

use crate::win32::*;

/// UTF-16 encoding with a terminating NUL.
pub fn to_wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

/// Reads a NUL-terminated UTF-16 string from a raw pointer.
///
/// # Safety
/// `ptr` must be null or point to a valid NUL-terminated UTF-16 string.
pub unsafe fn from_wide_ptr(ptr: *const u16) -> String {
    if ptr.is_null() {
        return String::new();
    }
    let mut len = 0usize;
    while *ptr.add(len) != 0 {
        len += 1;
    }
    String::from_utf16_lossy(std::slice::from_raw_parts(ptr, len))
}

/// Decodes a UTF-16 buffer, stopping at the first NUL.
pub fn from_wide_buf(buf: &[u16]) -> String {
    let end = buf.iter().position(|c| *c == 0).unwrap_or(buf.len());
    String::from_utf16_lossy(&buf[..end])
}

/// UTF-8 bytes with a terminating NUL (for `LPCSTR`).
///
/// The real `wsl.exe` passes `WideToMultiByte()` results (CP_UTF8) to
/// `CreateLxProcess`, so argv and file names travel as UTF-8.
pub fn to_ansi(s: &str) -> Vec<u8> {
    let mut v: Vec<u8> = s.as_bytes().iter().copied().filter(|b| *b != 0).collect();
    v.push(0);
    v
}

/// Decodes an ANSI (ACP) byte slice into a Rust string (used for messages
/// returned by the service).
pub fn ansi_to_string(bytes: &[u8]) -> String {
    let end = bytes.iter().position(|b| *b == 0).unwrap_or(bytes.len());
    let bytes = &bytes[..end];
    if bytes.is_empty() {
        return String::new();
    }
    let needed = unsafe { MultiByteToWideChar(0, 0, bytes.as_ptr() as *const i8, bytes.len() as i32, std::ptr::null_mut(), 0) };
    if needed <= 0 {
        return String::from_utf8_lossy(bytes).into_owned();
    }
    let mut wide = vec![0u16; needed as usize];
    unsafe {
        MultiByteToWideChar(0, 0, bytes.as_ptr() as *const i8, bytes.len() as i32, wide.as_mut_ptr(), needed);
    }
    String::from_utf16_lossy(&wide)
}

/// Returns the process current directory (`C:\Users\…`), if obtainable.
pub fn current_directory() -> Option<String> {
    let needed = unsafe { GetCurrentDirectoryW(0, std::ptr::null_mut()) };
    if needed == 0 {
        return None;
    }
    let mut buf = vec![0u16; needed as usize + 1];
    let n = unsafe { GetCurrentDirectoryW(buf.len() as u32, buf.as_mut_ptr()) };
    if n == 0 || n as usize >= buf.len() {
        return None;
    }
    Some(from_wide_buf(&buf))
}

/// Expands `%VAR%` sequences (`ExpandEnvironmentStringsW`).
pub fn expand_environment(src: &str) -> Option<String> {
    let src_w = to_wide(src);
    let needed = unsafe { ExpandEnvironmentStringsW(src_w.as_ptr(), std::ptr::null_mut(), 0) };
    if needed == 0 {
        return None;
    }
    let mut buf = vec![0u16; needed as usize];
    let n = unsafe { ExpandEnvironmentStringsW(src_w.as_ptr(), buf.as_mut_ptr(), needed) };
    if n == 0 || n > needed {
        return None;
    }
    Some(from_wide_buf(&buf))
}

/// The current process environment as a UTF-16 block (double-NUL terminated).
///
/// The returned vector includes the final terminator; its `len()` therefore
/// equals the `NtEnvironmentLength` (count of WCHARs) expected by
/// `CreateLxProcess`.
pub fn environment_block() -> Vec<u16> {
    let mut out = Vec::new();
    unsafe {
        let block = GetEnvironmentStringsW();
        if block.is_null() {
            return out;
        }
        let mut p = block;
        loop {
            // Each entry is NUL-terminated; an empty entry ends the block.
            if *p == 0 {
                break;
            }
            while *p != 0 {
                out.push(*p);
                p = p.add(1);
            }
            out.push(0);
            p = p.add(1);
        }
        FreeEnvironmentStringsW(block);
    }
    out.push(0); // final terminator
    out
}

/// Whether the system UI language is Chinese (zh-CN / zh-TW / zh-HK).
pub fn ui_language_is_chinese() -> bool {
    let lang = unsafe { GetUserDefaultUILanguage() };
    (lang & 0x3FF) == 0x04
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wide_roundtrip() {
        let w = to_wide("héllo");
        assert_eq!(w.last(), Some(&0));
        assert_eq!(from_wide_buf(&w), "héllo");
    }

    #[test]
    fn utf8_ansi_roundtrip() {
        let bytes = to_ansi("héllo");
        assert_eq!(*bytes.last().unwrap(), 0);
        let decoded = ansi_to_string(&bytes);
        assert_eq!(decoded, "héllo");
    }

    #[test]
    fn current_directory_is_absolute_windows_path() {
        let cwd = current_directory().expect("cwd");
        assert!(cwd.len() >= 3 && cwd.as_bytes()[1] == b':', "unexpected cwd: {cwd}");
    }

    #[test]
    fn environment_block_is_double_nul_terminated() {
        let block = environment_block();
        assert!(block.len() > 4);
        assert_eq!(&block[block.len() - 2..], &[0, 0]);
        let text = String::from_utf16_lossy(&block);
        assert!(text.contains('='), "expected KEY=VALUE entries");
    }
}
