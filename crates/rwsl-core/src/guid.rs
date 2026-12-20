//! Windows `GUID` with the same memory layout as the Win32 structure, plus
//! the well-known COM identifiers used by the WSL service.

use std::fmt;
use std::str::FromStr;

/// A Windows GUID (`{xxxxxxxx-xxxx-xxxx-xxxx-xxxxxxxxxxxx}`), layout-compatible
/// with the `GUID` structure from `guiddef.h`.
#[repr(C)]
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub struct Guid {
    pub data1: u32,
    pub data2: u16,
    pub data3: u16,
    pub data4: [u8; 8],
}

impl Guid {
    pub const ZERO: Guid = Guid { data1: 0, data2: 0, data3: 0, data4: [0; 8] };

    pub const fn new(data1: u32, data2: u16, data3: u16, data4: [u8; 8]) -> Self {
        Self { data1, data2, data3, data4 }
    }

    pub fn is_zero(&self) -> bool {
        self.data1 == 0 && self.data2 == 0 && self.data3 == 0 && self.data4 == [0; 8]
    }

    /// Decodes the 16-byte little-endian (mixed-endian) GUID memory layout.
    pub const fn from_le_bytes(b: [u8; 16]) -> Guid {
        Guid {
            data1: u32::from_le_bytes([b[0], b[1], b[2], b[3]]),
            data2: u16::from_le_bytes([b[4], b[5]]),
            data3: u16::from_le_bytes([b[6], b[7]]),
            data4: [b[8], b[9], b[10], b[11], b[12], b[13], b[14], b[15]],
        }
    }

    /// Encodes to the 16-byte little-endian GUID memory layout.
    pub const fn to_le_bytes(&self) -> [u8; 16] {
        let d1 = self.data1.to_le_bytes();
        let d2 = self.data2.to_le_bytes();
        let d3 = self.data3.to_le_bytes();
        [
            d1[0], d1[1], d1[2], d1[3], d2[0], d2[1], d3[0], d3[1], self.data4[0], self.data4[1], self.data4[2],
            self.data4[3], self.data4[4], self.data4[5], self.data4[6], self.data4[7],
        ]
    }
}

impl fmt::Display for Guid {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{{{:08x}-{:04x}-{:04x}-{:02x}{:02x}-{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}}}",
            self.data1,
            self.data2,
            self.data3,
            self.data4[0],
            self.data4[1],
            self.data4[2],
            self.data4[3],
            self.data4[4],
            self.data4[5],
            self.data4[6],
            self.data4[7]
        )
    }
}

impl fmt::Debug for Guid {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(self, f)
    }
}

/// Error returned when a string is not a valid GUID.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParseGuidError;

impl fmt::Display for ParseGuidError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("invalid GUID")
    }
}

impl std::error::Error for ParseGuidError {}

impl FromStr for Guid {
    type Err = ParseGuidError;

    /// Accepts `{...}`, upper/lower case and with or without hyphens.
    fn from_str(s: &str) -> Result<Self, Self::Err> {
        let trimmed = s.trim();
        let trimmed = trimmed.strip_prefix('{').unwrap_or(trimmed);
        let trimmed = trimmed.strip_suffix('}').unwrap_or(trimmed);
        let hex: Vec<u8> = trimmed.bytes().filter(|b| *b != b'-').collect();
        if hex.len() != 32 || !hex.iter().all(|b| b.is_ascii_hexdigit()) {
            return Err(ParseGuidError);
        }
        let mut bytes = [0u8; 16];
        for (i, byte) in bytes.iter_mut().enumerate() {
            let hi = (hex[i * 2] as char).to_digit(16).ok_or(ParseGuidError)?;
            let lo = (hex[i * 2 + 1] as char).to_digit(16).ok_or(ParseGuidError)?;
            *byte = ((hi << 4) | lo) as u8;
        }
        // The textual form lists Data1/Data2/Data3 most-significant byte first
        // while the in-memory (COM) layout stores them little-endian.
        Ok(Guid {
            data1: u32::from_be_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]),
            data2: u16::from_be_bytes([bytes[4], bytes[5]]),
            data3: u16::from_be_bytes([bytes[6], bytes[7]]),
            data4: [bytes[8], bytes[9], bytes[10], bytes[11], bytes[12], bytes[13], bytes[14], bytes[15]],
        })
    }
}

