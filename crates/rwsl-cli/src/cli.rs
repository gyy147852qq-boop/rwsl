//! Command-line parser for `rwsl`, compatible with the `wsl.exe` switch
//! grammar.
//!
//! ```text
//! rwsl [options] [command]
//!   -d, --distribution <name>   run in the given distribution
//!   -u, --user <name>           run as the given user
//!   --cd <dir>                  working directory (Windows or Linux path)
//!   -e, --exec <cmd...>         execute the rest of the command line directly
//!   --shell-type <type>         none | standard | login | noprofile
//!   -s, --set-default <name>    set the default distribution
//!   -t, --terminate <name>      terminate the distribution
//!   --shutdown                  shut down all distributions
//!   -l, --list [--all] [--running] [-q|--quiet] [-v|--verbose]
//!   --status                    show default distribution / version
//!   --version                   show version information
//!   --set-default-version <n>   default WSL version for new distributions
//!   --unregister <name>         unregister (delete) a distribution
//!   --                          stop option parsing; the rest is the command
//!   -h, --help                  this help
//! ```

use std::fmt;

/// Parsed command line.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Options {
    pub distro: Option<String>,
    pub user: Option<String>,
    pub cd: Option<String>,
    pub shell_type: Option<String>,
    /// Command argv to execute inside the distribution (empty → interactive shell).
    pub command: Vec<String>,
    pub set_default: Option<String>,
    pub terminate: Option<String>,
    pub shutdown: bool,
    pub list: bool,
    pub list_all: bool,
    pub list_running: bool,
    pub list_quiet: bool,
    pub list_verbose: bool,
    pub status: bool,
    pub version: bool,
    pub help: bool,
    pub set_default_version: Option<String>,
    pub unregister: Option<String>,
    /// A `wsl.exe` verb that this rewrite does not implement yet.
    pub unsupported: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParseError(pub String);

impl fmt::Display for ParseError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for ParseError {}

/// `wsl.exe` verbs that are recognised but not implemented in `rwsl` 0.1.
const UNSUPPORTED_VERBS: &[&str] = &[
    "--import",
    "--export",
    "--install",
    "--update",
    "--mount",
    "--unmount",
    "--manage",
    "--debug-shell",
    "--set-version",
    "--web-download",
    "--no-distribution",
    "--no-launch",
    "--enable-wsl1",
    "--fixed-vhd",
    "--vhd",
];

/// Parses command-line arguments (without the program name).
pub fn parse(args: &[String]) -> Result<Options, ParseError> {
    let mut o = Options::default();
    let mut i = 0usize;
    let mut command_started = false;

    while i < args.len() {
        let tok = args[i].as_str();

        if command_started {
            o.command.push(tok.to_string());
            i += 1;
            continue;
        }

        match tok {
            "--" => {
                command_started = true;
                i += 1;
            }
            "-e" | "--exec" => {
                // Everything after -e is the command, verbatim.
                command_started = true;
                i += 1;
            }
            "-d" | "--distribution" => o.distro = Some(take_value(args, &mut i, tok)?),
            "-u" | "--user" => o.user = Some(take_value(args, &mut i, tok)?),
            "--cd" => o.cd = Some(take_value(args, &mut i, tok)?),
            "--shell-type" => o.shell_type = Some(take_value(args, &mut i, tok)?),
            "-s" | "--set-default" => o.set_default = Some(take_value(args, &mut i, tok)?),
            "-t" | "--terminate" => o.terminate = Some(take_value(args, &mut i, tok)?),
            "--shutdown" => {
                o.shutdown = true;
                i += 1;
            }
            "-l" | "--list" => {
                o.list = true;
                i += 1;
            }
            "--all" => {
                o.list_all = true;
                i += 1;
            }
            "--running" => {
                o.list_running = true;
                i += 1;
            }
            "-q" | "--quiet" => {
                o.list_quiet = true;
                i += 1;
            }
            "-v" | "--verbose" => {
                o.list_verbose = true;
                i += 1;
            }
            "--status" => {
                o.status = true;
                i += 1;
            }
            "--version" => {
                o.version = true;
                i += 1;
            }
            "-h" | "--help" | "-?" | "/?" => {
                o.help = true;
                i += 1;
            }
            "--set-default-version" => o.set_default_version = Some(take_value(args, &mut i, tok)?),
            "--unregister" => o.unregister = Some(take_value(args, &mut i, tok)?),
            other if UNSUPPORTED_VERBS.contains(&other) => {
                o.unsupported = Some(other.to_string());
                i += 1;
            }
            other if other.starts_with("--") && other.contains('=') => {
                let (flag, value) = other.split_once('=').unwrap();
                let value = value.to_string();
                match flag {
                    "--distribution" => o.distro = Some(value),
                    "--user" => o.user = Some(value),
                    "--cd" => o.cd = Some(value),
                    "--shell-type" => o.shell_type = Some(value),
                    "--set-default" => o.set_default = Some(value),
                    "--terminate" => o.terminate = Some(value),
                    "--set-default-version" => o.set_default_version = Some(value),
                    "--unregister" => o.unregister = Some(value),
                    _ => return Err(ParseError(format!("Invalid command line option: {other}"))),
                }
                i += 1;
            }
            other if other.starts_with('-') && other.len() > 1 => {
                return Err(ParseError(format!("Invalid command line option: {other}")));
            }
            _ => {
                // First non-option token: the Linux command starts here.
                command_started = true;
            }
        }
    }

    Ok(o)
}

