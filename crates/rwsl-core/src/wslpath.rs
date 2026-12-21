//! Native reimplementation of `wslpath` — translation between Windows and
//! WSL paths.
//!
//! The behaviour mirrors the real `wslpath` tool (tested against the WSL 3.x
//! unit-test corpus in `microsoft/WSL/test/linux/unit_tests/wslpath.c`):
//!
//! | input                              | `-u` (→ WSL)                   | `-w` (→ Windows)                           |
//! |------------------------------------|--------------------------------|--------------------------------------------|
//! | `C:\Users\me`                      | `/mnt/c/Users/me`              | (relative path rules)                      |
//! | `C:\`                              | `/mnt/c/`                      | –                                          |
//! | `C:\Foo\`                          | `/mnt/c/Foo/`                  | –                                          |
//! | `D:/a/b`                           | `/mnt/d/a/b`                   | –                                          |
//! | `C:\Windows\..\Users`              | `/mnt/c/Users`                 | –                                          |
//! | `\\?\C:\Users`                     | `/mnt/c/Users`                 | –                                          |
//! | `\\wsl.localhost\D\home`           | `/home` (needs `D` = distro)   | –                                          |
//! | `\\wsl$\D\etc`                     | `/etc`                         | –                                          |
//! | `\\?\UNC\wsl.localhost\D\proc`     | error                          | –                                          |
//! | `\\server\share\dir`               | error                          | –                                          |
//! | `\relative`                        | error                          | –                                          |
//! | `/mnt/c/Users/me`                  | error (ToUnix input)           | `C:\Users\me`                              |
//! | `/mnt/c`                           | –                              | `C:\`                                      |
//! | `/mnt/c/Users/`                    | –                              | `C:\Users\` (trailing slash preserved)     |
//! | `/home`                            | –                              | `\\wsl.localhost\<distro>\home`            |
//! | `/mnt/c/../d/x`                    | –                              | `D:\x` (normalised)                        |
//! | `relative/path`                    | `relative/path`                | `relative\path`                            |
//! | `` (empty)                         | `.`                            | `.`                                        |
//!
//! With `-a` a relative input is first resolved against the current working
//! directory. With `-m` the Windows result uses `/` instead of `\`.
//!
//! Windows→WSL translation canonicalises `.` / `..` components for absolute
//! Windows paths, accepts extended `\\?\C:\…` drive prefixes, and validates
//! that `\\wsl.localhost\<distro>` / `\\wsl$\<distro>` refer to
//! [`PathContext::distro_name`] (the same prefix-boundary check as `wslpath`);
//! `\\?\UNC\…` and root-relative `\foo` / `/foo` inputs are rejected by the
//! installed `wslpath` 3.0.1.0. WSL→Windows translation escapes characters that
//! are legal in Linux names but illegal in NTFS (`\`, `:`, `*`, …) to the
//! `U+F000..U+F07F` private-use range (including literal backslashes in
//! relative paths), and the inverse unescape is applied only for
//! `\\wsl.localhost` paths (DrvFs paths keep the escaped spelling, exactly as
//! `wslpath` does).
//!
//! Note: resolving Linux symlinks (the real `wslpath` calls `realpath(3)` for
//! `-w` / `-m`) cannot be reproduced by a standalone Windows executable that
//! never inspects the guest filesystem; text-based translation is performed.

use std::fmt;

/// Direction / formatting requested by the user (mirrors `wslpath` flags).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PathMode {
    /// `-u`: Windows path → WSL path (default).
    ToUnix,
    /// `-w`: WSL path → Windows path.
    ToWindows,
    /// `-m`: WSL path → Windows path with `/` instead of `\`.
    ToWindowsSlash,
}

/// Environment facts the conversion depends on.
#[derive(Debug, Clone)]
pub struct PathContext {
    /// The host's current directory as a Windows path (`C:\Users\me\work`).
    pub cwd_windows: Option<String>,
    /// Name of the distribution used for `\\wsl.localhost\<distro>\…` results.
    pub distro_name: String,
    /// Mount root for drive letters. `/mnt/` unless overridden by
    /// `[automount] root=` in `wsl.conf`.
    pub mount_root: String,
}

impl PathContext {
    pub fn new(distro_name: impl Into<String>, cwd_windows: Option<String>) -> Self {
        PathContext {
            cwd_windows,
            distro_name: distro_name.into(),
            mount_root: "/mnt/".to_string(),
        }
    }