// ---------------------------------------------------------------------------
// Well-known COM identifiers (from microsoft/WSL: src/windows/service/inc/wslservice.idl)
// ---------------------------------------------------------------------------

/// CLSID of the lifted (Store / MSI) WSL service session object.
pub const CLSID_LXSS_USER_SESSION: Guid =
    Guid::new(0xa9b7a1b9, 0x0671, 0x405c, [0x95, 0xf1, 0xe0, 0x61, 0x2c, 0xb4, 0xce, 0x7e]);

/// CLSID of the in-box (Windows component) WSL service session object.
pub const CLSID_LXSS_USER_SESSION_INBOX: Guid =
    Guid::new(0x4f476546, 0xb412, 0x4579, [0xb6, 0x4c, 0x12, 0x3d, 0xf3, 0x31, 0xe3, 0xd6]);

/// IID of `ILxssUserSession`.
pub const IID_ILXSS_USER_SESSION: Guid =
    Guid::new(0x38541bdc, 0xf54f, 0x4ceb, [0x85, 0xd0, 0x37, 0xf0, 0xf3, 0xd2, 0x61, 0x7e]);

/// IID of `IClientSecurity` (needed to set the dynamic-cloaking blanket).
pub const IID_ICLIENT_SECURITY: Guid = Guid::new(0x0000013d, 0, 0, [0xc0, 0, 0, 0, 0, 0, 0, 0x46]);

/// GUID of the hidden WSL 2 system distribution (the WSLg host), from
/// `wslservice.idl`: `WSL2_SYSTEM_DISTRO_GUID`.
pub const WSL2_SYSTEM_DISTRO_GUID: Guid =
    Guid::new(0x20170608, 0x0542, 0x2019, [0x07, 0x29, 0x00, 0x11, 0x20, 0x12, 0x02, 0x14]);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn display_is_lowercase_braced() {
        let g = CLSID_LXSS_USER_SESSION;
        assert_eq!(g.to_string(), "{a9b7a1b9-0671-405c-95f1-e0612cb4ce7e}");
    }

    #[test]
    fn parse_roundtrip() {
        for s in [
            "{a9b7a1b9-0671-405c-95f1-e0612cb4ce7e}",
            "A9B7A1B9-0671-405C-95F1-E0612CB4CE7E",
            "{a9b7a1b90671405c95f1e0612cb4ce7e}",
            "  a9b7a1b9-0671-405c-95f1-e0612cb4ce7e  ",
        ] {
            let g: Guid = s.parse().unwrap();
            assert_eq!(g, CLSID_LXSS_USER_SESSION, "input: {s}");
        }
    }

    #[test]
    fn parse_rejects_garbage() {
        assert!("not-a-guid".parse::<Guid>().is_err());
        assert!("{a9b7a1b9-0671-405c-95f1-e0612cb4ce7}".parse::<Guid>().is_err());
        assert!("zzzzzzzz-0671-405c-95f1-e0612cb4ce7e".parse::<Guid>().is_err());
    }

    #[test]
    fn bytes_layout_matches_win32_memory() {
        // What the registry stores as REG_BINARY for a GUID: little-endian
        // Data1/Data2/Data3 followed by the raw Data4 bytes.
        let bytes = [0x09, 0x85, 0x03, 0xc5, 0xa8, 0x52, 0x03, 0x41, 0x92, 0xb5, 0x20, 0x09, 0xaf, 0x74, 0xe2, 0xba];
        let g = Guid::from_le_bytes(bytes);
        assert_eq!(g.to_string(), "{c5038509-52a8-4103-92b5-2009af74e2ba}");
        assert_eq!(g.to_le_bytes(), bytes);
    }

    #[test]
    fn zero_guid() {
        assert!(Guid::ZERO.is_zero());
        assert!(!IID_ILXSS_USER_SESSION.is_zero());
        assert_eq!(CLSID_LXSS_USER_SESSION_INBOX.to_string(), "{4f476546-b412-4579-b64c-123df331e3d6}");
        assert_eq!(IID_ILXSS_USER_SESSION.to_string(), "{38541bdc-f54f-4ceb-85d0-37f0f3d2617e}");
        assert_eq!(IID_ICLIENT_SECURITY.to_string(), "{0000013d-0000-0000-c000-000000000046}");
        assert_eq!(WSL2_SYSTEM_DISTRO_GUID.to_string(), "{20170608-0542-2019-0729-001120120214}");
    }
}