fn take_value(args: &[String], i: &mut usize, flag: &str) -> Result<String, ParseError> {
    if *i + 1 >= args.len() || args[*i + 1].is_empty() {
        return Err(ParseError(format!("Missing value for option: {flag}")));
    }
    let value = args[*i + 1].clone();
    *i += 2;
    Ok(value)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(args: &[&str]) -> Options {
        parse(&args.iter().map(|s| s.to_string()).collect::<Vec<_>>()).unwrap()
    }

    #[test]
    fn empty_is_interactive_default_distro() {
        assert_eq!(p(&[]), Options::default());
    }

    #[test]
    fn distro_and_command_after_double_dash() {
        let o = p(&["-d", "Ubuntu-24.04", "--", "ls", "-la"]);
        assert_eq!(o.distro.as_deref(), Some("Ubuntu-24.04"));
        assert_eq!(o.command, vec!["ls", "-la"]);
    }

    #[test]
    fn command_without_separator() {
        let o = p(&["-d", "Ubuntu-24.04", "uname", "-a"]);
        assert_eq!(o.distro.as_deref(), Some("Ubuntu-24.04"));
        assert_eq!(o.command, vec!["uname", "-a"]);
    }

    #[test]
    fn exec_takes_everything_verbatim() {
        let o = p(&["-d", "kali-linux", "-e", "bash", "-lc", "echo hi"]);
        assert_eq!(o.distro.as_deref(), Some("kali-linux"));
        assert_eq!(o.command, vec!["bash", "-lc", "echo hi"]);
    }

    #[test]
    fn flags_after_command_belong_to_the_command() {
        let o = p(&["-d", "Ubuntu", "sh", "-d", "--shutdown"]);
        assert_eq!(o.command, vec!["sh", "-d", "--shutdown"]);
        assert!(!o.shutdown);
    }

    #[test]
    fn equals_form_and_modifiers() {
        let o = p(&["--distribution=Ubuntu-24.04", "--user", "root", "--cd=/tmp", "--shell-type=login", "ls"]);
        assert_eq!(o.distro.as_deref(), Some("Ubuntu-24.04"));
        assert_eq!(o.user.as_deref(), Some("root"));
        assert_eq!(o.cd.as_deref(), Some("/tmp"));
        assert_eq!(o.shell_type.as_deref(), Some("login"));
        assert_eq!(o.command, vec!["ls"]);
    }

    #[test]
    fn list_modifiers() {
        let o = p(&["--list", "--verbose", "--running"]);
        assert!(o.list && o.list_verbose && o.list_running && !o.list_quiet);
        let o = p(&["-l", "-q"]);
        assert!(o.list && o.list_quiet);
    }

    #[test]
    fn management_verbs() {
        assert_eq!(p(&["--terminate", "Ubuntu"]).terminate.as_deref(), Some("Ubuntu"));
        assert_eq!(p(&["-t", "Ubuntu"]).terminate.as_deref(), Some("Ubuntu"));
        assert_eq!(p(&["-s", "kali-linux"]).set_default.as_deref(), Some("kali-linux"));
        assert_eq!(p(&["--set-default-version", "2"]).set_default_version.as_deref(), Some("2"));
        assert_eq!(p(&["--unregister", "Ubuntu"]).unregister.as_deref(), Some("Ubuntu"));
        assert!(p(&["--shutdown"]).shutdown);
        assert!(p(&["--status"]).status);
        assert!(p(&["--version"]).version);
        assert!(p(&["--help"]).help);
    }

    #[test]
    fn unsupported_verbs_are_recognised() {
        assert_eq!(p(&["--export", "Ubuntu", "x.tar"]).unsupported.as_deref(), Some("--export"));
        assert_eq!(p(&["--install"]).unsupported.as_deref(), Some("--install"));
    }

    #[test]
    fn missing_value_is_an_error() {
        assert!(parse(&["-d".to_string()]).is_err());
        assert!(parse(&["--cd".to_string(), String::new()]).is_err());
    }

    #[test]
    fn unknown_option_is_an_error() {
        let e = parse(&["--frobnicate".to_string()]).unwrap_err();
        assert!(e.0.contains("Invalid command line option: --frobnicate"), "{e}");
    }
}
