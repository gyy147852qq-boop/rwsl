//! Read access to the WSL registry state under
//! `HKCU\Software\Microsoft\Windows\CurrentVersion\Lxss` plus a few
//! machine-wide values (`HKLM\…\Lxss\MSI`, Windows build number).
//!
//! This mirrors `DistributionRegistration.cpp` from the WSL repository: every
//! distribution is a subkey named after its GUID with values such as
//! `DistributionName`, `BasePath`, `Version`, `Flags`, `DefaultUid`.

use std::ffi::c_void;
use std::ptr::null_mut;

use rwsl_core::guid::Guid;

use crate::error::Error;
use crate::strings::{from_wide_buf, to_wide};
use crate::win32::*;

const LXSS_KEY: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\Lxss";

struct Key(HKEY);

impl Drop for Key {
    fn drop(&mut self) {
        unsafe {
            RegCloseKey(self.0);
        }
    }
}

fn open_key_ex(root: HKEY, subkey: &str, sam: u32) -> Result<Key, u32> {
    let wide = to_wide(subkey);
    let mut h: HKEY = null_mut();
    let rc = unsafe { RegOpenKeyExW(root, wide.as_ptr(), 0, sam, &mut h) };
    if rc == ERROR_SUCCESS && !h.is_null() {
        Ok(Key(h))
    } else {
        Err(rc as u32)
    }
}

fn open_key(root: HKEY, subkey: &str, sam: u32) -> Option<Key> {
    open_key_ex(root, subkey, sam).ok()
}

fn query_raw(key: &Key, name: &str) -> Option<(u32, Vec<u8>)> {
    let wide = to_wide(name);
    let mut ty: u32 = 0;
    let mut size: u32 = 0;
    let rc = unsafe { RegQueryValueExW(key.0, wide.as_ptr(), null_mut(), &mut ty, null_mut(), &mut size) };
    if rc != ERROR_SUCCESS {
        return None;
    }
    let mut buf = vec![0u8; size.max(1) as usize];
    let mut size2 = size;
    let rc = unsafe { RegQueryValueExW(key.0, wide.as_ptr(), null_mut(), &mut ty, buf.as_mut_ptr(), &mut size2) };
    if rc != ERROR_SUCCESS {
        return None;
    }
    buf.truncate(size2 as usize);
    Some((ty, buf))
}

fn query_string(key: &Key, name: &str) -> Option<String> {
    let (_, data) = query_raw(key, name)?;
    let words: Vec<u16> = data.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
    Some(from_wide_buf(&words))
}

fn query_u32(key: &Key, name: &str) -> Option<u32> {
    let (ty, data) = query_raw(key, name)?;
    if ty == REG_DWORD && data.len() >= 4 {
        Some(u32::from_le_bytes([data[0], data[1], data[2], data[3]]))
    } else {
        None
    }
}

fn enum_subkeys(key: &Key) -> Vec<String> {
    let mut out = Vec::new();
    let mut index = 0u32;
    loop {
        let mut buf = [0u16; 256];
        let mut len = buf.len() as u32;
        let rc = unsafe {
            RegEnumKeyExW(key.0, index, buf.as_mut_ptr(), &mut len, null_mut(), null_mut(), null_mut(), null_mut())
        };
        if rc == ERROR_NO_MORE_ITEMS || rc != ERROR_SUCCESS {
            break;
        }
        out.push(from_wide_buf(&buf[..len as usize]));
        index += 1;
    }
    out
}

/// Root-level values of the `Lxss` key.
#[derive(Debug, Clone, Default)]
pub struct LxssRoot {
    /// `DefaultVersion` — the WSL version new distributions get (1 or 2).
    pub default_version: Option<u32>,
    /// `DefaultDistribution` — GUID of the default distribution.
    pub default_distribution: Option<Guid>,
    pub nat_ip_address: Option<String>,
    pub oobe_complete: Option<u32>,
}

/// Reads the root values; `None` when WSL was never initialised for this user.
pub fn read_root() -> Option<LxssRoot> {
    let key = open_key(HKEY_CURRENT_USER, LXSS_KEY, KEY_READ)?;
    Some(LxssRoot {
        default_version: query_u32(&key, "DefaultVersion"),
        default_distribution: query_string(&key, "DefaultDistribution").and_then(|s| s.parse().ok()),
        nat_ip_address: query_string(&key, "NatIpAddress"),
        oobe_complete: query_u32(&key, "OOBEComplete"),
    })
}

