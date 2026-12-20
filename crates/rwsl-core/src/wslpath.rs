//! Native reimplementation of `wslpath` — translation between Windows and
//! WSL paths.
//!
//! The behaviour mirrors the real `wslpath` tool (tested against
//! Ubuntu-24.04 on WSL 3.0):
//!
//! | input                     | `-u` (→ WSL)             | `-w` (→ Windows)                              |
//! |---------------------------|--------------------------|-----------------------------------------------|
//! | `C:\Users\me`             | `/mnt/c/Users/me`        | (relative path rules)                         |
//! | `C:\`                     | `/mnt/c/`                | –                                             |
//! | `D:/a/b`                  | `/mnt/d/a/b`             | –                                             |
//! | `\\wsl$\D\home`           | `/home`                  | –                                             |
//! | `\\wsl.localhost\D\etc`   | `/etc`                   | –                                             |
//! | `\\server\share\dir`      | error                    | –                                             |
//! | `\relative`               | `/mnt/<cwd-drive>/relative` | –                                          |
//! | `/mnt/c/Users/me`         | –                        | `C:\Users\me`                                 |
//! | `/mnt/c`                  | –                        | `C:\`                                         |
//! | `/home`                   | –                        | `\\wsl.localhost\<distro>\home`               |
//! | `/mnt/c/../d/x`           | –                        | `D:\x` (normalised)                           |
//! | `relative/path`           | `relative/path`          | `relative\path`                               |
//!
//! With `-a` a relative input is first resolved against the current working
//! directory. With `-m` the Windows result uses `/` instead of `\`.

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
        PathContext { cwd_windows, distro_name: distro_name.into(), mount_root: "/mnt/".to_string() }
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
        self.mount_root.split('/').filter(|s| !s.is_empty()).collect()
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
pub fn translate(input: &str, mode: PathMode, absolute: bool, ctx: &PathContext) -> Result<String, PathError> {
    if input.is_empty() {
        return Err(PathError { input: input.to_string() });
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
    let err = || PathError { input: input.to_string() };

    // \\wsl$\<distro>\<path> and \\wsl.localhost\<distro>\<path> (either slash).
    if let Some(rest) = strip_wsl_unc(input) {
        // rest = "<distro>\<path...>" or "<distro>" (possibly with trailing sep)
        let rest = rest.trim_start_matches(['\\', '/']);
        let (distro, path_part) = match rest.find(['\\', '/']) {
            Some(idx) => (&rest[..idx], &rest[idx + 1..]),
            None => (rest, ""),
        };
        if distro.is_empty() {
            return Err(err());
        }
        let path_part = path_part.trim_matches(['\\', '/']);
        if path_part.is_empty() {
            return Ok("/".to_string());
        }
        return Ok(format!("/{}", collapse_slashes(&path_part.replace('\\', "/"))));
    }

    let bytes = input.as_bytes();

    // Drive-qualified absolute path: X:\... or X:/...
    if bytes.len() >= 3 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' && matches!(bytes[2], b'\\' | b'/') {
        let drive = (bytes[0] as char).to_ascii_lowercase();
        let rest = &input[3..];
        let rest_trimmed = rest.trim_start_matches(['\\', '/']);
        let rest_unix = collapse_slashes(&rest_trimmed.replace('\\', "/"));
        return Ok(format!("{}{}/{}", ctx.mount_root, drive, rest_unix));
    }

    // Drive-relative path "C:foo" is rejected by wslpath; a bare "C:" is
    // treated like an ordinary relative name.
    if bytes.len() > 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' {
        return Err(err());
    }

    // Leading separator (single): drive-rooted on the current drive.
    // Also covers POSIX-looking inputs such as "/mnt/c/x" — on Windows those
    // are root-relative paths on the current drive, and so is the output of
    // the real wslpath ("/mnt/<cwd-drive>/mnt/c/x").
    if input.starts_with('\\') || input.starts_with('/') {
        if input.starts_with("\\\\") || input.starts_with("//") {
            // Other UNC paths (\\server\share) are not translatable.
            return Err(err());
        }
        let drive = cwd_drive(ctx).ok_or_else(err)?;
        let rest = input.trim_start_matches(['\\', '/']);
        let rest_unix = collapse_slashes(&rest.replace('\\', "/"));
        return Ok(format!("{}{}/{}", ctx.mount_root, drive.to_ascii_lowercase(), rest_unix));
    }

    // Relative path.
    if absolute {
        let cwd = ctx.cwd_windows.as_deref().ok_or_else(err)?;
        let joined = join_windows(cwd, input);
        return to_unix(&joined, false, ctx);
    }

    Ok(input.to_string())
}