    pub fn with_mount_root(mut self, root: impl Into<String>) -> Self {
        let mut root = root.into();
        if !root.starts_with('/') {
            root.insert(0, '/');
        }
        if !root.ends_with('/') {
            root.push('/');
        }
        self.mount_root = root;
        self
    }

    /// Mount root without the trailing slash, as path components: `["mnt"]`.
    fn mount_components(&self) -> Vec<&str> {
        self.mount_root
            .split('/')
            .filter(|s| !s.is_empty())
            .collect()
    }
}

/// Conversion failure. `Display` matches what the real `wslpath` prints
/// (`wslpath: <input>`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PathError {
    pub input: String,
}

impl fmt::Display for PathError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "wslpath: {}", self.input)
    }
}

impl std::error::Error for PathError {}

/// Translates `input` according to `mode` and `absolute` (`-a`).
pub fn translate(
    input: &str,
    mode: PathMode,
    absolute: bool,
    ctx: &PathContext,
) -> Result<String, PathError> {
    if input.is_empty() && !absolute {
        return Ok(".".to_string());
    }
    match mode {
        PathMode::ToUnix => to_unix(input, absolute, ctx),
        PathMode::ToWindows | PathMode::ToWindowsSlash => to_windows(input, mode, absolute, ctx),
    }
}

// ---------------------------------------------------------------------------
// Windows → WSL
// ---------------------------------------------------------------------------

fn to_unix(input: &str, absolute: bool, ctx: &PathContext) -> Result<String, PathError> {
    let err = || PathError {
        input: input.to_string(),
    };

    // \\wsl$\<distro>\<path>, \\wsl.localhost\<distro>\<path>,
    // \\?\UNC\wsl.localhost\<distro>\<path> and forward-slash variants.
    if let Some(rest) = strip_wsl_unc(input) {
        return wsl_unc_to_unix(rest, ctx).ok_or_else(err);
    }

    // Extended-length drive path: \\?\C:\Users\… → C:\Users\….
    let mut path = input;
    if let Some(rest) = strip_prefix_ignore_ascii_case(input, "\\\\?\\") {
        if is_drive_absolute(rest) {
            path = rest;
        } else {
            // \\?\UNC\server\share and other extended names are not translatable.
            return Err(err());
        }
    }

    let bytes = path.as_bytes();

    // Drive-qualified absolute path: X:\... or X:/...
    if is_drive_absolute(path) {
        let drive = (bytes[0] as char).to_ascii_lowercase();
        let rest = &path[3..];
        let (comps, trailing) = normalize_windows_rest(rest);
        let mut out = format!("{}{}/", ctx.mount_root, drive);
        if !comps.is_empty() {
            out.push_str(&comps.join("/"));
            if trailing {
                out.push('/');
            }
        }
        return Ok(out);
    }

    // Drive-relative path "C:foo" is rejected by wslpath; a bare "C:" is
    // treated like an ordinary relative name.
    if bytes.len() > 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' {
        return Err(err());
    }

    // Root-relative paths (single leading `\` or `/`) and other UNC paths
    // are rejected by the real wslpath in 3.0.1.0.
    if path.starts_with('\\') || path.starts_with('/') {
        return Err(err());
    }

    // Relative path.
    if absolute {
        let cwd = ctx.cwd_windows.as_deref().ok_or_else(err)?;
        let joined = join_windows(cwd, path);
        return to_unix(&joined, false, ctx);
    }

    // Relative Windows path: only the separators change (and duplicate
    // separators are collapsed), exactly like `wslpath foo\` → `foo/`.
    Ok(collapse_slashes(&path.replace('\\', "/")))
}

/// Converts the part after `\\wsl.localhost\` (which starts with the distro
/// name) into the guest path. Returns `None` when the distro is not the
/// current distribution or the input is malformed.
fn wsl_unc_to_unix(rest: &str, ctx: &PathContext) -> Option<String> {
    let rest = rest.trim_start_matches(['\\', '/']);
    let (distro, path_part) = match rest.find(['\\', '/']) {
        Some(idx) => (&rest[..idx], &rest[idx + 1..]),
        None => (rest, ""),
    };
    if distro.is_empty() || !distro.eq_ignore_ascii_case(&ctx.distro_name) {
        return None;
    }
    let (comps, trailing) = normalize_windows_rest(path_part);
    if comps.is_empty() {
        return Some("/".to_string());
    }
    let mut out = String::from("/");
    let unescaped: Vec<String> = comps.iter().map(|c| unescape_component(c)).collect();
    out.push_str(&unescaped.join("/"));
    if trailing {
        out.push('/');
    }
    Some(out)
}

