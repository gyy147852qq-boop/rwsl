//! Version information for `--version` / `-v`.
//!
//! `wsl.exe --version` prints seven lines: the WSL package version (registry
//! `HKLM\…\Lxss\MSI\Version`), five compile-time component versions, and the
//! Windows build. The component versions are not exposed through any API or
//! registry value, so `rwsl` recovers them from the literal block embedded in
//! the installed `libwsl.dll` (falling back to `wsl.exe`) — see
//! [`rwsl_core::versions`]. If the block cannot be located the affected lines
//! are omitted rather than guessed.

use rwsl_core::versions::parse_embedded_versions;

use crate::registry;

/// Resolved values for the lines of `--version`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct WslVersions {
    pub wsl: Option<String>,
    pub kernel: Option<String>,
    pub wslg: Option<String>,
    pub msrdc: Option<String>,
    pub direct3d: Option<String>,
    pub dxcore: Option<String>,
}

/// Directory where the MSI/Store package of WSL is installed.
pub fn install_dir() -> Option<String> {
    resolve_install_dir(registry::msi_info().as_ref())
}

fn resolve_install_dir(msi: Option<&registry::MsiInfo>) -> Option<String> {
    if let Some(location) = msi.and_then(|m| m.install_location.as_deref()) {
        let trimmed = location.trim().trim_end_matches('\\');
        if !trimmed.is_empty() {
            return Some(trimmed.to_string());
        }
    }
    std::env::var_os("ProgramFiles").map(|p| format!("{}\\WSL", p.to_string_lossy().trim_end_matches('\\')))
}

/// Reads all version lines, matching the values `wsl.exe --version` prints.
pub fn wsl_versions() -> WslVersions {
    let msi = registry::msi_info();
    let dir = resolve_install_dir(msi.as_ref());
    let mut info = WslVersions {
        wsl: msi
            .as_ref()
            .and_then(|m| m.version.clone())
            .filter(|v| !v.trim().is_empty())
            .or_else(|| {
                dir.as_ref()
                    .and_then(|d| registry::file_version(&format!("{d}\\wsl.exe")))
            }),
        ..Default::default()
    };

    if let Some(dir) = dir.as_deref() {
        let embedded = std::fs::read(format!("{dir}\\libwsl.dll"))
            .or_else(|_| std::fs::read(format!("{dir}\\wsl.exe")))
            .ok()
            .and_then(|data| parse_embedded_versions(&data));
        if let Some(v) = embedded {
            info.kernel = Some(v.kernel);
            info.wslg = Some(v.wslg);
            info.msrdc = Some(v.msrdc);
            info.direct3d = Some(v.direct3d);
            info.dxcore = Some(v.dxcore);
        }
        if info.msrdc.is_none() {
            // msrdc.exe carries the same version as a PE resource (e.g.
            // 1.2.7214.0), while wsl.exe prints it without a trailing zero.
            info.msrdc = registry::file_version(&format!("{dir}\\msrdc.exe")).map(|v| trim_trailing_zero(&v));
        }
    }

    info
}

fn trim_trailing_zero(version: &str) -> String {
    let parts: Vec<&str> = version.split('.').collect();
    if parts.len() == 4 && parts[3] == "0" {
        parts[..3].join(".")
    } else {
        version.to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn trims_only_a_trailing_zero_component() {
        assert_eq!(trim_trailing_zero("1.2.7214.0"), "1.2.7214");
        assert_eq!(trim_trailing_zero("1.2.7214.3"), "1.2.7214.3");
        assert_eq!(trim_trailing_zero("1.2.7214"), "1.2.7214");
    }

    #[test]
    fn install_dir_resolution_prefers_registry_location() {
        let msi = registry::MsiInfo {
            version: Some("3.0.1.0".into()),
            install_location: Some("C:\\Custom\\WSL\\".into()),
            product_code: None,
        };
        assert_eq!(resolve_install_dir(Some(&msi)).as_deref(), Some("C:\\Custom\\WSL"));
        let empty = registry::MsiInfo { version: None, install_location: Some("  \\".into()), product_code: None };
        let fallback = resolve_install_dir(Some(&empty));
        assert!(fallback.is_none() || fallback.unwrap().ends_with("\\WSL"));
    }
}