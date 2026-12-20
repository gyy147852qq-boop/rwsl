//! Parser for the INI-style configuration files WSL uses:
//!
//! * `%USERPROFILE%\.wslconfig` — global settings for the WSL VM
//!   (`[wsl2] memory=8GB`, `[experimental] autoProxy=true`, …).
//! * `/etc/wsl.conf` — per-distribution settings (`[boot] systemd=true`,
//!   `[automount] enabled=true`, …).
//!
//! The parser is deliberately small and dependency-free: sections and keys are
//! matched case-insensitively (as WSL does), surrounding whitespace is
//! trimmed, full-line comments start with `#` or `;`, and a trailing comment
//! is stripped when preceded by whitespace (`key = value # comment`).

use std::fmt;

/// A parsed INI document that remembers the original section/key order.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Ini {
    sections: Vec<Section>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Section {
    pub name: String,
    pub entries: Vec<(String, String)>,
}

impl Ini {
    /// Parses INI text. Never fails: malformed lines are ignored.
    pub fn parse(text: &str) -> Ini {
        let mut sections: Vec<Section> = Vec::new();
        let mut current: Option<usize> = None;

        for raw_line in text.lines() {
            let line = raw_line.trim().trim_start_matches('\u{feff}');
            if line.is_empty() || line.starts_with('#') || line.starts_with(';') {
                continue;
            }

            if let Some(rest) = line.strip_prefix('[') {
                if let Some(end) = rest.find(']') {
                    let name = rest[..end].trim().to_ascii_lowercase();
                    sections.push(Section { name, entries: Vec::new() });
                    current = Some(sections.len() - 1);
                    continue;
                }
            }

            let Some(eq) = line.find('=') else { continue };
            let key = line[..eq].trim().to_ascii_lowercase();
            if key.is_empty() {
                continue;
            }
            let value = strip_inline_comment(line[eq + 1..].trim()).trim().to_string();

            // Keys before any section header belong to an implicit "" section.
            let idx = match current {
                Some(idx) => idx,
                None => {
                    sections.push(Section { name: String::new(), entries: Vec::new() });
                    current = Some(sections.len() - 1);
                    sections.len() - 1
                }
            };
            sections[idx].entries.push((key, value));
        }

        Ini { sections }
    }

    pub fn sections(&self) -> &[Section] {
        &self.sections
    }

    /// Looks up `key` in `section` (both case-insensitive). The last
    /// occurrence wins, matching common INI readers.
    pub fn get(&self, section: &str, key: &str) -> Option<&str> {
        let section = section.to_ascii_lowercase();
        let key = key.to_ascii_lowercase();
        self.sections
            .iter()
            .filter(|s| s.name == section)
            .flat_map(|s| s.entries.iter())
            .rev()
            .find(|(k, _)| *k == key)
            .map(|(_, v)| v.as_str())
    }

    pub fn get_bool(&self, section: &str, key: &str) -> Option<bool> {
        match self.get(section, key)?.to_ascii_lowercase().as_str() {
            "true" | "1" | "yes" | "on" => Some(true),
            "false" | "0" | "no" | "off" => Some(false),
            _ => None,
        }
    }

    pub fn get_u32(&self, section: &str, key: &str) -> Option<u32> {
        self.get(section, key)?.trim().parse().ok()
    }

    pub fn is_empty(&self) -> bool {
        self.sections.iter().all(|s| s.entries.is_empty())
    }
}

fn strip_inline_comment(value: &str) -> &str {
    let bytes = value.as_bytes();
    for i in 0..bytes.len() {
        if (bytes[i] == b'#' || bytes[i] == b';') && i > 0 && bytes[i - 1].is_ascii_whitespace() {
            return &value[..i];
        }
    }
    value
}

/// `.wslconfig` — the global WSL configuration file (`%USERPROFILE%\.wslconfig`).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct WslConfig {
    pub ini: Ini,
}

