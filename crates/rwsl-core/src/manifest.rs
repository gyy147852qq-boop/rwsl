//! Parser for the WSL distribution manifest (`DistributionInfo.json`), the
//! JSON document used by `wsl --list --online` and `wsl --install`.
//!
//! The format (from Microsoft's docs and `Distribution.h`):
//!
//! ```json
//! {
//!   "ModernDistributions": {
//!     "<flavor>": [
//!       { "Name": "…", "FriendlyName": "…", "Default": true,
//!         "Amd64Url": { "Url": "…", "Sha256": "…" },
//!         "Arm64Url": { … } }
//!     ]
//!   },
//!   "Distributions": [
//!     { "Name": "…", "FriendlyName": "…", "Amd64": true, "Arm64": false }
//!   ]
//! }
//! ```
//!
//! Only the fields needed for the online list are kept. Entries whose
//! architecture-specific archive / flag is missing are filtered out, exactly
//! like `ReadFromManifest` in WSL's `Distribution.cpp`.

use std::fmt;

/// One installable distribution shown by `--list --online`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OnlineDistribution {
    pub name: String,
    pub friendly_name: String,
}

/// A parsed distribution manifest.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Manifest {
    /// `ModernDistributions`: flavor → versions, in manifest order.
    pub modern: Vec<(String, Vec<OnlineDistribution>)>,
    /// Legacy `Distributions` entries, in manifest order.
    pub legacy: Vec<OnlineDistribution>,
}

impl Manifest {
    /// Entries to show for `--list --online`: the first 4 versions of every
    /// modern flavor unless `all`, followed by the legacy entries. This
    /// mirrors `ListDistributionsHelper` in `WslClient.cpp`.
    pub fn online_entries(&self, all: bool) -> Vec<OnlineDistribution> {
        let mut out = Vec::new();
        for (_, versions) in &self.modern {
            let take = if all { versions.len() } else { versions.len().min(4) };
            out.extend(versions[..take].iter().cloned());
        }
        out.extend(self.legacy.iter().cloned());
        out
    }
}

/// Merges the optional append/override manifest (shown first) with the main
/// manifest, skipping any later entry whose name was already listed.
pub fn merge_online_lists(override_manifest: Option<&Manifest>, main: &Manifest, all: bool) -> Vec<OnlineDistribution> {
    let mut out: Vec<OnlineDistribution> = Vec::new();
    if let Some(extra) = override_manifest {
        for entry in extra.online_entries(all) {
            if !out.iter().any(|e| e.name == entry.name) {
                out.push(entry);
            }
        }
    }
    for entry in main.online_entries(all) {
        if !out.iter().any(|e| e.name == entry.name) {
            out.push(entry);
        }
    }
    out
}

/// Error returned when a manifest is not valid JSON or has the wrong shape.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ManifestError(pub String);

impl fmt::Display for ManifestError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for ManifestError {}

#[cfg(target_arch = "aarch64")]
const ARCHIVE_FIELD: &str = "Arm64Url";
#[cfg(not(target_arch = "aarch64"))]
const ARCHIVE_FIELD: &str = "Amd64Url";
#[cfg(target_arch = "aarch64")]
const LEGACY_FLAG: &str = "Arm64";
#[cfg(not(target_arch = "aarch64"))]
const LEGACY_FLAG: &str = "Amd64";