fn is_drive_absolute(path: &str) -> bool {
    let bytes = path.as_bytes();
    bytes.len() >= 3
        && bytes[0].is_ascii_alphabetic()
        && bytes[1] == b':'
        && matches!(bytes[2], b'\\' | b'/')
}

fn strip_wsl_unc(input: &str) -> Option<&str> {
    for prefix in [
        "\\\\wsl$\\",
        "\\\\wsl.localhost\\",
        "//wsl$/",
        "//wsl.localhost/",
    ] {
        if let Some(rest) = strip_prefix_ignore_ascii_case(input, prefix) {
            return Some(rest);
        }
    }
    None
}

fn strip_prefix_ignore_ascii_case<'a>(s: &'a str, prefix: &str) -> Option<&'a str> {
    let sb = s.as_bytes();
    let pb = prefix.as_bytes();
    if sb.len() >= pb.len() && sb[..pb.len()].eq_ignore_ascii_case(pb) {
        Some(&s[pb.len()..])
    } else {
        None
    }
}

fn collapse_slashes(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut prev_slash = false;
    for ch in s.chars() {
        if ch == '/' {
            if !prev_slash {
                out.push('/');
            }
            prev_slash = true;
        } else {
            out.push(ch);
            prev_slash = false;
        }
    }
    out
}

/// Splits a Windows path fragment into canonical components, resolving `.`
/// and `..` and collapsing duplicate separators. The boolean is true when the
/// fragment ended with a separator (a trailing slash is preserved by the
/// callers for non-root paths).
fn normalize_windows_rest(rest: &str) -> (Vec<String>, bool) {
    let trailing = rest.ends_with(['\\', '/']);
    let mut comps: Vec<String> = Vec::new();
    for part in rest.split(['\\', '/']) {
        match part {
            "" | "." => {}
            ".." => {
                comps.pop();
            }
            other => comps.push(other.to_string()),
        }
    }
    (comps, trailing)
}

fn join_windows(base: &str, relative: &str) -> String {
    let rel = relative.trim_start_matches(['\\', '/']).replace('/', "\\");
    let base = base.trim_end_matches(['\\', '/']);
    format!("{base}\\{rel}")
}

// ---------------------------------------------------------------------------
// NTFS escaping (same mapping as WSL's escape.cpp)
// ---------------------------------------------------------------------------

/// ASCII characters that are legal in NTFS names. Slashes are handled as path
/// separators separately; 0x7F is legal in WSL's table.
fn is_ntfs_legal_ascii(b: u8) -> bool {
    matches!(b, 0x20..=0x7F) && !matches!(b, b'"' | b'*' | b'<' | b'>' | b'?' | b'|' | b':' | b'\\')
}

/// Escapes one path component for the NT namespace: illegal ASCII characters
/// are mapped into the private-use range `U+F000 + byte` (so `\` → `U+F05C`,
/// `:` → `U+F03A`), matching WSL's `EscapePathForNt`.
fn escape_component(component: &str) -> String {
    let mut out = String::with_capacity(component.len());
    for ch in component.chars() {
        if ch.is_ascii() {
            let b = ch as u8;
            if !is_ntfs_legal_ascii(b) {
                out.push(
                    char::from_u32(0xF000 + u32::from(b))
                        .expect("private-use escape is a valid scalar"),
                );
                continue;
            }
        }
        out.push(ch);
    }
    out
}

/// Inverse of [`escape_component`] for `\\wsl.localhost` paths (`wslpath` only
/// unescapes Plan 9 redirector paths, not DrvFs paths).
fn unescape_component(component: &str) -> String {
    let mut out = String::with_capacity(component.len());
    for ch in component.chars() {
        let code = ch as u32;
        if (0xF000..=0xF07F).contains(&code) {
            let b = (code - 0xF000) as u8;
            if !is_ntfs_legal_ascii(b) {
                out.push(b as char);
                continue;
            }
        }
        out.push(ch);
    }
    out
}

// ---------------------------------------------------------------------------
// WSL → Windows
// ---------------------------------------------------------------------------