/// One distribution's registration data (`DistributionRegistration`).
#[derive(Debug, Clone, Default)]
pub struct DistroRegistration {
    pub guid: Option<Guid>,
    pub name: String,
    pub base_path: Option<String>,
    pub state: Option<u32>,
    /// WSL version (1 or 2).
    pub version: Option<u32>,
    /// `LXSS_DISTRO_FLAGS_*`
    pub flags: Option<u32>,
    pub default_uid: Option<u32>,
    pub flavor: Option<String>,
    pub os_version: Option<String>,
    pub vhd_file_name: Option<String>,
    pub package_family_name: Option<String>,
    /// Set for distributions installed through the Store / MSI ("lifted") WSL.
    pub modern: bool,
    /// Full path of the distribution's VHDX, when it has one.
    pub vhd_path: Option<String>,
}

/// Enumerates every registered distribution from the registry.
pub fn read_distributions() -> Vec<DistroRegistration> {
    let Some(root) = open_key(HKEY_CURRENT_USER, LXSS_KEY, KEY_READ) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for sub in enum_subkeys(&root) {
        if !sub.starts_with('{') {
            continue;
        }
        let Some(key) = open_key(HKEY_CURRENT_USER, &format!("{LXSS_KEY}\\{sub}"), KEY_READ) else {
            continue;
        };
        let base_path = query_string(&key, "BasePath");
        let vhd_file_name = query_string(&key, "VhdFileName").or_else(|| Some("ext4.vhdx".to_string()));
        let vhd_path = match (&base_path, &vhd_file_name) {
            (Some(base), Some(file)) => Some(format!("{}\\{}", base.trim_end_matches('\\'), file)),
            _ => None,
        };
        out.push(DistroRegistration {
            guid: sub.parse().ok(),
            name: query_string(&key, "DistributionName").unwrap_or_default(),
            base_path,
            state: query_u32(&key, "State"),
            version: query_u32(&key, "Version"),
            flags: query_u32(&key, "Flags"),
            default_uid: query_u32(&key, "DefaultUid"),
            flavor: query_string(&key, "Flavor"),
            os_version: query_string(&key, "OsVersion"),
            vhd_file_name,
            package_family_name: query_string(&key, "PackageFamilyName"),
            modern: query_u32(&key, "Modern").map(|v| v != 0).unwrap_or(false),
            vhd_path,
        });
    }
    out
}

/// Name of the default distribution (registry only — no COM needed).
pub fn default_distro_name() -> Option<String> {
    let root = read_root()?;
    let guid = root.default_distribution?;
    read_distributions().into_iter().find(|d| d.guid == Some(guid)).map(|d| d.name)
}

/// `HKLM\SOFTWARE\Microsoft\Windows\CurrentVersion\Lxss\MSI`
#[derive(Debug, Clone, Default)]
pub struct MsiInfo {
    pub version: Option<String>,
    pub install_location: Option<String>,
    pub product_code: Option<String>,
}

pub fn msi_info() -> Option<MsiInfo> {
    let key = open_key(HKEY_LOCAL_MACHINE, &format!("{LXSS_KEY}\\MSI"), KEY_READ | KEY_WOW64_64KEY)?;
    Some(MsiInfo {
        version: query_string(&key, "Version"),
        install_location: query_string(&key, "InstallLocation"),
        product_code: query_string(&key, "ProductCode"),
    })
}

/// Machine-wide `DistributionListUrl` / `DistributionListUrlAppend` values
/// under `HKLM\SOFTWARE\Microsoft\Windows\CurrentVersion\Lxss`, which override
/// (or extend) the built-in manifest URL used by `--list --online`. Both
/// accept `https://` URLs and `file:///C:/…` local files.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DistributionListUrls {
    pub url: Option<String>,
    pub append: Option<String>,
}

pub fn distribution_list_urls() -> DistributionListUrls {
    let Some(key) = open_key(HKEY_LOCAL_MACHINE, LXSS_KEY, KEY_READ | KEY_WOW64_64KEY) else {
        return DistributionListUrls::default();
    };
    DistributionListUrls {
        url: query_string(&key, "DistributionListUrl"),
        append: query_string(&key, "DistributionListUrlAppend"),
    }
}

/// Value name (the current user's string SID) under
/// `HKLM\SOFTWARE\Microsoft\Windows\CurrentVersion\Lxss\DebugShell`.
///
/// The `DebugShell` subkey is restricted to administrators, so a non-elevated
/// caller gets `ERROR_ACCESS_DENIED` — exactly what `wsl.exe --debug-shell`
/// checks before printing its "run as administrator" message.
pub fn debug_shell_pipe_name(sid: &str) -> Result<Option<String>, u32> {
    let base = open_key_ex(HKEY_LOCAL_MACHINE, LXSS_KEY, KEY_READ | KEY_WOW64_64KEY)?;
    let sub = to_wide("DebugShell");
    let mut h: HKEY = null_mut();
    let rc = unsafe { RegOpenKeyExW(base.0, sub.as_ptr(), 0, KEY_QUERY_VALUE, &mut h) };
    if rc == ERROR_FILE_NOT_FOUND as i32 || rc == ERROR_PATH_NOT_FOUND as i32 {
        return Ok(None);
    }
    if rc != ERROR_SUCCESS {
        return Err(rc as u32);
    }
    let key = Key(h);
    Ok(query_string(&key, sid).filter(|s| !s.is_empty()))
}