/// Parses a WSL distribution manifest, keeping only entries for this
/// process's architecture (x64 on `Amd64Url` / `Amd64`, arm64 on
/// `Arm64Url` / `Arm64`).
pub fn parse_manifest(json: &str) -> Result<Manifest, ManifestError> {
    let json = json.strip_prefix('\u{feff}').unwrap_or(json);
    let root = Parser::new(json).parse_document().map_err(ManifestError)?;
    let Json::Object(fields) = root else {
        return Err(ManifestError("manifest root is not a JSON object".into()));
    };

    let mut manifest = Manifest::default();

    if let Some(modern) = field(&fields, "ModernDistributions") {
        let Json::Object(flavors) = modern else {
            return Err(ManifestError("\"ModernDistributions\" is not a JSON object".into()));
        };
        for (flavor, versions) in flavors {
            let Json::Array(versions) = versions else {
                return Err(ManifestError(format!("\"ModernDistributions.{flavor}\" is not a JSON array")));
            };
            let mut parsed = Vec::new();
            for version in versions {
                let Json::Object(obj) = version else {
                    return Err(ManifestError(format!("\"ModernDistributions.{flavor}\" contains a non-object entry")));
                };
                // `std::erase_if` in ReadFromManifest: an entry without the
                // architecture's archive object is not installable here.
                let has_archive = match field(obj, ARCHIVE_FIELD) {
                    Some(Json::Object(_)) => true,
                    Some(Json::Null) | None => false,
                    Some(_) => {
                        return Err(ManifestError(format!("\"{flavor}\": \"{ARCHIVE_FIELD}\" is not an object")));
                    }
                };
                if !has_archive {
                    continue;
                }
                parsed.push(read_entry(obj, flavor)?);
            }
            manifest.modern.push((flavor.clone(), parsed));
        }
    }

    if let Some(legacy) = field(&fields, "Distributions") {
        let Json::Array(entries) = legacy else {
            return Err(ManifestError("\"Distributions\" is not a JSON array".into()));
        };
        for entry in entries {
            let Json::Object(obj) = entry else {
                return Err(ManifestError("\"Distributions\" contains a non-object entry".into()));
            };
            let supported = matches!(field(obj, LEGACY_FLAG), Some(Json::Bool(true)));
            if !supported {
                continue;
            }
            manifest.legacy.push(read_entry(obj, "Distributions")?);
        }
    }

    Ok(manifest)
}

fn read_entry(obj: &[(String, Json)], context: &str) -> Result<OnlineDistribution, ManifestError> {
    let name = match field(obj, "Name") {
        Some(Json::String(s)) => s.clone(),
        Some(_) => return Err(ManifestError(format!("\"{context}\": \"Name\" is not a string"))),
        None => return Err(ManifestError(format!("\"{context}\": entry has no \"Name\""))),
    };
    let friendly_name = match field(obj, "FriendlyName") {
        Some(Json::String(s)) => s.clone(),
        Some(Json::Null) | None => String::new(),
        Some(_) => return Err(ManifestError(format!("\"{context}\": \"FriendlyName\" is not a string"))),
    };
    Ok(OnlineDistribution { name, friendly_name })
}

fn field<'a>(obj: &'a [(String, Json)], key: &str) -> Option<&'a Json> {
    obj.iter().find(|(k, _)| k == key).map(|(_, v)| v)
}

/// Converts a `file://` URL to a local Windows path, like WSL's
/// `TryGetPathFromFileUrl` (used for the `DistributionListUrl` registry
/// override). Returns `None` for other schemes.
pub fn file_url_to_path(url: &str) -> Option<String> {
    if url.len() < 7 || !url[..7].eq_ignore_ascii_case("file://") {
        return None;
    }
    let rest = &url[7..];
    let decoded = percent_decode(rest)?;
    let trimmed = decoded.trim_end_matches('/');
    let after_slash = decoded.starts_with('/');
    let body = if after_slash { trimmed.trim_start_matches('/') } else { trimmed };
    if body.is_empty() {
        return None;
    }
    let bytes = body.as_bytes();
    let is_drive_path = bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':';
    let path = if is_drive_path {
        body.replace('/', "\\")
    } else {
        format!("\\\\{}", body.replace('/', "\\"))
    };
    Some(path)
}

fn percent_decode(input: &str) -> Option<String> {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' {
            if i + 2 >= bytes.len() {
                return None;
            }
            let hi = (bytes[i + 1] as char).to_digit(16)?;
            let lo = (bytes[i + 2] as char).to_digit(16)?;
            out.push(((hi << 4) | lo) as u8);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8(out).ok()
}

// ---------------------------------------------------------------------------
// Minimal JSON parser (objects keep their key order)
// ---------------------------------------------------------------------------

#[derive(Debug)]
enum Json {
    Null,
    Bool(bool),
    Number,
    String(String),
    Array(Vec<Json>),
    Object(Vec<(String, Json)>),
}

const MAX_DEPTH: usize = 64;

struct Parser<'a> {
    src: &'a str,
    pos: usize,
}

impl<'a> Parser<'a> {
    fn new(src: &'a str) -> Self {
        Parser { src, pos: 0 }
    }

    fn parse_document(&mut self) -> Result<Json, String> {
        self.skip_ws();
        let value = self.parse_value(0)?;
        self.skip_ws();
        if self.pos != self.src.len() {
            return Err(format!("at byte {}: unexpected trailing characters", self.pos));
        }
        Ok(value)
    }

    fn peek(&self) -> Option<u8> {
        self.src.as_bytes().get(self.pos).copied()
    }

    fn skip_ws(&mut self) {
        while matches!(self.peek(), Some(b' ' | b'\t' | b'\n' | b'\r')) {
            self.pos += 1;
        }
    }