fn to_windows(
    input: &str,
    mode: PathMode,
    absolute: bool,
    ctx: &PathContext,
) -> Result<String, PathError> {
    let err = || PathError {
        input: input.to_string(),
    };
    let sep = if mode == PathMode::ToWindowsSlash {
        "/"
    } else {
        "\\"
    };

    let mut path = input.to_string();
    if absolute && !path.starts_with('/') {
        // Resolve a relative WSL path against the current directory. On the
        // Windows host the cwd is a Windows path, so translate it to WSL form.
        let cwd = match &ctx.cwd_windows {
            Some(cwd) => to_unix(cwd, false, ctx)?,
            None => return Err(err()),
        };
        path = format!(
            "{}/{}",
            cwd.trim_end_matches('/'),
            path.trim_start_matches("./")
        );
    }

    if !path.starts_with('/') {
        // Relative WSL path: normalise `.` / `..` and duplicate separators,
        // escape NTFS-illegal characters (including literal backslashes), and
        // resolve paths that point at the cwd or escape above it against the
        // Windows cwd translated to its WSL path.
        let mut trailing = path.ends_with('/');
        let mut comps: Vec<&str> = Vec::new();
        let mut only_dots = true;
        for part in path.split('/') {
            match part {
                "" | "." => {}
                ".." => {
                    only_dots = false;
                    if matches!(comps.last(), Some(last) if *last != "..") {
                        comps.pop();
                    } else {
                        comps.push("..");
                    }
                }
                other => {
                    only_dots = false;
                    comps.push(other);
                }
            }
        }
        if comps.first() == Some(&"..") || (comps.is_empty() && only_dots) {
            if let Some(cwd) = &ctx.cwd_windows {
                let cwd_unix = to_unix(cwd, false, ctx)?;
                let joined = if comps.is_empty() {
                    cwd_unix
                } else {
                    format!("{}/{}", cwd_unix.trim_end_matches('/'), comps.join("/"))
                };
                let mut out = to_windows(&joined, mode, false, ctx)?;
                if trailing && !out.ends_with(sep) {
                    out.push_str(sep);
                }
                return Ok(out);
            }
        }
        if comps.is_empty() {
            return Ok(".".to_string());
        }
        let suffix = comps
            .iter()
            .map(|c| escape_component(c))
            .collect::<Vec<_>>()
            .join(sep);
        if !only_dots && path.ends_with("/.") {
            trailing = true;
        }
        return Ok(format!("{suffix}{}", if trailing { sep } else { "" }));
    }

    let trailing = path.ends_with('/');
    // Normalise components (resolves "." and "..", collapses separators).
    let comps = normalize_unix(&path);

    // /mnt/<letter>[/…] → X:\… or X:/…
    let mount = ctx.mount_components();
    if comps.len() > mount.len()
        && comps[..mount.len()]
            .iter()
            .zip(mount.iter())
            .all(|(a, b)| a.eq_ignore_ascii_case(b))
        && comps[mount.len()].len() == 1
        && comps[mount.len()].as_bytes()[0].is_ascii_alphabetic()
    {
        let drive = comps[mount.len()].to_ascii_uppercase();
        let rest = &comps[mount.len() + 1..];
        if rest.is_empty() {
            return Ok(format!("{drive}:{sep}"));
        }
        let suffix = join_escaped(rest, sep);
        return Ok(format!(
            "{drive}:{sep}{suffix}{}",
            if trailing { sep } else { "" }
        ));
    }

    // Everything else lives under \\wsl.localhost\<distro>\…
    let host_prefix = if mode == PathMode::ToWindowsSlash {
        "//wsl.localhost/"
    } else {
        "\\\\wsl.localhost\\"
    };
    let distro = &ctx.distro_name;
    if comps.is_empty() {
        return Ok(format!("{host_prefix}{distro}{sep}"));
    }
    let suffix = join_escaped(&comps, sep);
    Ok(format!(
        "{host_prefix}{distro}{sep}{suffix}{}",
        if trailing { sep } else { "" }
    ))
}

fn join_escaped(components: &[String], sep: &str) -> String {
    components
        .iter()
        .map(|c| escape_component(c))
        .collect::<Vec<_>>()
        .join(sep)
}

