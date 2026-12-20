//! `--list --online`: fetch the official WSL distribution manifest and merge
//! it with the optional machine-wide override.
//!
//! URL precedence (mirrors `WslClient.cpp`):
//! 1. `HKLM\SOFTWARE\Microsoft\Windows\CurrentVersion\Lxss\DistributionListUrl`
//!    replaces the default URL;
//! 2. `…\DistributionListUrlAppend` names a second manifest whose entries are
//!    listed *first* and take precedence over the main manifest;
//! 3. otherwise the default
//!    `https://raw.githubusercontent.com/microsoft/WSL/master/distributions/DistributionInfo.json`
//!    is used. `file:///C:/…` local files are accepted for both overrides.
//!
//! Downloads go through WinINet with the system proxy configuration, which is
//! the same network stack `wsl.exe` uses.

use std::ffi::c_void;
use std::ptr::null;

use rwsl_core::manifest::{file_url_to_path, merge_online_lists, parse_manifest, Manifest, OnlineDistribution};

use crate::registry;
use crate::strings::to_wide;
use crate::win32::*;

pub const DEFAULT_MANIFEST_URL: &str =
    "https://raw.githubusercontent.com/microsoft/WSL/master/distributions/DistributionInfo.json";

const MANIFEST_TIMEOUT_MS: u32 = 20_000;
const MAX_MANIFEST_BYTES: usize = 8 * 1024 * 1024;

/// Fetches the online distribution list. `all` keeps every version of each
/// modern flavor (wsl.exe's `--list --online --all`; the installed client
/// currently rejects that combination, but the manifest layer supports it).
pub fn online_distributions(all: bool) -> Result<Vec<OnlineDistribution>, String> {
    let custom = registry::distribution_list_urls();
    let url = custom
        .url
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| DEFAULT_MANIFEST_URL.to_string());
    let main = load_manifest(&url)?;
    let override_manifest = match custom.append.filter(|s| !s.trim().is_empty()) {
        Some(append_url) => Some(load_manifest(&append_url)?),
        None => None,
    };
    Ok(merge_online_lists(override_manifest.as_ref(), &main, all))
}

fn load_manifest(url: &str) -> Result<Manifest, String> {
    let text = fetch_manifest_text(url).map_err(|e| format!("cannot fetch the distribution list from {url}: {e}"))?;
    parse_manifest(&text).map_err(|e| format!("cannot parse the distribution list from {url}: {e}"))
}

/// Returns the manifest text from an `http(s)://` URL or a `file://` URL.
pub(crate) fn fetch_manifest_text(url: &str) -> Result<String, String> {
    if let Some(path) = file_url_to_path(url) {
        let data = std::fs::read(&path).map_err(|e| format!("cannot read '{path}': {e}"))?;
        return decode_manifest_bytes(data);
    }
    let lower = url.to_ascii_lowercase();
    if lower.starts_with("http://") || lower.starts_with("https://") {
        wininet_get(url).and_then(decode_manifest_bytes)
    } else {
        Err(format!("unsupported URL scheme (expected http://, https:// or file://): {url}"))
    }
}

/// Decodes manifest bytes, supporting UTF-8 (with or without BOM) and
/// UTF-16 (with BOM), as produced by Windows editors.
fn decode_manifest_bytes(data: Vec<u8>) -> Result<String, String> {
    if data.starts_with(&[0xFF, 0xFE]) {
        let words: Vec<u16> = data[2..].chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
        return String::from_utf16(&words).map_err(|_| "manifest is not valid UTF-16LE".to_string());
    }
    if data.starts_with(&[0xFE, 0xFF]) {
        let words: Vec<u16> = data[2..].chunks_exact(2).map(|c| u16::from_be_bytes([c[0], c[1]])).collect();
        return String::from_utf16(&words).map_err(|_| "manifest is not valid UTF-16BE".to_string());
    }
    String::from_utf8(data)
        .map(|s| s.trim_start_matches('\u{feff}').to_string())
        .map_err(|_| "manifest is not valid UTF-8".to_string())
}