    fn expect(&mut self, ch: u8) -> Result<(), String> {
        if self.peek() == Some(ch) {
            self.pos += 1;
            Ok(())
        } else {
            Err(format!("at byte {}: expected '{}'", self.pos, ch as char))
        }
    }

    fn parse_value(&mut self, depth: usize) -> Result<Json, String> {
        if depth > MAX_DEPTH {
            return Err(format!("at byte {}: nesting too deep", self.pos));
        }
        match self.peek() {
            None => Err(format!("at byte {}: unexpected end of input", self.pos)),
            Some(b'{') => self.parse_object(depth),
            Some(b'[') => self.parse_array(depth),
            Some(b'"') => Ok(Json::String(self.parse_string()?)),
            Some(b't') => {
                self.expect_literal("true")?;
                Ok(Json::Bool(true))
            }
            Some(b'f') => {
                self.expect_literal("false")?;
                Ok(Json::Bool(false))
            }
            Some(b'n') => {
                self.expect_literal("null")?;
                Ok(Json::Null)
            }
            Some(b'-' | b'0'..=b'9') => {
                self.parse_number()?;
                Ok(Json::Number)
            }
            Some(c) => Err(format!("at byte {}: unexpected character '{}'", self.pos, c as char)),
        }
    }

    fn expect_literal(&mut self, lit: &str) -> Result<(), String> {
        if self.src[self.pos..].starts_with(lit) {
            self.pos += lit.len();
            Ok(())
        } else {
            Err(format!("at byte {}: expected '{lit}'", self.pos))
        }
    }

    fn parse_number(&mut self) -> Result<(), String> {
        let start = self.pos;
        if self.peek() == Some(b'-') {
            self.pos += 1;
        }
        let digits_start = self.pos;
        while matches!(self.peek(), Some(b'0'..=b'9')) {
            self.pos += 1;
        }
        if self.pos == digits_start {
            return Err(format!("at byte {start}: invalid number"));
        }
        if self.peek() == Some(b'.') {
            self.pos += 1;
            let frac_start = self.pos;
            while matches!(self.peek(), Some(b'0'..=b'9')) {
                self.pos += 1;
            }
            if self.pos == frac_start {
                return Err(format!("at byte {start}: invalid number"));
            }
        }
        if matches!(self.peek(), Some(b'e' | b'E')) {
            self.pos += 1;
            if matches!(self.peek(), Some(b'+' | b'-')) {
                self.pos += 1;
            }
            let exp_start = self.pos;
            while matches!(self.peek(), Some(b'0'..=b'9')) {
                self.pos += 1;
            }
            if self.pos == exp_start {
                return Err(format!("at byte {start}: invalid number"));
            }
        }
        Ok(())
    }

    fn parse_object(&mut self, depth: usize) -> Result<Json, String> {
        self.expect(b'{')?;
        let mut fields = Vec::new();
        self.skip_ws();
        if self.peek() == Some(b'}') {
            self.pos += 1;
            return Ok(Json::Object(fields));
        }
        loop {
            self.skip_ws();
            let key = self.parse_string()?;
            self.skip_ws();
            self.expect(b':')?;
            self.skip_ws();
            let value = self.parse_value(depth + 1)?;
            fields.push((key, value));
            self.skip_ws();
            match self.peek() {
                Some(b',') => {
                    self.pos += 1;
                }
                Some(b'}') => {
                    self.pos += 1;
                    return Ok(Json::Object(fields));
                }
                _ => return Err(format!("at byte {}: expected ',' or '}}'", self.pos)),
            }
        }
    }

    fn parse_array(&mut self, depth: usize) -> Result<Json, String> {
        self.expect(b'[')?;
        let mut items = Vec::new();
        self.skip_ws();
        if self.peek() == Some(b']') {
            self.pos += 1;
            return Ok(Json::Array(items));
        }
        loop {
            self.skip_ws();
            let value = self.parse_value(depth + 1)?;
            items.push(value);
            self.skip_ws();
            match self.peek() {
                Some(b',') => {
                    self.pos += 1;
                }
                Some(b']') => {
                    self.pos += 1;
                    return Ok(Json::Array(items));
                }
                _ => return Err(format!("at byte {}: expected ',' or ']'", self.pos)),
            }
        }
    }