/// Settings from the `[wsl2]` section of `.wslconfig`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Wsl2Settings {
    /// `memory` — VM memory limit in bytes.
    pub memory_bytes: Option<u64>,
    /// `processors` — number of virtual processors.
    pub processors: Option<u32>,
    /// `swap` — swap file size in bytes (`0` disables swap).
    pub swap_bytes: Option<u64>,
    /// `swapFile` — custom swap file location.
    pub swap_file: Option<String>,
    /// `kernel` — custom kernel path.
    pub kernel: Option<String>,
    /// `kernelCommandLine` — extra kernel command line.
    pub kernel_command_line: Option<String>,
    /// `networkingMode` — `nat` (default) or `mirrored`.
    pub networking_mode: Option<String>,
    /// `nestedVirtualization` — expose nested virtualization.
    pub nested_virtualization: Option<bool>,
    /// `dnsTunneling`
    pub dns_tunneling: Option<bool>,
    /// `autoProxy`
    pub auto_proxy: Option<bool>,
    /// `firewall`
    pub firewall: Option<bool>,
    /// `localhostForwarding`
    pub localhost_forwarding: Option<bool>,
}

impl WslConfig {
    pub fn parse(text: &str) -> WslConfig {
        WslConfig { ini: Ini::parse(text) }
    }

    pub fn wsl2(&self) -> Wsl2Settings {
        use crate::size::parse_size;
        let ini = &self.ini;
        Wsl2Settings {
            memory_bytes: ini.get("wsl2", "memory").and_then(parse_size),
            processors: ini.get_u32("wsl2", "processors"),
            swap_bytes: ini.get("wsl2", "swap").and_then(parse_size),
            swap_file: ini.get("wsl2", "swapfile").map(str::to_string),
            kernel: ini.get("wsl2", "kernel").map(str::to_string),
            kernel_command_line: ini.get("wsl2", "kernelcommandline").map(str::to_string),
            networking_mode: ini.get("wsl2", "networkingmode").map(str::to_string),
            nested_virtualization: ini.get_bool("wsl2", "nestedvirtualization"),
            dns_tunneling: ini.get_bool("wsl2", "dnstunneling"),
            auto_proxy: ini.get_bool("wsl2", "autoproxy").or_else(|| ini.get_bool("experimental", "autoproxy")),
            firewall: ini.get_bool("wsl2", "firewall"),
            localhost_forwarding: ini.get_bool("wsl2", "localhostforwarding"),
        }
    }

    /// Experimental toggles, several of which moved to `[wsl2]` in newer builds.
    pub fn experimental(&self) -> Vec<(String, String)> {
        self.ini
            .sections()
            .iter()
            .filter(|s| s.name == "experimental")
            .flat_map(|s| s.entries.iter().cloned())
            .collect()
    }
}

/// `wsl.conf` — the per-distribution configuration file (`/etc/wsl.conf`).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct WslConf {
    pub ini: Ini,
}

/// Settings from `[boot]` of `wsl.conf`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct BootSettings {
    pub systemd: Option<bool>,
    pub command: Option<String>,
}

/// Settings from `[automount]` of `wsl.conf`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AutomountSettings {
    pub enabled: Option<bool>,
    /// Mount root, default `/mnt/`.
    pub root: Option<String>,
    pub options: Option<String>,
}

impl WslConf {
    pub fn parse(text: &str) -> WslConf {
        WslConf { ini: Ini::parse(text) }
    }

    pub fn boot(&self) -> BootSettings {
        BootSettings {
            systemd: self.ini.get_bool("boot", "systemd"),
            command: self.ini.get("boot", "command").map(str::to_string),
        }
    }

    pub fn automount(&self) -> AutomountSettings {
        AutomountSettings {
            enabled: self.ini.get_bool("automount", "enabled"),
            root: self.ini.get("automount", "root").map(str::to_string),
            options: self.ini.get("automount", "options").map(str::to_string),
        }
    }

    pub fn network(&self) -> (Option<bool>, Option<bool>) {
        (self.ini.get_bool("network", "generatehosts"), self.ini.get_bool("network", "generateresolvconf"))
    }

