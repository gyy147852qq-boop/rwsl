//! Error type used across `rwsl-service` and `rwsl-cli`.

use std::fmt;

use crate::win32::GetLastError;

#[derive(Debug)]
pub enum Error {
    /// A Win32 API failed: `code` is the value from `GetLastError()`.
    Win32 { context: &'static str, code: u32 },
    /// A COM call returned a failing `HRESULT`, optionally with a message
    /// produced by the WSL service (`LXSS_ERROR_INFO`).
    HResult { context: &'static str, hr: i32, message: Option<String> },
    /// Anything else (invalid usage, missing data, unexpected state, …).
    Message(String),
}

impl Error {
    pub fn msg(m: impl Into<String>) -> Self {
        Error::Message(m.into())
    }

    pub fn last_win32(context: &'static str) -> Self {
        Error::Win32 { context, code: unsafe { GetLastError() } }
    }

    pub fn hr(context: &'static str, hr: i32) -> Self {
        Error::HResult { context, hr, message: None }
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Win32 { context, code } => {
                let os = std::io::Error::from_raw_os_error(*code as i32);
                write!(f, "{context} failed: {os} (error {code})")
            }
            Error::HResult { context, hr, message } => {
                let known = describe_hresult(*hr);
                match (known, message) {
                    (_, Some(m)) if !m.is_empty() => write!(f, "{context} failed (0x{:08X}): {m}", *hr as u32),
                    (Some(k), _) => write!(f, "{context} failed (0x{:08X}): {k}", *hr as u32),
                    (None, _) => write!(f, "{context} failed (0x{:08X})", *hr as u32),
                }
            }
            Error::Message(m) => f.write_str(m),
        }
    }
}

impl std::error::Error for Error {}

/// Friendly text for the WSL-specific `HRESULT`s defined in `wslservice.idl`.
pub fn describe_hresult(hr: i32) -> Option<&'static str> {
    Some(match hr as u32 {
        0x8004_0301 => "default distribution not found",
        0x8004_0302 => "distribution not found",
        0x8004_0303 => "WSL 1 is not supported by this build",
        0x8004_0304 => "WSL 2 (VM mode) is not supported",
        0x8004_0305 => "too many disks attached",
        0x8004_0307 => "custom kernel not found",
        0x8004_0308 => "user not found",
        0x8004_0309 => "invalid usage",
        0x8004_030A => "export failed",
        0x8004_030B => "import failed",
        0x8004_030C => "distribution is not stopped",
        0x8004_030D => "too many terminals attached (TTY limit)",
        0x8004_030F => "cannot run from a lower integrity level",
        0x8004_0310 => "cannot run from a higher integrity level",
        0x8004_0311 => "filesystem upgrade needed",
        0x8004_0312 => "this VHD is already attached",
        0x8004_0314 => "a disk with that mount name already exists",
        0x8004_0315 => "administrator access is needed to mount a disk",
        0x8004_0318 => "the disk is already attached",
        0x8004_0319 => "that volume is already mounted inside WSL 2",
        0x8004_031A => "disk mount failed",
        0x8004_031B => "disk unmount failed",
        0x8004_031C => "WSL 2 is required",
        0x8004_031D => "invalid mount name (must not be empty, '.', '..', or contain '/')",
        0x8004_0320 => "disk mounting is not supported on this system",
        0x8004_032B => "disk mounting is disabled by policy",
        0x8004_032C => "WSL 1 is disabled",
        0x8004_032D => "virtual machine platform is required",
        0x8004_032F => "disk corrupted",
        0x8004_0330 => "distribution name needed",
        0x8004_0332 => "the WSL VM crashed",
        0x8007_0002 => "file not found",
        0x8007_0005 => "access denied",
        0x8007_0042 => "network name is no longer available",
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn known_hresult_is_described() {
        let e = Error::HResult { context: "TerminateDistribution", hr: 0x8004_0302u32 as i32, message: None };
        let s = e.to_string();
        assert!(s.contains("distribution not found"), "{s}");
        assert!(s.contains("0x80040302"), "{s}");
    }

    #[test]
    fn service_message_takes_precedence() {
        let e = Error::HResult {
            context: "CreateLxProcess",
            hr: 0x8004_0308u32 as i32,
            message: Some("user 'bob' does not exist".into()),
        };
        let s = e.to_string();
        assert!(s.contains("user 'bob' does not exist"), "{s}");
    }

    #[test]
    fn unknown_hresult_still_formats() {
        let e = Error::hr("X", 0x8004_0400u32 as i32);
        assert_eq!(e.to_string(), "X failed (0x80040400)");
    }
}