    fn parse_string(&mut self) -> Result<String, String> {
        let start = self.pos;
        self.expect(b'"')?;
        let mut out = String::new();
        loop {
            let Some(ch) = self.src[self.pos..].chars().next() else {
                return Err(format!("at byte {start}: unterminated string"));
            };
            match ch {
                '"' => {
                    self.pos += 1;
                    return Ok(out);
                }
                '\\' => {
                    self.pos += 1;
                    let Some(esc) = self.src[self.pos..].chars().next() else {
                        return Err(format!("at byte {start}: unterminated escape"));
                    };
                    self.pos += esc.len_utf8();
                    match esc {
                        '"' => out.push('"'),
                        '\\' => out.push('\\'),
                        '/' => out.push('/'),
                        'b' => out.push('\u{0008}'),
                        'f' => out.push('\u{000c}'),
                        'n' => out.push('\n'),
                        'r' => out.push('\r'),
                        't' => out.push('\t'),
                        'u' => {
                            let cp = self.parse_hex4()?;
                            if (0xD800..=0xDBFF).contains(&cp) {
                                // High surrogate: must be followed by \uXXXX low surrogate.
                                if !self.src[self.pos..].starts_with("\\u") {
                                    return Err(format!("at byte {}: unpaired surrogate", self.pos));
                                }
                                self.pos += 2;
                                let low = self.parse_hex4()?;
                                if !(0xDC00..=0xDFFF).contains(&low) {
                                    return Err(format!("at byte {}: invalid low surrogate", self.pos));
                                }
                                let scalar = 0x10000 + (((cp as u32 - 0xD800) << 10) | (low as u32 - 0xDC00));
                                let c = char::from_u32(scalar).ok_or_else(|| format!("at byte {}: invalid Unicode escape", self.pos))?;
                                out.push(c);
                            } else {
                                let c = char::from_u32(cp as u32).ok_or_else(|| format!("at byte {}: invalid Unicode escape", self.pos))?;
                                out.push(c);
                            }
                        }
                        other => return Err(format!("at byte {}: invalid escape '\\{other}'", self.pos)),
                    }
                }
                c if (c as u32) < 0x20 => {
                    return Err(format!("at byte {}: control character in string", self.pos));
                }
                c => {
                    out.push(c);
                    self.pos += c.len_utf8();
                }
            }
        }
    }