/// `HKLM\SOFTWARE\Policies\Microsoft\Windows\WSL\AllowDebugShell` (defaults
/// to allowed when the policy is absent).
pub fn debug_shell_policy_allowed() -> bool {
    let Some(key) = open_key(
        HKEY_LOCAL_MACHINE,
        "SOFTWARE\\Policies\\Microsoft\\Windows\\WSL",
        KEY_READ | KEY_WOW64_64KEY,
    ) else {
        return true;
    };
    query_u32(&key, "AllowDebugShell") != Some(0)
}

/// Windows build information from `HKLM\SOFTWARE\Microsoft\Windows NT\CurrentVersion`.
#[derive(Debug, Clone, Default)]
pub struct WindowsVersion {
    pub product_name: Option<String>,
    pub display_version: Option<String>,
    pub build: Option<u32>,
    pub ubr: Option<u32>,
}

pub fn windows_version() -> Option<WindowsVersion> {
    let key = open_key(HKEY_LOCAL_MACHINE, "SOFTWARE\\Microsoft\\Windows NT\\CurrentVersion", KEY_READ | KEY_WOW64_64KEY)?;
    let build = query_string(&key, "CurrentBuildNumber").or_else(|| query_string(&key, "CurrentBuild")).and_then(|s| s.parse().ok());
    Some(WindowsVersion {
        product_name: query_string(&key, "ProductName"),
        display_version: query_string(&key, "DisplayVersion"),
        build,
        ubr: query_u32(&key, "UBR"),
    })
}

/// Writes `DefaultVersion` (`wsl --set-default-version <1|2>`).
pub fn write_default_version(version: u32) -> Result<(), Error> {
    let key = open_key(HKEY_CURRENT_USER, LXSS_KEY, KEY_SET_VALUE).ok_or_else(|| Error::msg("the WSL registry key was not found"))?;
    let name = to_wide("DefaultVersion");
    let data = version.to_le_bytes();
    let rc = unsafe { RegSetValueExW(key.0, name.as_ptr(), 0, REG_DWORD, data.as_ptr(), data.len() as u32) };
    if rc == ERROR_SUCCESS {
        Ok(())
    } else {
        Err(Error::Win32 { context: "RegSetValueExW(DefaultVersion)", code: rc as u32 })
    }
}

/// Reads the `VS_FIXEDFILEINFO` version of a PE file (e.g. WSL's `tools\kernel`).
pub fn file_version(path: &str) -> Option<String> {
    let wide = to_wide(path);
    unsafe {
        let mut handle: u32 = 0;
        let size = GetFileVersionInfoSizeW(wide.as_ptr(), &mut handle);
        if size == 0 {
            return None;
        }
        let mut buf = vec![0u8; size as usize];
        if GetFileVersionInfoW(wide.as_ptr(), 0, size, buf.as_mut_ptr() as *mut c_void) == 0 {
            return None;
        }
        let sub = to_wide("\\");
        let mut ptr: *mut c_void = null_mut();
        let mut len: u32 = 0;
        if VerQueryValueW(buf.as_ptr() as *const c_void, sub.as_ptr(), &mut ptr, &mut len) == 0
            || len < std::mem::size_of::<VS_FIXEDFILEINFO>() as u32
        {
            return None;
        }
        let info = *(ptr as *const VS_FIXEDFILEINFO);
        Some(format!(
            "{}.{}.{}.{}",
            info.dwFileVersionMS >> 16,
            info.dwFileVersionMS & 0xffff,
            info.dwFileVersionLS >> 16,
            info.dwFileVersionLS & 0xffff
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn windows_version_is_readable() {
        let v = windows_version().expect("HKLM CurrentVersion must be readable");
        assert!(v.build.unwrap_or(0) >= 10240);
    }

    #[test]
    fn reads_current_users_lxss_root() {
        // Every Windows user has the key once WSL ran at least once; if it does
        // not exist the call simply returns None.
        if let Some(root) = read_root() {
            assert!(root.default_version.is_none() || [1, 2].contains(&root.default_version.unwrap()));
        }
    }
}