/// Splits an absolute POSIX path into normalised components.
/// `..` at the root is ignored, matching POSIX path resolution.
fn normalize_unix(path: &str) -> Vec<String> {
    let mut comps: Vec<String> = Vec::new();
    for part in path.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                comps.pop();
            }
            other => comps.push(other.to_string()),
        }
    }
    comps
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ctx() -> PathContext {
        // The test machine's cwd lives on D:, default distro Ubuntu-24.04.
        PathContext::new("Ubuntu-24.04", Some("D:\\DoubaoData\\work".to_string()))
    }

    fn u(input: &str) -> String {
        translate(input, PathMode::ToUnix, false, &ctx()).unwrap()
    }
    fn u_abs(input: &str) -> String {
        translate(input, PathMode::ToUnix, true, &ctx()).unwrap()
    }
    fn w(input: &str) -> String {
        translate(input, PathMode::ToWindows, false, &ctx()).unwrap()
    }
    fn w_abs(input: &str) -> String {
        translate(input, PathMode::ToWindows, true, &ctx()).unwrap()
    }
    fn m(input: &str) -> String {
        translate(input, PathMode::ToWindowsSlash, false, &ctx()).unwrap()
    }

    // --- expectations captured from the real wslpath on Ubuntu-24.04 and the
    // --- Microsoft WSL wslpath unit-test corpus ---

    #[test]
    fn windows_drive_paths_to_unix() {
        assert_eq!(u("C:\\Users\\Administrator"), "/mnt/c/Users/Administrator");
        assert_eq!(u("C:\\"), "/mnt/c/");
        assert_eq!(u("D:/a/b"), "/mnt/d/a/b");
        assert_eq!(u("C:\\Program Files\\x y"), "/mnt/c/Program Files/x y");
        assert_eq!(u("c:\\Windows"), "/mnt/c/Windows");
        // Trailing separators are preserved below the drive root.
        assert_eq!(u("C:\\Foo\\"), "/mnt/c/Foo/");
        assert_eq!(u("C:\\Foo\\\\"), "/mnt/c/Foo/");
        assert_eq!(u("C:/Foo/bar/"), "/mnt/c/Foo/bar/");
    }

    #[test]
    fn windows_dot_segments_are_canonicalised() {
        assert_eq!(u("C:\\Windows\\..\\Users"), "/mnt/c/Users");
        assert_eq!(u("C:\\Windows\\.\\..\\Users"), "/mnt/c/Users");
        assert_eq!(u("C:\\Foo\\..\\..\\Bar\\"), "/mnt/c/Bar/");
        assert_eq!(u("C:\\Foo\\.\\Bar"), "/mnt/c/Foo/Bar");
        assert_eq!(u("D:\\..\\Users"), "/mnt/d/Users");
    }

    #[test]
    fn extended_length_paths_to_unix() {
        assert_eq!(u("\\\\?\\C:\\Users"), "/mnt/c/Users");
        assert_eq!(u("\\\\?\\C:\\Users\\"), "/mnt/c/Users/");
        assert_eq!(u("\\\\?\\D:\\a\\..\\b"), "/mnt/d/b");
        // The installed wslpath 3.0.1.0 rejects extended UNC paths.
        assert!(translate(
            "\\\\?\\UNC\\wsl.localhost\\Ubuntu-24.04\\proc\\stat",
            PathMode::ToUnix,
            false,
            &ctx()
        )
        .is_err());
        assert!(translate(
            "\\\\?\\UNC\\wsl$\\Ubuntu-24.04\\root",
            PathMode::ToUnix,
            false,
            &ctx()
        )
        .is_err());
        assert!(translate("\\\\?\\UNC\\server\\share", PathMode::ToUnix, false, &ctx()).is_err());
        assert!(translate("\\\\?\\Garbage", PathMode::ToUnix, false, &ctx()).is_err());
    }

    #[test]
    fn wsl_unc_paths_to_unix() {
        assert_eq!(u("\\\\wsl$\\Ubuntu-24.04\\home"), "/home");
        assert_eq!(u("\\\\wsl.localhost\\Ubuntu-24.04\\etc"), "/etc");
        assert_eq!(u("//wsl$/Ubuntu-24.04/var/log"), "/var/log");
        assert_eq!(u("\\\\wsl$\\Ubuntu-24.04"), "/");
        assert_eq!(u("\\\\wsl.localhost\\Ubuntu-24.04\\"), "/");
        assert_eq!(u("\\\\wsl.localhost\\ubuntu-24.04\\root"), "/root");
        assert_eq!(
            u("\\\\wsl.localhost\\Ubuntu-24.04\\proc\\..\\etc\\"),
            "/etc/"
        );
    }

    #[test]
    fn wsl_unc_paths_for_other_distros_are_rejected() {
        // Prefix-boundary check from WSL's wslpath tests: distro names that
        // merely start with the current name must not match.
        for bad in [
            "\\\\wsl.localhost\\Ubuntu-24.04-other\\foo",
            "\\\\wsl.localhost\\Ubuntu-24.04X\\foo",
            "\\\\wsl.localhost\\Other\\foo",
            "\\\\wsl$\\Ubuntu-24.04-other\\foo",
            "\\\\wsl$\\Other\\foo",
            "\\\\?\\UNC\\wsl.localhost\\Other\\foo",
            "\\\\wsl.localhost\\",
        ] {
            assert!(
                translate(bad, PathMode::ToUnix, false, &ctx()).is_err(),
                "expected error for {bad}"
            );
        }
    }

    #[test]
    fn other_unc_and_drive_relative_are_rejected() {
        assert_eq!(
            translate("\\\\server\\share\\dir", PathMode::ToUnix, false, &ctx()),
            Err(PathError {
                input: "\\\\server\\share\\dir".into()
            })
        );
        assert!(translate("C:relative", PathMode::ToUnix, false, &ctx()).is_err());
        // A bare "C:" is treated as a plain relative name by wslpath.
        assert_eq!(u("C:"), "C:");
    }

    #[test]
    fn root_relative_paths_are_rejected() {
        for bad in ["\\relative", "\\foo\\..\\bar\\", "/mnt/c/Users", "/Windows"] {
            assert!(
                translate(bad, PathMode::ToUnix, false, &ctx()).is_err(),
                "expected error for {bad}"
            );
        }
    }

    #[test]
    fn relative_paths() {
        assert_eq!(u("relative/path"), "relative/path");
        assert_eq!(u("relative\\path"), "relative/path");
        assert_eq!(u("foo\\"), "foo/");
        assert_eq!(u("a\\\\b"), "a/b");
        assert_eq!(u("."), ".");
        assert_eq!(u(""), ".");
        assert_eq!(u_abs("foo\\bar"), "/mnt/d/DoubaoData/work/foo/bar");
        assert_eq!(u_abs("..\\other"), "/mnt/d/DoubaoData/other");
        assert_eq!(u_abs(""), "/mnt/d/DoubaoData/work/");
        assert_eq!(w("relative/path"), "relative\\path");
        assert_eq!(m("relative/path"), "relative/path");
        assert_eq!(w(""), ".");
        assert_eq!(m(""), ".");
        // Relative -w normalises dot segments, duplicate separators and
        // trailing slashes, and escapes literal backslashes for NTFS.
        assert_eq!(w("a//b"), "a\\b");
        assert_eq!(w("./x"), "x");
        assert_eq!(w("a/../b"), "b");
        assert_eq!(w("a/b/../"), "a\\");
        assert_eq!(w("a/../"), ".");
        assert_eq!(w("a\\b"), "a\u{f05c}b");
        // `.` / paths above cwd resolve against the current Windows directory.
        assert_eq!(w("."), "D:\\DoubaoData\\work");
        assert_eq!(w("./"), "D:\\DoubaoData\\work\\");
        assert_eq!(w("../x"), "D:\\DoubaoData\\x");
    }

    #[test]
    fn unix_mnt_paths_to_windows() {
        assert_eq!(w("/mnt/c/Users/Administrator"), "C:\\Users\\Administrator");
        assert_eq!(w("/mnt/c"), "C:\\");
        assert_eq!(w("/mnt/c/"), "C:\\");
        assert_eq!(m("/mnt/c"), "C:/");
        assert_eq!(m("/mnt/c/Users/Administrator"), "C:/Users/Administrator");
        assert_eq!(w("/mnt/d/WSL/Distro"), "D:\\WSL\\Distro");
        assert_eq!(w("/mnt/c/../d/x"), "D:\\x");
        assert_eq!(m("/mnt/c/../d/x"), "D:/x");
    }

    #[test]
    fn trailing_slashes_are_preserved_to_windows() {
        assert_eq!(w("/mnt/c/Users/"), "C:\\Users\\");
        assert_eq!(m("/mnt/c/Users/"), "C:/Users/");
        assert_eq!(w("/mnt/c/DOESNOTEXIST/"), "C:\\DOESNOTEXIST\\");
        assert_eq!(w("/mnt/c/Users///"), "C:\\Users\\");
        // A trailing slash at the drive root does not produce a doubled slash.
        assert_eq!(w("/mnt/c//"), "C:\\");
    }

    #[test]
    fn unix_other_paths_to_wsl_unc() {
        assert_eq!(w("/home"), "\\\\wsl.localhost\\Ubuntu-24.04\\home");
        assert_eq!(m("/home"), "//wsl.localhost/Ubuntu-24.04/home");
        assert_eq!(
            w("/mnt/wsl/share"),
            "\\\\wsl.localhost\\Ubuntu-24.04\\mnt\\wsl\\share"
        );
        assert_eq!(w("/tmp/"), "\\\\wsl.localhost\\Ubuntu-24.04\\tmp\\");
        assert_eq!(m("/tmp/"), "//wsl.localhost/Ubuntu-24.04/tmp/");
        assert_eq!(w("/proc/1/"), "\\\\wsl.localhost\\Ubuntu-24.04\\proc\\1\\");
        assert_eq!(w("/"), "\\\\wsl.localhost\\Ubuntu-24.04\\");
        assert_eq!(m("/"), "//wsl.localhost/Ubuntu-24.04/");
    }

    #[test]
    fn absolute_unix_relative_input_uses_windows_cwd() {
        // cwd D:\DoubaoData\work -> /mnt/d/DoubaoData/work
        assert_eq!(w_abs("sub/dir"), "D:\\DoubaoData\\work\\sub\\dir");
        assert_eq!(
            w_abs("/home/me"),
            "\\\\wsl.localhost\\Ubuntu-24.04\\home\\me"
        );
    }

    #[test]
    fn custom_mount_root_is_respected() {
        let c = ctx().with_mount_root("/win");
        assert_eq!(
            translate("C:\\Users", PathMode::ToUnix, false, &c).unwrap(),
            "/win/c/Users"
        );
        assert_eq!(
            translate("/win/d/x", PathMode::ToWindows, false, &c).unwrap(),
            "D:\\x"
        );
    }

    #[test]
    fn ntfs_escape_conventions_round_trip() {
        let escaped = "wslpath_foo\u{f05c}\u{f03a}：？｜bar";
        let literal = "wslpath_foo\\:：？｜bar";
        // WSL path -> Windows escapes characters that NTFS forbids.
        assert_eq!(w(&format!("/mnt/c/{literal}")), format!("C:\\{escaped}"));
        assert_eq!(
            w(&format!("/data/{literal}")),
            format!("\\\\wsl.localhost\\Ubuntu-24.04\\data\\{escaped}")
        );
        // DrvFs Windows -> WSL keeps the escaped spelling (text-based mapping).
        assert_eq!(u(&format!("C:\\{escaped}")), format!("/mnt/c/{escaped}"));
        // \\wsl.localhost Windows -> WSL unescapes.
        assert_eq!(
            u(&format!("\\\\wsl.localhost\\Ubuntu-24.04\\data\\{escaped}")),
            format!("/data/{literal}")
        );
        // All NTFS-illegal ASCII characters use U+F000 + byte.
        assert_eq!(
            escape_component("a*b?c\"d<e>f|g:h\\i"),
            "a\u{f02a}b\u{f03f}c\u{f022}d\u{f03c}e\u{f03e}f\u{f07c}g\u{f03a}h\u{f05c}i"
        );
        assert_eq!(
            unescape_component(
                "a\u{f02a}b\u{f03f}c\u{f022}d\u{f03c}e\u{f03e}f\u{f07c}g\u{f03a}h\u{f05c}i"
            ),
            "a*b?c\"d<e>f|g:h\\i"
        );
        // A private-use code point that does not map to an illegal character
        // is left untouched.
        assert_eq!(unescape_component("\u{f020}\u{f041}"), "\u{f020}\u{f041}");
    }

    #[test]
    fn error_display_matches_wslpath() {
        let e = translate("\\\\server\\share", PathMode::ToUnix, false, &ctx()).unwrap_err();
        assert_eq!(e.to_string(), "wslpath: \\\\server\\share");
    }
}
