//! `rwslpath` — Rust rewrite of WSL's `wslpath` tool.
//!
//! Translates between Windows and WSL (Linux) path formats, reproducing the
//! behaviour of `wslpath` in WSL 3.x:
//!
//! ```text
//! Usage:
//!     -a      Force result to absolute path format.
//!     -u      Translate from a Windows path to a WSL path (default).
//!     -w      Translate from a WSL path to a Windows path.
//!     -m      Translate from a WSL path to a Windows path, with '/' instead of '\'.
//! ```

#[cfg(windows)]
fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    std::process::exit(run(&args));
}

#[cfg(not(windows))]
fn main() {
    eprintln!("rwslpath requires Windows (it reads the current directory and the default distribution name).");
    std::process::exit(1);
}

#[cfg(windows)]
const USAGE: &str = "\
Usage:
    -a
        Force result to absolute path format.
    -u
        Translate from a Windows path to a WSL path (default).
    -w
        Translate from a WSL path to a Windows path.
    -m
        Translate from a WSL path to a Windows path, with '/' instead of '\\'

Example: rwslpath 'c:\\users'";

#[cfg(windows)]
fn run(args: &[String]) -> i32 {
    use rwsl_core::wslpath::{translate, PathContext, PathMode};

    let mut mode: Option<PathMode> = None;
    let mut absolute = false;
    let mut distro: Option<String> = None;
    let mut path: Option<String> = None;

    let mut i = 0usize;
    while i < args.len() {
        let arg = args[i].as_str();
        match arg {
            "-a" => absolute = true,
            "-u" => {
                if matches!(mode, Some(m) if m != PathMode::ToUnix) {
                    print_usage();
                    return 1;
                }
                mode = Some(PathMode::ToUnix);
            }
            "-w" => {
                if matches!(mode, Some(m) if m != PathMode::ToWindows) {
                    print_usage();
                    return 1;
                }
                mode = Some(PathMode::ToWindows);
            }
            "-m" => {
                if matches!(mode, Some(m) if m != PathMode::ToWindowsSlash) {
                    print_usage();
                    return 1;
                }
                mode = Some(PathMode::ToWindowsSlash);
            }
            "-h" | "--help" | "-?" => {
                println!("{USAGE}");
                return 0;
            }
            "-d" | "--distro" => {
                i += 1;
                if i >= args.len() {
                    print_usage();
                    return 1;
                }
                distro = Some(args[i].clone());
            }
            other if other.starts_with('-') && other.len() > 1 => {
                print_usage();
                return 1;
            }
            other => {
                if path.is_some() {
                    // wslpath accepts exactly one path.
                    print_usage();
                    return 1;
                }
                path = Some(other.to_string());
            }
        }
        i += 1;
    }

    let Some(path) = path else {
        print_usage();
        return 1;
    };

    let distro_name = distro
        .or_else(rwsl_service::registry::default_distro_name)
        .unwrap_or_else(|| "Ubuntu".to_string());
    let ctx = PathContext::new(distro_name, rwsl_service::strings::current_directory());
    let mode = mode.unwrap_or(PathMode::ToUnix);

    match translate(&path, mode, absolute, &ctx) {
        Ok(out) => {
            println!("{out}");
            0
        }
        Err(message) => {
            // wslpath prints "wslpath: <input>" on translation errors.
            eprintln!("{message}");
            1
        }
    }
}

#[cfg(windows)]
fn print_usage() {
    println!("{USAGE}");
}
