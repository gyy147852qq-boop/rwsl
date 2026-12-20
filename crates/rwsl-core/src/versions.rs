//! Recovery of the compile-time version strings embedded in WSL's own
//! binaries (`libwsl.dll` / `wsl.exe`).
//!
//! `wsl.exe --version` prints seven lines. The package version comes from the
//! registry (`HKLM\…\Lxss\MSI\Version`), and the Windows build from
//! `RtlGetVersion`-style registry values, but the other five are compile-time
//! macros (`KERNEL_VERSION`, `WSLG_VERSION`, `MSRDC_VERSION`,
//! `DIRECT3D_VERSION`, `DXCORE_VERSION`) baked into `wsl.exe`'s string
//! literals. In the installed binaries those five literals sit next to each
//! other in the read-only data section, in this order:
//!
//! ```text
//!   <DXCore> <Direct3D> <MSRDC> <WSLg> <Kernel>
//! ```
//!
//! (the reverse of the order in which `WslClient.cpp` passes them to the
//! localized version message). [`parse_embedded_versions`] scans a PE image
//! for that five-string sequence, checking each string's structure so that
//! unrelated data cannot be mistaken for the block.

/// Version strings extracted from WSL's embedded literal block.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct EmbeddedVersions {
    pub kernel: String,
    pub wslg: String,
    pub msrdc: String,
    pub direct3d: String,
    pub dxcore: String,
}

/// Scans `data` (the bytes of `libwsl.dll` or `wsl.exe`) for the contiguous
/// five-string version block. Returns `None` when no structurally valid block
/// is present (for example after a toolchain or layout change), so callers
/// can omit those lines instead of printing wrong values.
pub fn parse_embedded_versions(data: &[u8]) -> Option<EmbeddedVersions> {
    let mut recent: Vec<String> = Vec::with_capacity(5);
    let mut i = 0usize;
    let mut zeros_since_last = 0usize;
    let len = data.len();

    while i < len {
        let b = data[i];
        if b == 0 {
            zeros_since_last += 1;
            i += 1;
            continue;
        }
        // String literals are printable ASCII runs terminated by a NUL byte.
        if is_printable(b) {
            let start = i;
            let mut end = i;
            while end < len && is_printable(data[end]) && end - start < 64 {
                end += 1;
            }
            if end < len && data[end] == 0 && end - start >= 3 {
                if !recent.is_empty() && zeros_since_last > 16 {
                    recent.clear();
                }
                let text = std::str::from_utf8(&data[start..end]).unwrap_or("").to_string();
                if recent.len() == 5 {
                    recent.remove(0);
                }
                recent.push(text);
                if recent.len() == 5 {
                    if let Some(v) = classify_block(&recent) {
                        return Some(v);
                    }
                }
                zeros_since_last = 1;
                i = end + 1;
                continue;
            }
        }
        // Any other byte (code, non-ASCII data) breaks a candidate block.
        recent.clear();
        zeros_since_last = 0;
        i += 1;
    }
    None
}

fn is_printable(b: u8) -> bool {
    (0x21..=0x7e).contains(&b)
}

fn classify_block(s: &[String]) -> Option<EmbeddedVersions> {
    let [dxcore, direct3d, msrdc, wslg, kernel] = s else {
        return None;
    };
    if !is_dxcore(dxcore) || !is_direct3d(direct3d) || !is_simple_version(msrdc, 3) || !is_simple_version(wslg, 3) || !is_kernel(kernel) {
        return None;
    }
    Some(EmbeddedVersions {
        kernel: kernel.clone(),
        wslg: wslg.clone(),
        msrdc: msrdc.clone(),
        direct3d: direct3d.clone(),
        dxcore: dxcore.clone(),
    })
}

fn is_digits(s: &str) -> bool {
    !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit())
}

fn is_simple_version(s: &str, parts: usize) -> bool {
    let mut count = 0usize;
    for part in s.split('.') {
        if !is_digits(part) {
            return false;
        }
        count += 1;
    }
    count == parts
}