fn strip_wsl_unc(input: &str) -> Option<&str> {
    for prefix in [
        "\\\\wsl$\\",
        "\\\\wsl.localhost\\",
        "//wsl$/",
        "//wsl.localhost/",
        "\\\\?\\UNC\\wsl$\\",
        "\\\\?\\UNC\\wsl.localhost\\",
    ] {
        if let Some(rest) = strip_prefix_ignore_ascii_case(input, prefix) {
            return Some(rest);
        }
    }
    None
}

fn strip_prefix_ignore_ascii_case<'a>(s: &'a str, prefix: &str) -> Option<&'a str> {
    if s.len() >= prefix.len() && s[..prefix.len()].eq_ignore_ascii_case(prefix) {
        Some(&s[prefix.len()..])
    } else {
        None
    }
}

fn cwd_drive(ctx: &PathContext) -> Option<char> {
    let cwd = ctx.cwd_windows.as_deref()?;
    let first = cwd.chars().next()?;
    if first.is_ascii_alphabetic() && cwd[1..].starts_with(':') {
        Some(first)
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

fn join_windows(base: &str, relative: &str) -> String {
    let rel = relative.trim_start_matches(['\\', '/']).replace('/', "\\");
    let base = base.trim_end_matches(['\\', '/']);
    format!("{base}\\{rel}")
}

// ---------------------------------------------------------------------------
// WSL → Windows
// ---------------------------------------------------------------------------

fn to_windows(input: &str, mode: PathMode, absolute: bool, ctx: &PathContext) -> Result<String, PathError> {
    let err = || PathError { input: input.to_string() };
    let sep = if mode == PathMode::ToWindowsSlash { "/" } else { "\\" };

    let mut path = input.to_string();
    if absolute && !path.starts_with('/') {
        // Resolve a relative WSL path against the current directory. On the
        // Windows host the cwd is a Windows path, so translate it to WSL form.
        let cwd = match &ctx.cwd_windows {
            Some(cwd) => to_unix(cwd, false, ctx)?,
            None => return Err(err()),
        };
        path = format!("{}/{}", cwd.trim_end_matches('/'), path.trim_start_matches("./"));
    }

    if !path.starts_with('/') {
        // Relative WSL path: only the separators change.
        return Ok(path.replace('/', sep));
    }

    // Normalise components (resolves "." and "..", collapses separators).
    let comps = normalize_unix(&path);

    // /mnt/<letter>[/…] → X:\… or X:/…
    let mount = ctx.mount_components();
    if comps.len() > mount.len()
        && comps[..mount.len()].iter().zip(mount.iter()).all(|(a, b)| a.eq_ignore_ascii_case(b))
        && comps[mount.len()].len() == 1
        && comps[mount.len()].as_bytes()[0].is_ascii_alphabetic()
    {
        let drive = comps[mount.len()].to_ascii_uppercase();
        let rest = comps[mount.len() + 1..].join(sep);
        if rest.is_empty() {
            return Ok(format!("{drive}:{sep}"));
        }
        return Ok(format!("{drive}:{sep}{rest}"));
    }

    // Everything else lives under \\wsl.localhost\<distro>\…
    let host_prefix = if mode == PathMode::ToWindowsSlash { "//wsl.localhost/" } else { "\\\\wsl.localhost\\" };
    let rest = comps.join(sep);
    let distro = &ctx.distro_name;
    if rest.is_empty() {
        return Ok(format!("{host_prefix}{distro}{sep}"));
    }
    Ok(format!("{host_prefix}{distro}{sep}{rest}"))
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

    // --- expectations captured from the real wslpath on Ubuntu-24.04 ---

    #[test]
    fn windows_drive_paths_to_unix() {
        assert_eq!(u("C:\\Users\\Administrator"), "/mnt/c/Users/Administrator");
        assert_eq!(u("C:\\"), "/mnt/c/");
        assert_eq!(u("D:/a/b"), "/mnt/d/a/b");
        assert_eq!(u("C:\\Program Files\\x y"), "/mnt/c/Program Files/x y");
        assert_eq!(u("c:\\Windows"), "/mnt/c/Windows");
    }

    #[test]
    fn wsl_unc_paths_to_unix() {
        assert_eq!(u("\\\\wsl$\\Ubuntu-24.04\\home"), "/home");
        assert_eq!(u("\\\\wsl.localhost\\Ubuntu-24.04\\etc"), "/etc");
        assert_eq!(u("//wsl$/Ubuntu-24.04/var/log"), "/var/log");
        assert_eq!(u("\\\\wsl$\\Ubuntu-24.04"), "/");
    }

    #[test]
    fn other_unc_and_drive_relative_are_rejected() {
        assert_eq!(translate("\\\\server\\share\\dir", PathMode::ToUnix, false, &ctx()), Err(PathError { input: "\\\\server\\share\\dir".into() }));
        assert!(translate("C:relative", PathMode::ToUnix, false, &ctx()).is_err());
        // A bare "C:" is treated as a plain relative name by wslpath.
        assert_eq!(u("C:"), "C:");
    }

    #[test]
    fn root_relative_uses_cwd_drive() {
        assert_eq!(u("\\relative"), "/mnt/d/relative");
        // Linux-looking inputs are root-relative on the current drive, exactly
        // like the real wslpath: "/mnt/c/x" => "/mnt/<cwd-drive>/mnt/c/x".
        assert_eq!(u("/mnt/c/Users"), "/mnt/d/mnt/c/Users");
    }

    #[test]
    fn relative_paths() {
        assert_eq!(u("relative/path"), "relative/path");
        assert_eq!(u_abs("foo\\bar"), "/mnt/d/DoubaoData/work/foo/bar");
        assert_eq!(w("relative/path"), "relative\\path");
        assert_eq!(m("relative/path"), "relative/path");
    }

    #[test]
    fn unix_mnt_paths_to_windows() {
        assert_eq!(w("/mnt/c/Users/Administrator"), "C:\\Users\\Administrator");
        assert_eq!(w("/mnt/c"), "C:\\");
        assert_eq!(m("/mnt/c"), "C:/");
        assert_eq!(m("/mnt/c/Users/Administrator"), "C:/Users/Administrator");
        assert_eq!(w("/mnt/d/WSL/Distro"), "D:\\WSL\\Distro");
        assert_eq!(w("/mnt/c/../d/x"), "D:\\x");
        assert_eq!(m("/mnt/c/../d/x"), "D:/x");
    }

    #[test]
    fn unix_other_paths_to_wsl_unc() {
        assert_eq!(w("/home"), "\\\\wsl.localhost\\Ubuntu-24.04\\home");
        assert_eq!(m("/home"), "//wsl.localhost/Ubuntu-24.04/home");
        assert_eq!(w("/mnt/wsl/share"), "\\\\wsl.localhost\\Ubuntu-24.04\\mnt\\wsl\\share");
        assert_eq!(w("/tmp/"), "\\\\wsl.localhost\\Ubuntu-24.04\\tmp");
        assert_eq!(w("/"), "\\\\wsl.localhost\\Ubuntu-24.04\\");
    }

    #[test]
    fn absolute_unix_relative_input_uses_windows_cwd() {
        // cwd D:\DoubaoData\work -> /mnt/d/DoubaoData/work
        assert_eq!(w_abs("sub/dir"), "D:\\DoubaoData\\work\\sub\\dir");
        assert_eq!(w_abs("/home/me"), "\\\\wsl.localhost\\Ubuntu-24.04\\home\\me");
    }

    #[test]
    fn custom_mount_root_is_respected() {
        let c = ctx().with_mount_root("/win");
        assert_eq!(translate("C:\\Users", PathMode::ToUnix, false, &c).unwrap(), "/win/c/Users");
        assert_eq!(translate("/win/d/x", PathMode::ToWindows, false, &c).unwrap(), "D:\\x");
    }

    #[test]
    fn error_display_matches_wslpath() {
        let e = translate("\\\\server\\share", PathMode::ToUnix, false, &ctx()).unwrap_err();
        assert_eq!(e.to_string(), "wslpath: \\\\server\\share");
    }
}