    pub fn interop(&self) -> (Option<bool>, Option<bool>) {
        (self.ini.get_bool("interop", "enabled"), self.ini.get_bool("interop", "appendwindowspath"))
    }

    pub fn user(&self) -> (Option<String>, Option<String>) {
        (
            self.ini.get("user", "default").map(str::to_string),
            self.ini.get("user", "defaultuid").map(str::to_string),
        )
    }
}

/// Error produced by the `FromStr` implementations below.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConfigParseError(pub String);

impl fmt::Display for ConfigParseError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for ConfigParseError {}

#[cfg(test)]
mod tests {
    use super::*;

    // Verbatim copy of a real %USERPROFILE%\.wslconfig found on the test machine.
    const REAL_WSLCONFIG: &str = "\
[wsl2]
memory=8GB
processors=24
swap=4GB
nestedVirtualization=false
networkingMode=mirrored

[experimental]
autoProxy=true
";

    #[test]
    fn parses_real_wslconfig() {
        let cfg = WslConfig::parse(REAL_WSLCONFIG);
        let wsl2 = cfg.wsl2();
        assert_eq!(wsl2.memory_bytes, Some(8 << 30));
        assert_eq!(wsl2.processors, Some(24));
        assert_eq!(wsl2.swap_bytes, Some(4 << 30));
        assert_eq!(wsl2.nested_virtualization, Some(false));
        assert_eq!(wsl2.networking_mode.as_deref(), Some("mirrored"));
        assert_eq!(wsl2.auto_proxy, Some(true));
        assert_eq!(cfg.experimental(), vec![("autoproxy".to_string(), "true".to_string())]);
    }

    #[test]
    fn empty_config_yields_none() {
        let cfg = WslConfig::parse("");
        assert_eq!(cfg.wsl2(), Wsl2Settings::default());
        assert!(cfg.experimental().is_empty());
    }

    #[test]
    fn handles_comments_whitespace_and_case() {
        let text = "\u{feff}# top comment\n; another\n[WSL2]\n  Memory = 16 GB  # half of RAM\nProcessors=8\nunknown line without equals\n\n[experimental]\nsparseVhd=true\n";
        let cfg = WslConfig::parse(text);
        assert_eq!(cfg.wsl2().memory_bytes, Some(16 << 30));
        assert_eq!(cfg.wsl2().processors, Some(8));
        assert_eq!(cfg.ini.get("experimental", "sparsevhd"), Some("true"));
    }

    #[test]
    fn last_duplicate_key_wins() {
        let cfg = WslConfig::parse("[wsl2]\nmemory=4GB\nmemory=6GB\n");
        assert_eq!(cfg.wsl2().memory_bytes, Some(6 << 30));
    }

    #[test]
    fn parses_wsl_conf() {
        let text = "[boot]\nsystemd=true\n\n[automount]\nenabled = true\nroot = /mnt/\noptions = \"metadata,umask=22\"\n\n[network]\ngenerateHosts=false\n\n[interop]\nenabled=true\nappendWindowsPath = false\n\n[user]\ndefault=dev\n";
        let conf = WslConf::parse(text);
        assert_eq!(conf.boot().systemd, Some(true));
        let autm = conf.automount();
        assert_eq!(autm.enabled, Some(true));
        assert_eq!(autm.root.as_deref(), Some("/mnt/"));
        assert_eq!(autm.options.as_deref(), Some("\"metadata,umask=22\""));
        assert_eq!(conf.network(), (Some(false), None));
        assert_eq!(conf.interop(), (Some(true), Some(false)));
        assert_eq!(conf.user().0.as_deref(), Some("dev"));
    }

    #[test]
    fn u32_accessor_rejects_non_numeric() {
        let ini = Ini::parse("[wsl2]\nprocessors=auto\n");
        assert_eq!(ini.get_u32("wsl2", "processors"), None);
        assert_eq!(ini.get_u32("wsl2", "missing"), None);
    }
}