fn is_dxcore(s: &str) -> bool {
    // e.g. "10.0.26100.1-240331-1435.ge-release"
    let Some(stem) = s.strip_suffix(".ge-release") else {
        return false;
    };
    if !s.starts_with("10.") {
        return false;
    }
    // stem: <4 numeric parts>-<digits>-<digits>
    let parts: Vec<&str> = stem.split('-').collect();
    parts.len() == 3 && is_simple_version(parts[0], 4) && is_digits(parts[1]) && is_digits(parts[2])
}

fn is_direct3d(s: &str) -> bool {
    // e.g. "1.611.1-81528511"
    let Some((left, right)) = s.split_once('-') else {
        return false;
    };
    is_simple_version(left, 3) && is_digits(right)
}

fn is_kernel(s: &str) -> bool {
    // e.g. "6.18.40.1-1" or "6.6.87.2-microsoft-standard-WSL2"
    let Some((left, right)) = s.split_once('-') else {
        return false;
    };
    if !is_simple_version(left, 4) || right.is_empty() {
        return false;
    }
    right.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'.' || b == b'-')
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture(dxcore: &str, d3d: &str, msrdc: &str, wslg: &str, kernel: &str) -> Vec<u8> {
        let mut data = Vec::new();
        data.extend_from_slice(b"\x00\x00junk \x01\x02 code before the block\x00");
        for s in [dxcore, d3d, msrdc, wslg, kernel] {
            data.extend_from_slice(s.as_bytes());
            data.push(0);
            data.extend_from_slice(&[0u8; 4]);
        }
        data.extend_from_slice(b"more trailing bytes");
        data
    }

    #[test]
    fn parses_observed_wsl_literal_block() {
        let data = fixture(
            "10.0.26100.1-240331-1435.ge-release",
            "1.611.1-81528511",
            "1.2.7214",
            "1.0.79",
            "6.18.40.1-1",
        );
        let v = parse_embedded_versions(&data).unwrap();
        assert_eq!(v.dxcore, "10.0.26100.1-240331-1435.ge-release");
        assert_eq!(v.direct3d, "1.611.1-81528511");
        assert_eq!(v.msrdc, "1.2.7214");
        assert_eq!(v.wslg, "1.0.79");
        assert_eq!(v.kernel, "6.18.40.1-1");
    }

    #[test]
    fn accepts_old_kernel_suffix_and_noisy_neighbours() {
        let data = fixture(
            "10.0.22621.1-240331-1435.ge-release",
            "1.2.3-45678901",
            "1.2.5000",
            "1.0.60",
            "6.6.87.2-microsoft-standard-WSL2",
        );
        let v = parse_embedded_versions(&data).unwrap();
        assert_eq!(v.kernel, "6.6.87.2-microsoft-standard-WSL2");
        assert_eq!(v.wslg, "1.0.60");
    }

    #[test]
    fn rejects_wrong_order_or_missing_entries() {
        // Swapped DXCore / Direct3D strings do not match the block structure.
        let reordered = fixture(
            "1.611.1-81528511",
            "10.0.26100.1-240331-1435.ge-release",
            "1.2.7214",
            "1.0.79",
            "6.18.40.1-1",
        );
        assert_eq!(parse_embedded_versions(&reordered), None);
        // A non-ASCII byte inside the block breaks adjacency.
        let mut broken = fixture(
            "10.0.26100.1-240331-1435.ge-release",
            "1.611.1-81528511",
            "1.2.7214",
            "1.0.79",
            "6.18.40.1-1",
        );
        let pos = broken.windows(5).position(|w| w == b"1.2.7").unwrap();
        broken[pos] = 0xff;
        assert_eq!(parse_embedded_versions(&broken), None);
        assert_eq!(parse_embedded_versions(b""), None);
        assert_eq!(parse_embedded_versions(b"no version strings here"), None);
    }
}