fn wininet_get(url: &str) -> Result<Vec<u8>, String> {
    unsafe {
        let agent = to_wide("rwsl");
        let session = InternetOpenW(agent.as_ptr(), INTERNET_OPEN_TYPE_PRECONFIG, null(), null(), 0);
        if session.is_null() {
            return Err(format!("InternetOpenW failed: {}", wininet_error(GetLastError())));
        }
        // Apply connect/send/receive timeouts to the session handle.
        for option in [INTERNET_OPTION_CONNECT_TIMEOUT, INTERNET_OPTION_SEND_TIMEOUT, INTERNET_OPTION_RECEIVE_TIMEOUT] {
            let mut timeout = MANIFEST_TIMEOUT_MS;
            InternetSetOptionW(session, option, &mut timeout as *mut u32 as *mut c_void, std::mem::size_of::<u32>() as u32);
        }

        let wide_url = to_wide(url);
        let flags = INTERNET_FLAG_RELOAD | INTERNET_FLAG_NO_UI | INTERNET_FLAG_NO_CACHE_WRITE;
        let request = InternetOpenUrlW(session, wide_url.as_ptr(), null(), 0, flags, 0);
        if request.is_null() {
            let code = GetLastError();
            InternetCloseHandle(session);
            return Err(wininet_error(code));
        }

        let mut out = Vec::new();
        let mut buf = [0u8; 8192];
        loop {
            let mut read: u32 = 0;
            if InternetReadFile(request, buf.as_mut_ptr(), buf.len() as u32, &mut read) == 0 {
                let code = GetLastError();
                InternetCloseHandle(request);
                InternetCloseHandle(session);
                return Err(wininet_error(code));
            }
            if read == 0 {
                break;
            }
            out.extend_from_slice(&buf[..read as usize]);
            if out.len() > MAX_MANIFEST_BYTES {
                InternetCloseHandle(request);
                InternetCloseHandle(session);
                return Err(format!("manifest is larger than {MAX_MANIFEST_BYTES} bytes"));
            }
        }
        InternetCloseHandle(request);
        InternetCloseHandle(session);
        Ok(out)
    }
}

fn wininet_error(code: u32) -> String {
    let name = match code {
        12002 => Some("Wsl/WININET_E_TIMEOUT: the operation timed out"),
        12007 => Some("Wsl/WININET_E_NAME_NOT_RESOLVED: the server name could not be resolved"),
        12029 => Some("Wsl/WININET_E_CANNOT_CONNECT: could not connect to the server"),
        12030 => Some("Wsl/WININET_E_CONNECTION_ABORTED: the connection was aborted"),
        12031 => Some("Wsl/WININET_E_CONNECTION_RESET: the connection was reset"),
        12057 => Some("Wsl/WININET_E_SEC_CERT_REVOKED: the server certificate was revoked"),
        12175 => Some("Wsl/WININET_E_SECURITY_CHANNEL_ERROR: TLS negotiation failed"),
        _ => None,
    };
    match name {
        Some(text) => format!("{text} (WinINet error {code})"),
        None => format!("WinINet error {code}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_file_url_manifest() {
        let path = std::env::temp_dir().join("rwsl_online_manifest_test.json");
        let content = r#"{"ModernDistributions": {"F": [{"Name": "Foo", "FriendlyName": "Foo Linux", "Amd64Url": {"Url": "x"}}]}}"#;
        std::fs::write(&path, content).unwrap();
        let url = format!("file:///{}", path.display().to_string().replace('\\', "/"));
        let text = fetch_manifest_text(&url).unwrap();
        assert_eq!(text, content);
        let manifest = parse_manifest(&text).unwrap();
        assert_eq!(manifest.online_entries(false)[0].name, "Foo");
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn decodes_boms_and_rejects_other_schemes() {
        let utf16: Vec<u8> = [0xFF, 0xFE].iter().copied().chain("{}".encode_utf16().flat_map(|w| w.to_le_bytes())).collect();
        assert_eq!(decode_manifest_bytes(utf16).unwrap(), "{}");
        assert_eq!(decode_manifest_bytes(vec![0xEF, 0xBB, 0xBF, b'{', b'}']).unwrap(), "{}");
        assert!(fetch_manifest_text("ftp://example.com/x.json").unwrap_err().contains("unsupported URL scheme"));
    }
}