    fn parse_hex4(&mut self) -> Result<u16, String> {
        let rest = &self.src[self.pos..];
        if rest.len() < 4 {
            return Err(format!("at byte {}: truncated \\u escape", self.pos));
        }
        let hex = &rest[..4];
        if !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err(format!("at byte {}: invalid \\u escape", self.pos));
        }
        self.pos += 4;
        u16::from_str_radix(hex, 16).map_err(|_| format!("at byte {}: invalid \\u escape", self.pos))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = r#"{
        "ModernDistributions": {
            "Ubuntu": [
                {"Name": "Ubuntu", "FriendlyName": "Ubuntu", "Default": true, "Amd64Url": {"Url": "u0"}},
                {"Name": "Ubuntu-26.04", "FriendlyName": "Ubuntu 26.04 LTS", "Amd64Url": {"Url": "u1"}},
                {"Name": "Ubuntu-24.04", "FriendlyName": "Ubuntu 24.04 LTS", "Amd64Url": {"Url": "u2"}},
                {"Name": "Ubuntu-22.04", "FriendlyName": "Ubuntu 22.04 LTS", "Amd64Url": {"Url": "u3"}},
                {"Name": "Ubuntu-20.04", "FriendlyName": "Ubuntu 20.04 LTS", "Amd64Url": {"Url": "u4"}},
                {"Name": "Ubuntu-ArmOnly", "FriendlyName": "ARM only", "Arm64Url": {"Url": "a0"}}
            ],
            "openSUSE": [
                {"Name": "openSUSE-Tumbleweed", "FriendlyName": "openSUSE Tumbleweed", "Amd64Url": {"Url": "o0"}},
                {"Name": "openSUSE-Leap", "FriendlyName": "openSUSE Leap", "Amd64Url": null, "Arm64Url": {"Url": "o1"}}
            ]
        },
        "Distributions": [
            {"Name": "Ubuntu", "FriendlyName": "Ubuntu (legacy)", "Amd64": true},
            {"Name": "OracleLinux_7_9", "FriendlyName": "Oracle Linux 7.9", "Amd64": true},
            {"Name": "OracleLinux_8_10", "FriendlyName": "Oracle Linux 8.10", "Amd64": false, "Arm64": true},
            {"Name": "SUSE-Linux-Enterprise-15-SP6", "FriendlyName": "SUSE Linux Enterprise 15 SP6", "Amd64": true}
        ]
    }"#;

    #[test]
    fn parses_modern_and_legacy_in_order_with_arch_filter() {
        let m = parse_manifest(SAMPLE).unwrap();
        assert_eq!(m.modern.len(), 2);
        assert_eq!(m.modern[0].0, "Ubuntu");
        // Ubuntu-ArmOnly has no Amd64Url; openSUSE-Leap has Amd64Url: null.
        assert_eq!(m.modern[0].1.len(), 5);
        assert_eq!(m.modern[1].1.len(), 1);
        // OracleLinux_8_10 is Amd64: false.
        assert_eq!(m.legacy.len(), 3);

        let limited = m.online_entries(false);
        let names: Vec<&str> = limited.iter().map(|e| e.name.as_str()).collect();
        assert_eq!(
            names,
            vec![
                "Ubuntu", "Ubuntu-26.04", "Ubuntu-24.04", "Ubuntu-22.04",
                "openSUSE-Tumbleweed",
                "Ubuntu", "OracleLinux_7_9", "SUSE-Linux-Enterprise-15-SP6",
            ]
        );

        let all = m.online_entries(true);
        assert!(all.iter().any(|e| e.name == "Ubuntu-20.04"));
    }

    #[test]
    fn merge_keeps_first_occurrence() {
        let main = parse_manifest(SAMPLE).unwrap();
        let extra = parse_manifest(
            r#"{"ModernDistributions": {"Test": [
                {"Name": "MyDistro", "FriendlyName": "My Distro", "Amd64Url": {"Url": "x"}},
                {"Name": "Ubuntu", "FriendlyName": "Override Ubuntu", "Amd64Url": {"Url": "y"}}
            ]}}"#,
        )
        .unwrap();
        let merged = merge_online_lists(Some(&extra), &main, false);
        assert_eq!(merged[0].name, "MyDistro");
        assert_eq!(merged[1].friendly_name, "Override Ubuntu");
        let ubuntu_count = merged.iter().filter(|e| e.name == "Ubuntu").count();
        assert_eq!(ubuntu_count, 1);
    }

    #[test]
    fn handles_unicode_escapes_and_bom() {
        let json = "\u{feff}{\"ModernDistributions\": {\"x\": [{\"Name\": \"Caf\\u00e9\", \"FriendlyName\": \"\\u4e2d\\u6587 \\\"q\\\"\", \"Amd64Url\": {}}]}}";
        let m = parse_manifest(json).unwrap();
        assert_eq!(m.modern[0].1[0].name, "Café");
        assert_eq!(m.modern[0].1[0].friendly_name, "中文 \"q\"");
        let emoji = parse_manifest(
            r#"{"ModernDistributions": {"x": [{"Name": "e", "FriendlyName": "\ud83d\ude00", "Amd64Url": {}}]}}"#,
        )
        .unwrap();
        assert_eq!(emoji.modern[0].1[0].friendly_name, "😀");
    }

    #[test]
    fn rejects_malformed_json_and_wrong_shape() {
        assert!(parse_manifest("").is_err());
        assert!(parse_manifest("[]").is_err());
        assert!(parse_manifest("{\"ModernDistributions\": []}").is_err());
        assert!(parse_manifest("{\"Distributions\": [{\"Name\": \"x\"}]").is_err());
        assert!(parse_manifest("{\"ModernDistributions\": {\"f\": [{\"FriendlyName\": \"x\", \"Amd64Url\": {}}]}}").is_err());
        assert!(parse_manifest("{\"Distributions\": [{\"Name\": \"x\", \"Amd64\": true}]} trailing").is_err());
        // Empty manifest is valid (both sections are optional).
        assert_eq!(parse_manifest("{}").unwrap(), Manifest::default());
    }

    #[test]
    fn file_urls_convert_to_windows_paths() {
        assert_eq!(file_url_to_path("file:///C:/path/to/file.json").as_deref(), Some("C:\\path\\to\\file.json"));
        assert_eq!(file_url_to_path("FILE:///c:/a%20b/manifest.json").as_deref(), Some("c:\\a b\\manifest.json"));
        assert_eq!(file_url_to_path("file://server/share/m.json").as_deref(), Some("\\\\server\\share\\m.json"));
        assert_eq!(file_url_to_path("https://example.com/m.json"), None);
        assert_eq!(file_url_to_path("file:///C:/bad%zz"), None);
        assert_eq!(file_url_to_path("file:///"), None);
    }
}