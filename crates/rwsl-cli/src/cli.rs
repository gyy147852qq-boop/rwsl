//! Command-line parser for `rwsl`, compatible with the `wsl.exe` switch
//! grammar.
//!
//! ```text
//! rwsl [options] [command]
//!   -d, --distribution <name>   run in the given distribution
//!   --distribution-id <guid>    run in the distribution with this GUID
//!   --system                    run in the WSLg system distribution
//!   -u, --user <name>           run as the given user
//!   --cd <dir>                  working directory (Windows or Linux path)
//!   -e, --exec <cmd...>         execute the rest of the command line directly
//!   --shell-type <type>         none | standard | login
//!   -s, --set-default <name>    set the default distribution
//!   -t, --terminate <name>      terminate the distribution
//!   --shutdown [--force]        shut down all distributions
//!   -l, --list [--all] [--running] [-q|--quiet] [-v|--verbose] [-o|--online]
//!   --status                    show default distribution / version
//!   --version, -v               show version information
//!   --set-default-version <n>   default WSL version for new distributions
//!   --unregister <name>         unregister (delete) a distribution
//!   --export <distro> <file> [--vhd|--format tar|tar.gz|tar.xz|vhd]
//!   --import <distro> <location> <file> [--version <1|2>] [--vhd]
//!   --import-in-place <distro> <vhd-file>
//!   --set-version <distro> <1|2>
//!   --manage <distro> --set-sparse, -s <true|false> [--allow-unsafe]
//!                     | --move <dir> | --set-default-user <user>
//!                     | --resize <size> | --compact
//!   --mount <disk> [--vhd] [--bare] [--name <n>|-n] [--type <t>|-t]
//!                  [--options <o>|-o] [--partition <n>|-p]
//!   --unmount [disk]
//!   --                          stop option parsing; the rest is the command
//!   --help                      this help
//!   --parent-console <pid>      hidden: attach to an existing console (like wsl.exe)
//! ```

use std::fmt;

/// `LXSS_EXPORT_DISTRO_FLAGS_*` (keep in sync with `rwsl-service::transfer`).
pub const EXPORT_FLAG_VHD: u32 = 0x1;
pub const EXPORT_FLAG_GZIP: u32 = 0x2;
pub const EXPORT_FLAG_XZIP: u32 = 0x4;

/// `LXSS_IMPORT_DISTRO_FLAGS_*` (keep in sync with `rwsl-service::transfer`).
pub const IMPORT_FLAG_VHD: u32 = 0x1;
pub const IMPORT_FLAG_NO_OOBE: u32 = 0x4;

/// Parsed `rwsl --export <Distro> <FileName> [options]`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExportOptions {
    pub distro: String,
    pub file: String,
    pub flags: u32,
}

/// Parsed `rwsl --import <Distro> <InstallLocation> <FileName> [options]`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImportOptions {
    pub distro: String,
    pub location: String,
    pub file: String,
    /// 0 → the service's default version.
    pub version: u32,
    pub flags: u32,
}

/// Parsed `rwsl --set-version <Distro> <Version>`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SetVersionOptions {
    pub distro: String,
    pub version: u32,
}

/// Parsed `rwsl --import-in-place <Distro> <VhdFile>`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImportInPlaceOptions {
    pub distro: String,
    pub file: String,
}

/// The single action of a `--manage` invocation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ManageAction {
    SetSparse { sparse: bool, allow_unsafe: bool },
    Move(String),
    SetDefaultUser(String),
    Resize(u64),
    Compact,
}

/// Parsed `rwsl --manage <Distro> <action>`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ManageOptions {
    pub distro: String,
    pub action: ManageAction,
}

/// Parsed `rwsl --mount <Disk> [options]`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MountOptions {
    pub disk: String,
    pub vhd: bool,
    pub bare: bool,
    /// 1-based when given on the command line; 0 lets the service pick.
    pub partition: u32,
    pub name: Option<String>,
    pub fs_type: Option<String>,
    pub options: Option<String>,
}

/// Parsed `rwsl --unmount [Disk]`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UnmountOptions {
    pub disk: Option<String>,
}

/// Parsed command line.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Options {
    pub distro: Option<String>,
    /// `--distribution-id <GUID>` (takes precedence over `-d`; unlike `-d`, a
    /// later `--distribution-id` overwrites an earlier selector, like wsl.exe).
    pub distro_id: Option<String>,
    /// `--system`: run in the hidden WSLg system distribution.
    pub system: bool,
    pub user: Option<String>,
    pub cd: Option<String>,
    pub shell_type: Option<String>,
    /// Command argv to execute inside the distribution (empty → interactive shell).
    pub command: Vec<String>,
    pub set_default: Option<String>,
    pub terminate: Option<String>,
    pub shutdown: bool,
    /// `--force` together with `--shutdown`.
    pub shutdown_force: bool,
    pub list: bool,
    pub list_all: bool,
    pub list_running: bool,
    pub list_quiet: bool,
    pub list_verbose: bool,
    /// `-o` / `--online`: list installable distributions from the manifest
    /// (only valid together with `--list`, like wsl.exe).
    pub list_online: bool,
    pub status: bool,
    pub version: bool,
    pub help: bool,
    /// `--debug-shell`: attach to the debug shell pipe (rest of command line
    /// is ignored, like wsl.exe).
    pub debug_shell: bool,
    /// Hidden `--parent-console <pid>`: detach from the current console and
    /// attach to the given process's console before doing anything else.
    pub parent_console: Option<u32>,
    pub set_default_version: Option<String>,
    pub unregister: Option<String>,
    pub export: Option<ExportOptions>,
    pub import: Option<ImportOptions>,
    pub import_in_place: Option<ImportInPlaceOptions>,
    pub set_version: Option<SetVersionOptions>,
    pub manage: Option<ManageOptions>,
    pub mount: Option<MountOptions>,
    pub unmount: Option<UnmountOptions>,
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

/// `wsl.exe` verbs that are recognised but not implemented in `rwsl` yet.
const UNSUPPORTED_VERBS: &[&str] = &[
    "--install",
    "--update",
    "--uninstall",
    "--web-download",
    "--no-distribution",
    "--no-launch",
    "--enable-wsl1",
    "--fixed-vhd",
];

/// Parses command-line arguments (without the program name).
pub fn parse(args: &[String]) -> Result<Options, ParseError> {
    let mut o = Options::default();
    let mut i = 0usize;
    let mut command_started = false;
    // After `--list` wsl.exe only accepts list modifiers, e.g. `-l --status`
    // and `-l --version` are rejected as invalid options.
    let mut list_mode = false;

    while i < args.len() {
        let tok = args[i].as_str();

        if command_started {
            o.command.push(tok.to_string());
            i += 1;
            continue;
        }

        if list_mode {
            // `wsl -l --` is accepted, while anything after the terminator
            // becomes a positional argument and is rejected by the list
            // sub-parser (`wsl -l -- -q` → invalid `-q`).
            if tok == "--" {
                if i + 1 < args.len() {
                    return Err(ParseError(format!(
                        "Invalid command line option: {}",
                        args[i + 1]
                    )));
                }
                break;
            }
            // wsl.exe's argument parser accepts grouped short flags for the
            // boolean list modifiers, e.g. `wsl -l -qv` or `wsl -l -qvo`.
            if tok.starts_with('-') && !tok.starts_with("--") && tok.len() > 2 {
                if tok[1..].chars().all(|c| matches!(c, 'q' | 'v' | 'o')) {
                    for c in tok[1..].chars() {
                        match c {
                            'q' => o.list_quiet = true,
                            'v' => o.list_verbose = true,
                            'o' => o.list_online = true,
                            _ => unreachable!(),
                        }
                    }
                    i += 1;
                    continue;
                }
                return Err(ParseError(format!("Invalid command line option: {tok}")));
            }
            match tok {
                "--all" => o.list_all = true,
                "--running" => o.list_running = true,
                "-q" | "--quiet" => o.list_quiet = true,
                "-v" | "--verbose" => o.list_verbose = true,
                "-o" | "--online" => o.list_online = true,
                _ => return Err(ParseError(format!("Invalid command line option: {tok}"))),
            }
            i += 1;
            continue;
        }

        match tok {
            "--debug-shell" => {
                // wsl.exe runs the debug shell immediately and ignores any
                // trailing arguments (even invalid ones); `--debug-shell=x`
                // is rejected as an invalid option further below.
                o.debug_shell = true;
                return Ok(o);
            }
            "--" => {
                command_started = true;
                i += 1;
            }
            "-e" | "--exec" => {
                if i + 1 >= args.len() {
                    return Err(ParseError(format!("Missing command after option: {tok}")));
                }
                // Everything after -e is the command, verbatim. An empty
                // first token (`-e ""`) is still a command (and succeeds with
                // no output, matching wsl.exe).
                command_started = true;
                i += 1;
            }
            "-d" | "--distribution" => {
                let value = take_value(args, &mut i, tok)?;
                if o.distro.is_some() || o.distro_id.is_some() {
                    return Err(ParseError("Distribution name already set".into()));
                }
                o.distro = Some(value);
            }
            "--distribution-id" => {
                let value = take_value(args, &mut i, tok)?;
                o.distro_id = Some(parse_distribution_id(&value)?);
                o.distro = None;
            }
            "--system" => {
                o.system = true;
                i += 1;
            }
            "-u" | "--user" => o.user = Some(take_value(args, &mut i, tok)?),
            "--cd" => o.cd = Some(take_value(args, &mut i, tok)?),
            "--shell-type" => {
                let value = take_value(args, &mut i, tok)?;
                o.shell_type = Some(parse_shell_type(&value)?);
            }
            "-s" | "--set-default" | "--setdefault" => {
                // Installed wsl.exe consumes the value and ignores any
                // trailing tokens (ValidateNoMoreArguments is not enforced).
                o.set_default = Some(take_value(args, &mut i, tok)?);
                return Ok(o);
            }
            "-t" | "--terminate" => {
                o.terminate = Some(take_value(args, &mut i, tok)?);
                return Ok(o);
            }
            "--shutdown" => {
                // `--shutdown` has its own sub-parser that accepts only
                // `--force`; anything else (including a command) is rejected.
                o.shutdown = true;
                i += 1;
                while i < args.len() {
                    if args[i] == "--force" {
                        o.shutdown_force = true;
                        i += 1;
                    } else if args[i] == "--" {
                        i += 1;
                        if i < args.len() {
                            return Err(ParseError(format!(
                                "Invalid command line option: {}",
                                args[i]
                            )));
                        }
                        break;
                    } else {
                        return Err(ParseError(format!(
                            "Invalid command line option: {}",
                            args[i]
                        )));
                    }
                }
            }
            "-l" | "--list" => {
                o.list = true;
                list_mode = true;
                i += 1;
            }
            "-v" => {
                // At top level wsl.exe treats -v as --version; only after
                // --list (handled in list_mode above) is it --verbose.
                // `--status` / `--version` act immediately and ignore all
                // trailing tokens, including `--help`.
                o.version = true;
                return Ok(o);
            }
            "--status" => {
                o.status = true;
                return Ok(o);
            }
            "--version" => {
                o.version = true;
                return Ok(o);
            }
            "--help" => {
                // The installed wsl.exe prints usage for `--help` and ignores
                // anything after it (even invalid options), exiting with -1.
                o.help = true;
                return Ok(o);
            }
            "--parent-console" => {
                let value = take_value(args, &mut i, tok)?;
                let pid = value.parse::<u32>().map_err(|_| {
                    ParseError(format!("Invalid parent console process ID '{value}'"))
                })?;
                o.parent_console = Some(pid);
            }
            "--set-default-version" => {
                o.set_default_version = Some(take_value(args, &mut i, tok)?);
                return Ok(o);
            }
            "--unregister" => {
                o.unregister = Some(take_value(args, &mut i, tok)?);
                return Ok(o);
            }
            "--export" => {
                match parse_export(&args[i + 1..])? {
                    Some(export) => o.export = Some(export),
                    // Missing positionals makes installed wsl.exe print its
                    // top-level usage and exit with -1.
                    None => {
                        o.help = true;
                        return Ok(o);
                    }
                }
                return Ok(o);
            }
            "--import" => {
                o.import = Some(parse_import(&args[i + 1..])?);
                return Ok(o);
            }
            "--import-in-place" => {
                match parse_import_in_place(&args[i + 1..])? {
                    Some(import) => o.import_in_place = Some(import),
                    None => {
                        o.help = true;
                        return Ok(o);
                    }
                }
                return Ok(o);
            }
            "--set-version" => {
                o.set_version = Some(parse_set_version(&args[i + 1..])?);
                return Ok(o);
            }
            "--manage" => {
                o.manage = Some(parse_manage(&args[i + 1..])?);
                return Ok(o);
            }
            "--mount" => {
                match parse_mount(&args[i + 1..])? {
                    Some(mount) => o.mount = Some(mount),
                    // `wsl.exe --mount` without a disk prints top-level usage.
                    None => {
                        o.help = true;
                        return Ok(o);
                    }
                }
                return Ok(o);
            }
            "--unmount" => {
                o.unmount = Some(parse_unmount(&args[i + 1..])?);
                return Ok(o);
            }
            other if UNSUPPORTED_VERBS.contains(&other) => {
                o.unsupported = Some(other.to_string());
                // Heavyweight install/update verbs own their remaining
                // options and positionals (e.g. `--install Ubuntu
                // --web-download`, `--update --pre-release`); consume the
                // rest so the caller reports the friendly unsupported message
                // instead of an unrelated option error.
                return Ok(o);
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

    if o.shell_type.as_deref() == Some("none") && o.command.is_empty() && o.import.is_none() {
        return Err(ParseError("--shell-type none requires a command".into()));
    }

    Ok(o)
}

/// `--shell-type` accepts exactly the lowercase values wsl.exe accepts;
/// `noprofile` and uppercase spellings are rejected (Wsl/E_INVALIDARG).
fn parse_shell_type(value: &str) -> Result<String, ParseError> {
    match value {
        "none" | "standard" | "login" => Ok(value.to_string()),
        other => Err(ParseError(format!(
            "Invalid shell type '{other}' (expected none, standard or login)"
        ))),
    }
}

/// Validates `--distribution-id`: a GUID with or without braces/hyphens.
fn parse_distribution_id(value: &str) -> Result<String, ParseError> {
    value
        .parse::<rwsl_core::guid::Guid>()
        .map(|_| value.to_string())
        .map_err(|_| ParseError(format!("Invalid distribution ID '{value}'")))
}

fn take_value(args: &[String], i: &mut usize, flag: &str) -> Result<String, ParseError> {
    // wsl.exe accepts an empty argv token as a value (e.g. `-u ""` reaches
    // the service and reports user-not-found, `-d ""` reports distro-not-found);
    // only a truly missing next token is a parse error.
    if *i + 1 >= args.len() {
        return Err(ParseError(format!("Missing value for option: {flag}")));
    }
    let value = args[*i + 1].clone();
    *i += 2;
    Ok(value)
}

/// True for anything that looks like an option rather than a positional
/// argument (`-` alone is a positional: stdin/stdout).
fn is_option(tok: &str) -> bool {
    tok.starts_with('-') && tok != "-"
}

/// Matches `wsl.exe`'s version parser: a leading decimal integer prefix is
/// accepted (`02` and `2x` both mean 2), then only 1 or 2 is valid.
pub(crate) fn parse_wsl_version(value: &str) -> Result<u32, ParseError> {
    let digits: String = value.chars().take_while(|c| c.is_ascii_digit()).collect();
    match digits.parse::<u32>() {
        Ok(1) => Ok(1),
        Ok(2) => Ok(2),
        _ => Err(ParseError(format!(
            "Invalid WSL version '{value}' (expected 1 or 2)"
        ))),
    }
}

fn parse_bool(value: &str) -> Result<bool, ParseError> {
    match value.to_ascii_lowercase().as_str() {
        "true" => Ok(true),
        "false" => Ok(false),
        other => Err(ParseError(format!(
            "Invalid boolean value '{other}' (expected true or false)"
        ))),
    }
}

fn parse_export_format(
    value: &str,
    flags: &mut u32,
    tar_format_set: &mut bool,
) -> Result<(), ParseError> {
    // wsl.exe compares --format values case-sensitively (`TAR` is rejected).
    match value {
        "tar" => *tar_format_set = true,
        "tar.gz" => *flags |= EXPORT_FLAG_GZIP,
        "tar.xz" => *flags |= EXPORT_FLAG_XZIP,
        "vhd" => *flags |= EXPORT_FLAG_VHD,
        other => {
            return Err(ParseError(format!(
                "Invalid --format value '{other}' (expected tar, tar.gz, tar.xz or vhd)"
            )))
        }
    }
    Ok(())
}

/// `--export <Distro> <FileName> [--vhd] [--format tar|tar.gz|tar.xz|vhd]`
///
/// `Ok(None)` means wsl.exe prints its top-level usage (fewer than two
/// positionals), while excess positionals are an invalid option.
fn parse_export(args: &[String]) -> Result<Option<ExportOptions>, ParseError> {
    let mut positionals: Vec<String> = Vec::new();
    let mut flags = 0u32;
    let mut tar_format_set = false;
    let mut i = 0usize;
    while i < args.len() {
        let tok = args[i].as_str();
        if tok == "--vhd" {
            flags |= EXPORT_FLAG_VHD;
            i += 1;
        } else if tok == "--format" {
            let value = take_value(args, &mut i, tok)?;
            parse_export_format(&value, &mut flags, &mut tar_format_set)?;
        } else if is_option(tok) {
            return Err(ParseError(format!("Invalid command line option: {tok}")));
        } else {
            positionals.push(tok.to_string());
            i += 1;
        }
    }
    if positionals.len() < 2 {
        return Ok(None);
    }
    if positionals.len() > 2 {
        return Err(ParseError(format!(
            "Invalid command line option: {}",
            positionals[2]
        )));
    }
    let format_count = (flags & (EXPORT_FLAG_VHD | EXPORT_FLAG_GZIP | EXPORT_FLAG_XZIP))
        .count_ones()
        + u32::from(tar_format_set);
    if format_count > 1 {
        return Err(ParseError(
            "only one export format may be given (--vhd, --format tar, tar.gz or tar.xz)".into(),
        ));
    }
    let file = positionals.remove(1);
    let distro = positionals.remove(0);
    Ok(Some(ExportOptions {
        distro,
        file,
        flags,
    }))
}

/// `--import <Distro> <InstallLocation> <FileName> [--version <1|2>] [--vhd]`
fn parse_import(args: &[String]) -> Result<ImportOptions, ParseError> {
    let mut positionals: Vec<String> = Vec::new();
    // Like wsl.exe, imports skip the first-run OOBE prompt by default.
    let mut flags = IMPORT_FLAG_NO_OOBE;
    let mut version = 0u32;
    let mut i = 0usize;
    while i < args.len() {
        let tok = args[i].as_str();
        if tok == "--vhd" {
            flags |= IMPORT_FLAG_VHD;
            i += 1;
        } else if tok == "--version" {
            let value = take_value(args, &mut i, tok)?;
            version = parse_wsl_version(&value)?;
        } else if is_option(tok) {
            return Err(ParseError(format!("Invalid command line option: {tok}")));
        } else {
            positionals.push(tok.to_string());
            i += 1;
        }
    }
    if positionals.len() < 3 {
        return Err(ParseError(
            "--import expects <DistributionName> <InstallLocation> <FileName>".into(),
        ));
    }
    if positionals.len() > 3 {
        return Err(ParseError(format!(
            "Invalid command line option: {}",
            positionals[3]
        )));
    }
    let file = positionals.remove(2);
    let location = positionals.remove(1);
    let distro = positionals.remove(0);
    Ok(ImportOptions {
        distro,
        location,
        file,
        version,
        flags,
    })
}

/// `--import-in-place <Distro> <FileName>`
///
/// wsl.exe accepts two arbitrary tokens (even option-looking ones such as
/// `--vhd`); with one or more than two tokens it prints top-level usage.
fn parse_import_in_place(args: &[String]) -> Result<Option<ImportInPlaceOptions>, ParseError> {
    if args.is_empty() {
        return Err(ParseError(
            "--import-in-place expects <DistributionName> <FileName>".into(),
        ));
    }
    if args.len() != 2 {
        return Ok(None);
    }
    Ok(Some(ImportInPlaceOptions {
        distro: args[0].clone(),
        file: args[1].clone(),
    }))
}

/// `--set-version <Distro> <Version>` (extra trailing tokens are ignored by
/// wsl.exe).
fn parse_set_version(args: &[String]) -> Result<SetVersionOptions, ParseError> {
    if args.len() < 2 || args[0].is_empty() || args[1].is_empty() {
        return Err(ParseError(
            "--set-version expects <DistributionName> <1|2>".into(),
        ));
    }
    Ok(SetVersionOptions {
        distro: args[0].clone(),
        version: parse_wsl_version(&args[1])?,
    })
}

/// `--manage <Distro> --set-sparse, -s <true|false> [--allow-unsafe] | --move <dir>
/// | --set-default-user <user> | --resize <size> | --compact`
fn parse_manage(args: &[String]) -> Result<ManageOptions, ParseError> {
    let mut distro: Option<String> = None;
    let mut sparse: Option<bool> = None;
    let mut allow_unsafe = false;
    let mut mv: Option<String> = None;
    let mut default_user: Option<String> = None;
    let mut resize: Option<u64> = None;
    let mut compact = false;
    let mut i = 0usize;
    while i < args.len() {
        let tok = args[i].as_str();
        if tok == "--set-sparse" || tok == "-s" {
            let value = take_value(args, &mut i, tok)?;
            sparse = Some(parse_bool(&value)?);
        } else if tok == "--allow-unsafe" {
            allow_unsafe = true;
            i += 1;
        } else if tok == "--move" || tok == "-m" {
            mv = Some(take_value(args, &mut i, tok)?);
        } else if tok == "--set-default-user" {
            default_user = Some(take_value(args, &mut i, tok)?);
        } else if tok == "--resize" || tok == "-r" {
            let value = take_value(args, &mut i, tok)?;
            resize = Some(parse_resize_size(&value)?);
        } else if tok == "--compact" {
            compact = true;
            i += 1;
        } else if is_option(tok) {
            return Err(ParseError(format!("Invalid command line option: {tok}")));
        } else if distro.is_none() {
            distro = Some(tok.to_string());
            i += 1;
        } else {
            return Err(ParseError(format!("Invalid command line option: {tok}")));
        }
    }
    let Some(distro) = distro else {
        return Err(ParseError(
            "--manage expects <DistributionName> [options]".into(),
        ));
    };
    let actions = usize::from(sparse.is_some())
        + usize::from(mv.is_some())
        + usize::from(default_user.is_some())
        + usize::from(resize.is_some())
        + usize::from(compact);
    if actions != 1 {
        return Err(ParseError(
            "--manage needs exactly one of --set-sparse, --move, --set-default-user, --resize, --compact".into(),
        ));
    }
    let action = if let Some(sparse) = sparse {
        ManageAction::SetSparse {
            sparse,
            allow_unsafe,
        }
    } else if let Some(path) = mv {
        ManageAction::Move(path)
    } else if let Some(user) = default_user {
        ManageAction::SetDefaultUser(user)
    } else if let Some(size) = resize {
        ManageAction::Resize(size)
    } else {
        ManageAction::Compact
    };
    Ok(ManageOptions { distro, action })
}

fn parse_resize_size(value: &str) -> Result<u64, ParseError> {
    match rwsl_core::size::parse_size(value) {
        Some(size) if size > 0 => Ok(size),
        _ => Err(ParseError(format!(
            "Invalid size '{value}' (expected e.g. 20GB)"
        ))),
    }
}

fn parse_partition(value: &str) -> Result<u32, ParseError> {
    value
        .parse::<u32>()
        .map_err(|_| ParseError(format!("Invalid partition '{value}' (expected a number)")))
}

/// `--mount <Disk> [--vhd] [--bare] [--name|-n <name>] [--type|-t <type>]
/// [--options|-o <options>] [--partition|-p <n>]`
///
/// `Ok(None)` when no disk was given (wsl.exe prints top-level usage).
fn parse_mount(args: &[String]) -> Result<Option<MountOptions>, ParseError> {
    let mut disk: Option<String> = None;
    let mut vhd = false;
    let mut bare = false;
    let mut partition = 0u32;
    let mut name: Option<String> = None;
    let mut fs_type: Option<String> = None;
    let mut options: Option<String> = None;
    let mut i = 0usize;
    while i < args.len() {
        let tok = args[i].as_str();
        match tok {
            "--vhd" => {
                vhd = true;
                i += 1;
            }
            "--bare" => {
                bare = true;
                i += 1;
            }
            "--name" | "-n" => name = Some(take_value(args, &mut i, tok)?),
            "--type" | "-t" => fs_type = Some(take_value(args, &mut i, tok)?),
            "--options" | "-o" => options = Some(take_value(args, &mut i, tok)?),
            "--partition" | "-p" => {
                let value = take_value(args, &mut i, tok)?;
                partition = parse_partition(&value)?;
            }
            _ => {
                if is_option(tok) {
                    return Err(ParseError(format!("Invalid command line option: {tok}")));
                } else if disk.is_none() {
                    disk = Some(tok.to_string());
                    i += 1;
                } else {
                    return Err(ParseError(format!("Invalid command line option: {tok}")));
                }
            }
        }
    }
    let Some(disk) = disk else {
        return Ok(None);
    };
    Ok(Some(MountOptions {
        disk,
        vhd,
        bare,
        partition,
        name,
        fs_type,
        options,
    }))
}

/// `--unmount [<Disk>]` — `wsl.exe` hands the whole remaining command line to
/// `DetachDisk`, so multiple tokens are joined with spaces as one path and
/// extra tokens are not rejected.
fn parse_unmount(args: &[String]) -> Result<UnmountOptions, ParseError> {
    let disk = if args.is_empty() {
        None
    } else {
        Some(args.join(" "))
    };
    Ok(UnmountOptions { disk })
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
    fn options_with_values_and_modifiers() {
        let o = p(&[
            "--distribution",
            "Ubuntu-24.04",
            "--user",
            "root",
            "--cd",
            "/tmp",
            "--shell-type",
            "login",
            "ls",
        ]);
        assert_eq!(o.distro.as_deref(), Some("Ubuntu-24.04"));
        assert_eq!(o.user.as_deref(), Some("root"));
        assert_eq!(o.cd.as_deref(), Some("/tmp"));
        assert_eq!(o.shell_type.as_deref(), Some("login"));
        assert_eq!(o.command, vec!["ls"]);
    }

    #[test]
    fn equals_forms_are_rejected_everywhere() {
        // wsl.exe's CommandLine.h parser only matches the exact option token
        // followed by a separate value; `--name=value` is never accepted.
        for args in [
            vec!["--distribution=Ubuntu-24.04", "ls"],
            vec!["--user=root", "ls"],
            vec!["--cd=/tmp", "ls"],
            vec!["--shell-type=login", "ls"],
            vec!["--set-default=Ubuntu"],
            vec!["--terminate=Ubuntu"],
            vec!["--unregister=Ubuntu"],
            vec!["--set-default-version=2"],
            vec!["--distribution-id={c5038509-52a8-4103-92b5-2009af74e2ba}"],
            vec!["--shutdown=--force"],
            vec!["--export", "Ubuntu", "u.tar", "--format=tar"],
            vec!["--import", "T", "D", "f", "--version=2"],
            vec!["--manage", "Ubuntu", "--set-sparse=true"],
            vec!["--manage", "Ubuntu", "--move=D:\\WSL\\New"],
            vec!["--manage", "Ubuntu", "--set-default-user=bob"],
            vec!["--manage", "Ubuntu", "--resize=40GB"],
            vec!["--mount", "d.vhd", "--name=x"],
            vec!["--mount", "d.vhd", "--type=xfs"],
            vec!["--mount", "d.vhd", "--options=ro"],
            vec!["--mount", "d.vhd", "--partition=1"],
        ] {
            let owned: Vec<String> = args.iter().map(|s| s.to_string()).collect();
            assert!(
                parse(&owned).is_err(),
                "should reject equals form: {args:?}"
            );
        }
    }

    #[test]
    fn list_modifiers() {
        let o = p(&["--list", "--verbose", "--running"]);
        assert!(o.list && o.list_verbose && o.list_running && !o.list_quiet);
        let o = p(&["-l", "-q"]);
        assert!(o.list && o.list_quiet);
        // Grouped short flags after --list (wsl.exe's ArgumentParser treats
        // every boolean short flag in a `-xyz` cluster as set).
        let o = p(&["-l", "-qv"]);
        assert!(o.list && o.list_quiet && o.list_verbose);
        let o = p(&["--list", "-qvo", "--running"]);
        assert!(o.list_quiet && o.list_verbose && o.list_online && o.list_running);
        // `-l`/`--list` is not accepted again inside the list sub-parser.
        assert!(parse(&["-l".into(), "-l".into()]).is_err());
        assert!(parse(&["--list".into(), "--list".into()]).is_err());
        assert!(parse(&["-l".into(), "-qx".into()]).is_err());
        assert!(parse(&["-l".into(), "-q-v".into()]).is_err());
    }

    #[test]
    fn list_online_flag_requires_list() {
        assert!(p(&["-l", "-o"]).list_online);
        assert!(p(&["--list", "--online"]).list_online);
        let o = p(&["-l", "-o", "-q", "--running"]);
        assert!(o.list_online && o.list_quiet && o.list_running);
        for (args, token) in [(vec!["-o"], "-o"), (vec!["--online"], "--online")] {
            let e = parse(&args.iter().map(|s| s.to_string()).collect::<Vec<_>>()).unwrap_err();
            assert_eq!(e.0, format!("Invalid command line option: {token}"));
        }
    }

    #[test]
    fn short_v_is_version_outside_list_mode() {
        let o = p(&["-v"]);
        assert!(o.version && !o.list_verbose);
        // -v before -l is the top-level --version alias and stops parsing.
        let o = p(&["-v", "-l"]);
        assert!(o.version && !o.list && !o.list_verbose);
        // -v after -l is --verbose for the list.
        let o = p(&["-l", "-v"]);
        assert!(o.list && o.list_verbose && !o.version);
        let o = p(&["--list", "--verbose"]);
        assert!(o.list && o.list_verbose);
        let o = p(&["-d", "Ubuntu-24.04", "-v"]);
        assert!(o.version);
        assert_eq!(o.distro.as_deref(), Some("Ubuntu-24.04"));
        // --verbose is only valid with --list, matching wsl.exe.
        assert!(parse(&["--verbose".into()]).is_err());
        assert!(parse(&["--verbose".into(), "-l".into()]).is_err());
    }

    #[test]
    fn list_modifiers_require_list_first() {
        for tok in [
            "--all",
            "--running",
            "-q",
            "--quiet",
            "--verbose",
            "-o",
            "--online",
        ] {
            let e = parse(&[tok.to_string()]).unwrap_err();
            assert_eq!(e.0, format!("Invalid command line option: {tok}"));
        }
        // Tokens that are not list modifiers are rejected after --list.
        for args in [
            vec!["-l", "--status"],
            vec!["--list", "--version"],
            vec!["-l", "Ubuntu"],
        ] {
            assert!(parse(&args.iter().map(|s| s.to_string()).collect::<Vec<_>>()).is_err());
        }
        // `wsl -l --` is accepted; the terminator cannot be followed by
        // more list arguments.
        let o = p(&["-l", "--"]);
        assert!(o.list && !o.list_quiet);
        let o = p(&["--list", "-q", "--"]);
        assert!(o.list && o.list_quiet);
        assert!(parse(&["-l".into(), "--".into(), "-q".into()]).is_err());
        assert!(parse(&["--list".into(), "--".into(), "--all".into()]).is_err());
        // Top-level options before --list stop parsing and ignore trailing --list.
        let o = p(&["--status", "-l"]);
        assert!(o.status && !o.list);
    }

    #[test]
    fn help_accepts_only_long_form_and_ignores_trailing_tokens() {
        assert!(p(&["--help"]).help);
        // Installed wsl.exe ignores any trailing tokens after --help.
        for args in [
            vec!["--help", "x"],
            vec!["--help", "--bad"],
            vec!["--help", "--"],
            vec!["--help", "--shutdown"],
        ] {
            let o = p(&args);
            assert!(o.help, "args: {args:?}");
            assert!(!o.shutdown);
        }
        // wsl.exe has no -h / -? help aliases; `/?` is not even an
        // option (it starts the Linux command), so it must not set help.
        for tok in ["-h", "-?"] {
            assert!(
                parse(&[tok.to_string()]).is_err(),
                "expected {tok} to be rejected"
            );
        }
        let o = p(&["/?"]);
        assert!(!o.help);
        assert_eq!(o.command, vec!["/?"]);
    }

    #[test]
    fn parent_console_parses_process_id() {
        let o = p(&["--parent-console", "1234", "-l", "-q"]);
        assert_eq!(o.parent_console, Some(1234));
        assert!(o.list && o.list_quiet);
        assert_eq!(
            p(&["--parent-console", "1", "--version"]).parent_console,
            Some(1)
        );
        // After --list, the list sub-parser rejects --parent-console.
        assert!(parse(&["-l".into(), "--parent-console".into(), "1".into()]).is_err());
        assert!(parse(&["--parent-console".into()]).is_err());
        assert!(parse(&["--parent-console".into(), "abc".into()]).is_err());
        assert!(parse(&["--parent-console".into(), "-1".into()]).is_err());
        assert!(parse(&["--parent-console=123".into()]).is_err());
    }

    #[test]
    fn final_value_verbs_ignore_trailing_arguments() {
        // Installed wsl.exe 3.0.1.0 takes the first value and ignores any
        // trailing tokens for these verbs (verified on the real binary).
        let o = p(&["-s", "Ubuntu"]);
        assert_eq!(o.set_default.as_deref(), Some("Ubuntu"));
        let o = p(&["--setdefault", "Ubuntu"]);
        assert_eq!(o.set_default.as_deref(), Some("Ubuntu"));
        assert_eq!(
            p(&["--set-default", "Ubuntu"]).set_default.as_deref(),
            Some("Ubuntu")
        );
        assert_eq!(p(&["-t", "Ubuntu"]).terminate.as_deref(), Some("Ubuntu"));
        assert_eq!(
            p(&["--unregister", "Ubuntu"]).unregister.as_deref(),
            Some("Ubuntu")
        );
        assert_eq!(
            p(&["--set-default-version", "2"])
                .set_default_version
                .as_deref(),
            Some("2")
        );

        for (args, _label) in [
            (vec!["-s", "Ubuntu", "extra"], "set_default"),
            (vec!["--setdefault", "Ubuntu", "extra"], "set_default"),
            (vec!["--set-default", "Ubuntu", "extra"], "set_default"),
            (vec!["-t", "Ubuntu", "extra"], "terminate"),
            (vec!["--terminate", "Ubuntu", "extra"], "terminate"),
            (vec!["--unregister", "Ubuntu", "extra"], "unregister"),
            (
                vec!["--set-default-version", "2", "extra"],
                "set_default_version",
            ),
            (
                vec!["--set-default-version", "2", "--force"],
                "set_default_version",
            ),
        ] {
            let o = p(&args);
            let got = match args[0] {
                "-s" | "--setdefault" | "--set-default" => o.set_default.as_deref(),
                "-t" | "--terminate" => o.terminate.as_deref(),
                "--unregister" => o.unregister.as_deref(),
                _ => o.set_default_version.as_deref(),
            };
            assert_eq!(
                got,
                Some(args[1]),
                "trailing args should be ignored: {args:?}"
            );
        }
    }

    #[test]
    fn version_parser_accepts_leading_decimal_prefix() {
        assert_eq!(parse_wsl_version("1").unwrap(), 1);
        assert_eq!(parse_wsl_version("2").unwrap(), 2);
        assert_eq!(parse_wsl_version("02").unwrap(), 2);
        assert_eq!(parse_wsl_version("2x").unwrap(), 2);
        for bad in ["", "0", "3", "0x2", "abc", "12x"] {
            assert!(parse_wsl_version(bad).is_err(), "expected {bad:?} to fail");
        }
        let o = p(&["--import", "D", "L", "f.tar", "--version", "02"]);
        assert_eq!(o.import.unwrap().version, 2);
        let o = p(&["--set-version", "D", "2x", "extra"]);
        let sv = o.set_version.unwrap();
        assert_eq!(sv.distro, "D");
        assert_eq!(sv.version, 2);
    }

    #[test]
    fn management_verbs() {
        assert_eq!(
            p(&["--terminate", "Ubuntu"]).terminate.as_deref(),
            Some("Ubuntu")
        );
        assert_eq!(p(&["-t", "Ubuntu"]).terminate.as_deref(), Some("Ubuntu"));
        assert_eq!(
            p(&["-s", "kali-linux"]).set_default.as_deref(),
            Some("kali-linux")
        );
        assert_eq!(
            p(&["--set-default-version", "2"])
                .set_default_version
                .as_deref(),
            Some("2")
        );
        assert_eq!(
            p(&["--unregister", "Ubuntu"]).unregister.as_deref(),
            Some("Ubuntu")
        );
        assert!(p(&["--shutdown"]).shutdown);
        assert!(p(&["--status"]).status);
        assert!(p(&["--version"]).version);
        assert!(p(&["--help"]).help);
    }

    #[test]
    fn distribution_selectors() {
        let o = p(&[
            "--distribution-id",
            "{c5038509-52a8-4103-92b5-2009af74e2ba}",
            "echo",
        ]);
        assert_eq!(
            o.distro_id.as_deref(),
            Some("{c5038509-52a8-4103-92b5-2009af74e2ba}")
        );
        assert!(o.distro.is_none());
        let o = p(&[
            "--distribution-id",
            "c5038509-52a8410392b52009af74e2ba",
            "-u",
            "root",
            "id",
        ]);
        assert_eq!(
            o.distro_id.as_deref(),
            Some("c5038509-52a8410392b52009af74e2ba")
        );
        assert_eq!(o.user.as_deref(), Some("root"));
        // A later --distribution-id overwrites -d, like wsl.exe.
        let o = p(&[
            "-d",
            "kali-linux",
            "--distribution-id",
            "{c5038509-52a8-4103-92b5-2009af74e2ba}",
            "ls",
        ]);
        assert_eq!(
            o.distro_id.as_deref(),
            Some("{c5038509-52a8-4103-92b5-2009af74e2ba}")
        );
        assert!(o.distro.is_none());
        // -d after any distribution selector is rejected ("already set").
        assert!(parse(&[
            "--distribution-id".into(),
            "{c5038509-52a8-4103-92b5-2009af74e2ba}".into(),
            "-d".into(),
            "kali-linux".into()
        ])
        .is_err());
        assert!(parse(&[
            "-d".into(),
            "Ubuntu".into(),
            "-d".into(),
            "kali-linux".into()
        ])
        .is_err());
        // --distribution-id=... is not accepted, matching wsl.exe.
        assert!(
            parse(&["--distribution-id={c5038509-52a8-4103-92b5-2009af74e2ba}".into()]).is_err()
        );
        assert!(parse(&["--distribution-id".into(), "not-a-guid".into()]).is_err());
        assert!(parse(&["--distribution-id".into()]).is_err());
    }

    #[test]
    fn system_flag_and_shutdown_force() {
        let o = p(&["--system", "-u", "root", "--", "id"]);
        assert!(o.system);
        assert_eq!(o.user.as_deref(), Some("root"));
        assert_eq!(o.command, vec!["id"]);
        let o = p(&["-d", "Ubuntu-24.04", "--system", "echo", "hi"]);
        assert!(o.system);
        assert_eq!(o.distro.as_deref(), Some("Ubuntu-24.04"));

        let o = p(&["--shutdown", "--force"]);
        assert!(o.shutdown && o.shutdown_force);
        let o = p(&["--shutdown", "--force", "--force"]);
        assert!(o.shutdown && o.shutdown_force);
        let o = p(&["--shutdown", "--"]);
        assert!(o.shutdown && !o.shutdown_force);
        let o = p(&["--shutdown", "--force", "--"]);
        assert!(o.shutdown && o.shutdown_force);
        // `--shutdown` only accepts `--force`; `--force` is not a top-level
        // option and any trailing token is rejected (matches wsl.exe).
        assert!(parse(&["--force".into(), "--shutdown".into()]).is_err());
        assert!(parse(&["--force".into()]).is_err());
        assert!(parse(&["--shutdown".into(), "x".into()]).is_err());
        assert!(parse(&["--shutdown".into(), "--".into(), "x".into()]).is_err());
        assert!(parse(&["--shutdown".into(), "--force".into(), "x".into()]).is_err());
        assert!(parse(&["--shutdown".into(), "-d".into(), "Ubuntu".into()]).is_err());
        assert!(parse(&["--shutdown".into(), "--help".into()]).is_err());
        assert!(parse(&["--shutdown=false".into()]).is_err());
    }

    #[test]
    fn status_and_version_ignore_trailing_arguments() {
        // Installed wsl.exe handles --status/--version/-v immediately and
        // never lets a later --help/--list override them.
        let o = p(&["--status", "--help"]);
        assert!(o.status && !o.help && !o.list);
        let o = p(&["--status", "--version"]);
        assert!(o.status && !o.version);
        let o = p(&["--version", "--help"]);
        assert!(o.version && !o.help);
        let o = p(&["-v", "--help"]);
        assert!(o.version && !o.help);
        let o = p(&["--version", "--status"]);
        assert!(o.version && !o.status);
    }

    #[test]
    fn import_in_place_parses_two_positionals() {
        let o = p(&["--import-in-place", "Test", "D:\\WSL\\ext4.vhdx"])
            .import_in_place
            .unwrap();
        assert_eq!(o.distro, "Test");
        assert_eq!(o.file, "D:\\WSL\\ext4.vhdx");
        assert!(parse(&["--import-in-place".into()]).is_err());
        // Wrong positional count prints top-level usage, matching wsl.exe.
        assert!(p(&["--import-in-place", "Test"]).help);
        assert!(p(&["--import-in-place", "--help"]).help);
        assert!(p(&["--import-in-place", "Test", "a.vhdx", "extra"]).help);
        // Two arbitrary tokens reach the service (even option-looking ones).
        let o = p(&["--import-in-place", "Test", "--vhd"])
            .import_in_place
            .unwrap();
        assert_eq!(o.distro, "Test");
        assert_eq!(o.file, "--vhd");
    }

    #[test]
    fn verb_audit_help_missing_and_trailing_arguments() {
        // Top-level `--help` still wins until a verb parser is entered.
        assert!(p(&["--help", "--export"]).help);

        // Missing required positionals print usage for these verbs.
        for args in [
            vec!["--export"],
            vec!["--export", "Distro"],
            vec!["--export", "--vhd", "--format", "tar"],
            vec!["--import-in-place", "Distro"],
            vec!["--import-in-place", "--help"],
            vec!["--import-in-place", "Distro", "file", "extra"],
            vec!["--mount"],
            vec!["--mount", "--vhd", "--bare"],
        ] {
            let o = p(&args);
            assert!(o.help, "expected usage for {args:?}");
            assert!(o.export.is_none() && o.import_in_place.is_none() && o.mount.is_none());
        }

        // Tokens that look like options after a verb are invalid options
        // (not top-level help).
        for args in [
            vec!["--export", "--help"],
            vec!["--import", "--help"],
            vec!["--mount", "--help"],
            vec!["--manage", "--help"],
        ] {
            let e = parse(&args.iter().map(|s| s.to_string()).collect::<Vec<_>>()).unwrap_err();
            assert_eq!(e.0, "Invalid command line option: --help", "{args:?}");
        }

        // Excess positionals are reported as invalid command line options.
        for (args, bad) in [
            (vec!["--export", "D", "f", "extra"], "extra"),
            (vec!["--import", "D", "L", "f", "extra"], "extra"),
            (vec!["--manage", "D", "--compact", "extra"], "extra"),
            (vec!["--mount", "d.vhdx", "extra"], "extra"),
        ] {
            let e = parse(&args.iter().map(|s| s.to_string()).collect::<Vec<_>>()).unwrap_err();
            assert_eq!(
                e.0,
                format!("Invalid command line option: {bad}"),
                "{args:?}"
            );
        }

        // `--import` missing arguments stays a parse error (wsl.exe likewise
        // reaches a Wsl/E_INVALIDARG failure rather than printing usage).
        for args in [
            vec!["--import"],
            vec!["--import", "D"],
            vec!["--import", "D", "L"],
        ] {
            assert!(parse(&args.iter().map(|s| s.to_string()).collect::<Vec<_>>()).is_err());
        }

        // `--unmount` accepts arbitrary trailing tokens as part of the disk
        // string, so `--help` is a disk name rather than a help request.
        assert!(p(&["--unmount", "--help"]).unmount.is_some());
        assert!(!p(&["--unmount", "--help"]).help);
    }

    #[test]
    fn unsupported_verbs_are_recognised() {
        assert_eq!(p(&["--install"]).unsupported.as_deref(), Some("--install"));
        assert_eq!(p(&["--update"]).unsupported.as_deref(), Some("--update"));
        assert_eq!(
            p(&["--uninstall"]).unsupported.as_deref(),
            Some("--uninstall")
        );
        assert_eq!(
            p(&["--web-download"]).unsupported.as_deref(),
            Some("--web-download")
        );
        // Install/update options and positionals are consumed so the user sees
        // the friendly unsupported message instead of an invalid-option error.
        for verb in [
            "--install",
            "--update",
            "--uninstall",
            "--web-download",
            "--no-distribution",
            "--no-launch",
            "--enable-wsl1",
            "--fixed-vhd",
        ] {
            let o = p(&[verb]);
            assert_eq!(o.unsupported.as_deref(), Some(verb));
            // Trailing arguments (including --help and other verbs) are owned
            // by the unsupported verb and never trigger option/help handling.
            let args = vec![verb, "--help", "extra", "--vhd"];
            let o = p(&args);
            assert_eq!(o.unsupported.as_deref(), Some(verb));
            assert!(!o.help && o.command.is_empty());
        }
        let o = p(&["--install", "Ubuntu", "--web-download", "--no-launch"]);
        assert_eq!(o.unsupported.as_deref(), Some("--install"));
        let o = p(&["--update", "--pre-release"]);
        assert_eq!(o.unsupported.as_deref(), Some("--update"));
        let o = p(&["--uninstall", "Ubuntu"]);
        assert_eq!(o.unsupported.as_deref(), Some("--uninstall"));
        assert!(p(&["--debug-shell"]).debug_shell);
    }

    #[test]
    fn debug_shell_ignores_trailing_arguments() {
        // wsl.exe runs the debug shell immediately and never parses what
        // follows, including unknown options and other verbs.
        for args in [
            vec!["--debug-shell", "x"],
            vec!["--debug-shell", "--bad"],
            vec!["--debug-shell", "-d", "Ubuntu-24.04"],
            vec!["--debug-shell", "--help"],
            vec!["-d", "Ubuntu-24.04", "--debug-shell"],
        ] {
            let o = p(&args);
            assert!(o.debug_shell, "args: {args:?}");
            assert!(!o.help && o.command.is_empty());
        }
        // Only the bare `--debug-shell` token is accepted, no `=value` form.
        assert!(parse(&["--debug-shell=1".into()]).is_err());
    }

    #[test]
    fn exec_requires_a_command_but_accepts_an_empty_one() {
        assert!(parse(&["-e".into()]).is_err());
        assert!(parse(&["--exec".into()]).is_err());
        assert!(parse(&["-d".into(), "Ubuntu".into(), "-e".into()]).is_err());
        let o = p(&["-e", ""]);
        assert!(o.distro.is_none());
        assert_eq!(o.command, vec![""]);
        let o = p(&["--exec", "", "arg"]);
        assert_eq!(o.command, vec!["", "arg"]);
    }

    #[test]
    fn shell_type_accepts_exactly_lowercase_none_standard_login() {
        assert_eq!(
            p(&["--shell-type", "standard", "echo", "hi"])
                .shell_type
                .as_deref(),
            Some("standard")
        );
        assert_eq!(
            p(&["--shell-type", "login", "ls"]).shell_type.as_deref(),
            Some("login")
        );
        assert!(parse(&["--shell-type=login".into(), "ls".into()]).is_err());
        assert_eq!(
            p(&["--shell-type", "none", "--", "echo", "hi"]).command,
            vec!["echo", "hi"]
        );
        for bad in ["bogus", "noprofile", "STANDARD", "Login", "None", ""] {
            assert!(
                parse(&["--shell-type".into(), bad.into(), "echo".into()]).is_err(),
                "expected {bad:?} to be rejected"
            );
        }
        // `none` without a command is Wsl/E_INVALIDARG in wsl.exe.
        assert!(parse(&["--shell-type".into(), "none".into()]).is_err());
        assert!(parse(&[
            "--shell-type".into(),
            "none".into(),
            "-d".into(),
            "Ubuntu".into()
        ])
        .is_err());
        assert!(parse(&["--shell-type".into(), "none".into(), "--".into()]).is_err());
        // `standard`/`login` without a command launch an interactive shell.
        assert!(p(&["--shell-type", "standard"]).command.is_empty());
        assert!(p(&["--shell-type", "login"]).command.is_empty());
    }

    #[test]
    fn mount_parses_disk_and_options() {
        let o = p(&["--mount", "D:\\disk.vhdx", "--vhd"]).mount.unwrap();
        assert_eq!(o.disk, "D:\\disk.vhdx");
        assert!(o.vhd && !o.bare);
        assert_eq!(o.partition, 0);
        assert_eq!((o.name, o.fs_type, o.options), (None, None, None));

        let o = p(&[
            "--mount",
            "\\\\.\\PhysicalDrive1",
            "--partition",
            "2",
            "--type",
            "ext4",
            "--options",
            "ro",
            "--name",
            "data",
        ])
        .mount
        .unwrap();
        assert_eq!(o.disk, "\\\\.\\PhysicalDrive1");
        assert!(!o.vhd);
        assert_eq!(o.partition, 2);
        assert_eq!(o.fs_type.as_deref(), Some("ext4"));
        assert_eq!(o.options.as_deref(), Some("ro"));
        assert_eq!(o.name.as_deref(), Some("data"));

        let o = p(&[
            "--mount",
            "--bare",
            "-p",
            "1",
            "--name",
            "my disk",
            "--type",
            "xfs",
            "--options",
            "noatime",
            "d.vhd",
            "--vhd",
        ])
        .mount
        .unwrap();
        assert!(o.bare && o.vhd);
        assert_eq!(o.partition, 1);
        assert_eq!(o.name.as_deref(), Some("my disk"));
        assert_eq!(o.fs_type.as_deref(), Some("xfs"));
        assert_eq!(o.options.as_deref(), Some("noatime"));
        assert_eq!(o.disk, "d.vhd");

        // Short aliases actually registered by WSL's Mount parser: -n, -t, -o, -p.
        // -b is defined in wsl.h but NOT added to the parser, so installed
        // wsl.exe rejects it as an invalid option.
        let o = p(&[
            "--mount", "d.vhd", "-n", "data", "-t", "ext4", "-o", "ro", "-p", "2",
        ])
        .mount
        .unwrap();
        assert!(!o.bare);
        assert_eq!(o.name.as_deref(), Some("data"));
        assert_eq!(o.fs_type.as_deref(), Some("ext4"));
        assert_eq!(o.options.as_deref(), Some("ro"));
        assert_eq!(o.partition, 2);
        assert!(parse(&["--mount".into(), "d.vhd".into(), "-b".into()]).is_err());

        // Missing disk prints top-level usage; excess positionals are invalid.
        assert!(p(&["--mount"]).help);
        assert!(p(&["--mount", "--vhd"]).help);
        let e = parse(&["--mount".into(), "d.vhd".into(), "extra".into()]).unwrap_err();
        assert_eq!(e.0, "Invalid command line option: extra");
        assert!(parse(&[
            "--mount".into(),
            "d.vhd".into(),
            "--partition".into(),
            "x".into()
        ])
        .is_err());
        assert!(parse(&["--mount".into(), "d.vhd".into(), "--bogus".into()]).is_err());
    }

    #[test]
    fn unmount_takes_optional_disk() {
        let o = p(&["--unmount"]).unmount.unwrap();
        assert_eq!(o.disk, None);
        let o = p(&["--unmount", "D:\\disk.vhdx"]).unmount.unwrap();
        assert_eq!(o.disk.as_deref(), Some("D:\\disk.vhdx"));
        // wsl.exe passes the whole remainder as the disk string.
        let o = p(&["--unmount", "a", "b"]).unmount.unwrap();
        assert_eq!(o.disk.as_deref(), Some("a b"));
        let o = p(&["--unmount", "--vhd"]).unmount.unwrap();
        assert_eq!(o.disk.as_deref(), Some("--vhd"));
    }

    #[test]
    fn export_parses_distro_file_and_format() {
        let o = p(&["--export", "Ubuntu", "D:\\u.tar"]).export.unwrap();
        assert_eq!(o.distro, "Ubuntu");
        assert_eq!(o.file, "D:\\u.tar");
        assert_eq!(o.flags, 0);

        let o = p(&["--export", "Ubuntu", "-", "--format", "tar.gz"])
            .export
            .unwrap();
        assert_eq!(o.file, "-");
        assert_eq!(o.flags, EXPORT_FLAG_GZIP);

        let o = p(&["--export", "Ubuntu", "u.tar", "--vhd"]).export.unwrap();
        assert_eq!(o.flags, EXPORT_FLAG_VHD);

        let o = p(&["--export", "Ubuntu", "u.vhdx", "--format", "vhd"])
            .export
            .unwrap();
        assert_eq!(o.flags, EXPORT_FLAG_VHD);

        let o = p(&["--export", "--format", "tar.xz", "Ubuntu", "u.tar.xz"])
            .export
            .unwrap();
        assert_eq!(o.flags, EXPORT_FLAG_XZIP);
        assert!(parse(&[
            "--export".into(),
            "--format=tar.xz".into(),
            "Ubuntu".into(),
            "u.tar.xz".into()
        ])
        .is_err());
        assert_eq!(
            p(&["--export", "Ubuntu", "u.tar", "--format", "tar"])
                .export
                .unwrap()
                .flags,
            0
        );
        // Format names are case-sensitive in wsl.exe (`--format TAR` fails).
        for bad in ["TAR", "Tar.gz", "VHD"] {
            assert!(
                parse(&[
                    "--export".into(),
                    "Ubuntu".into(),
                    "u.tar".into(),
                    "--format".into(),
                    bad.into()
                ])
                .is_err(),
                "expected --format {bad} to be rejected"
            );
        }
    }

    #[test]
    fn export_rejects_conflicting_formats_and_bad_args() {
        assert!(parse(&[
            "--export".into(),
            "Ubuntu".into(),
            "u.tar".into(),
            "--vhd".into(),
            "--format".into(),
            "tar.gz".into()
        ])
        .is_err());
        // A single positional (or only options) prints top-level usage in
        // wsl.exe, while an excess positional is an invalid option.
        assert!(p(&["--export"]).help);
        assert!(p(&["--export", "Ubuntu"]).help);
        assert!(p(&["--export", "--format", "tar"]).help);
        let e = parse(&[
            "--export".into(),
            "Ubuntu".into(),
            "u.tar".into(),
            "extra".into(),
        ])
        .unwrap_err();
        assert_eq!(e.0, "Invalid command line option: extra");
        assert!(parse(&[
            "--export".into(),
            "Ubuntu".into(),
            "u.tar".into(),
            "--format".into(),
            "zip".into()
        ])
        .is_err());
        assert!(parse(&[
            "--export".into(),
            "Ubuntu".into(),
            "u.tar".into(),
            "--frobnicate".into()
        ])
        .is_err());
    }

    #[test]
    fn import_parses_and_defaults_to_no_oobe() {
        let o = p(&["--import", "Test", "D:\\WSL\\Test", "D:\\t.tar"])
            .import
            .unwrap();
        assert_eq!(o.distro, "Test");
        assert_eq!(o.location, "D:\\WSL\\Test");
        assert_eq!(o.file, "D:\\t.tar");
        assert_eq!(o.version, 0);
        assert_eq!(o.flags, IMPORT_FLAG_NO_OOBE);

        let o = p(&[
            "--import",
            "Test",
            "D:\\WSL\\Test",
            "-",
            "--version",
            "2",
            "--vhd",
        ])
        .import
        .unwrap();
        assert_eq!(o.file, "-");
        assert_eq!(o.version, 2);
        assert_eq!(o.flags, IMPORT_FLAG_NO_OOBE | IMPORT_FLAG_VHD);

        assert!(parse(&["--import".into(), "Test".into(), "D:\\x".into()]).is_err());
        assert!(parse(&[
            "--import".into(),
            "Test".into(),
            "D:\\x".into(),
            "a.tar".into(),
            "--version".into(),
            "3".into()
        ])
        .is_err());
    }

    #[test]
    fn set_version_parses_two_positionals() {
        let o = p(&["--set-version", "Ubuntu", "2"]).set_version.unwrap();
        assert_eq!(o.distro, "Ubuntu");
        assert_eq!(o.version, 2);
        assert!(parse(&["--set-version".into(), "Ubuntu".into(), "3".into()]).is_err());
        assert!(parse(&["--set-version".into(), "Ubuntu".into()]).is_err());
    }

    #[test]
    fn manage_parses_each_action() {
        let o = p(&["--manage", "Ubuntu", "--set-sparse", "true"])
            .manage
            .unwrap();
        assert_eq!(o.distro, "Ubuntu");
        assert_eq!(
            o.action,
            ManageAction::SetSparse {
                sparse: true,
                allow_unsafe: false
            }
        );

        let o = p(&[
            "--manage",
            "Ubuntu",
            "--set-sparse",
            "false",
            "--allow-unsafe",
        ])
        .manage
        .unwrap();
        assert_eq!(
            o.action,
            ManageAction::SetSparse {
                sparse: false,
                allow_unsafe: true
            }
        );

        // `wsl.exe --help` documents `--set-sparse, -s <true|false>`.
        let o = p(&["--manage", "Ubuntu", "-s", "true"]).manage.unwrap();
        assert_eq!(
            o.action,
            ManageAction::SetSparse {
                sparse: true,
                allow_unsafe: false
            }
        );
        let o = p(&["--manage", "Ubuntu", "--allow-unsafe", "-s", "false"])
            .manage
            .unwrap();
        assert_eq!(
            o.action,
            ManageAction::SetSparse {
                sparse: false,
                allow_unsafe: true
            }
        );

        assert_eq!(
            p(&["--manage", "Ubuntu", "--move", "D:\\WSL\\New"])
                .manage
                .unwrap()
                .action,
            ManageAction::Move("D:\\WSL\\New".into())
        );
        // Short aliases from WSL's wsl.h: -m (--move), -r (--resize).
        assert_eq!(
            p(&["--manage", "Ubuntu", "-m", "D:\\WSL\\New"])
                .manage
                .unwrap()
                .action,
            ManageAction::Move("D:\\WSL\\New".into())
        );
        assert_eq!(
            p(&["--manage", "Ubuntu", "-r", "40GB"])
                .manage
                .unwrap()
                .action,
            ManageAction::Resize(40 << 30)
        );
        assert_eq!(
            p(&["--manage", "Ubuntu", "--set-default-user", "bob"])
                .manage
                .unwrap()
                .action,
            ManageAction::SetDefaultUser("bob".into())
        );
        assert_eq!(
            p(&["--manage", "Ubuntu", "--resize", "40GB"])
                .manage
                .unwrap()
                .action,
            ManageAction::Resize(40 << 30)
        );
        assert_eq!(
            p(&["--manage", "Ubuntu", "--compact"])
                .manage
                .unwrap()
                .action,
            ManageAction::Compact
        );
    }

    #[test]
    fn manage_rejects_bad_combinations() {
        assert!(parse(&["--manage".into(), "Ubuntu".into()]).is_err());
        assert!(parse(&[
            "--manage".into(),
            "Ubuntu".into(),
            "--compact".into(),
            "--resize".into(),
            "10GB".into()
        ])
        .is_err());
        assert!(parse(&[
            "--manage".into(),
            "Ubuntu".into(),
            "--set-sparse".into(),
            "maybe".into()
        ])
        .is_err());
        assert!(parse(&["--manage".into(), "--compact".into()]).is_err());
    }

    #[test]
    fn missing_value_is_an_error() {
        assert!(parse(&["-d".to_string()]).is_err());
        assert!(parse(&["--cd".to_string()]).is_err());
        assert!(parse(&["--user".to_string()]).is_err());
    }

    #[test]
    fn empty_option_values_are_accepted_like_wsl() {
        // Empty argv tokens are valid values; semantic validation happens later.
        assert_eq!(p(&["-d", ""]).distro.as_deref(), Some(""));
        assert_eq!(p(&["-u", ""]).user.as_deref(), Some(""));
        assert_eq!(p(&["--cd", ""]).cd.as_deref(), Some(""));
        assert_eq!(p(&["--set-default", ""]).set_default.as_deref(), Some(""));
        assert_eq!(p(&["--unregister", ""]).unregister.as_deref(), Some(""));
        assert_eq!(p(&["--terminate", ""]).terminate.as_deref(), Some(""));
        let e = p(&["--export", "", "out.tar"]).export.unwrap();
        assert_eq!(e.distro, "");
        // Parsers that validate their own value still reject empty.
        assert!(parse(&["--shell-type".into(), "".into(), "echo".into()]).is_err());
        assert!(parse(&["--distribution-id".into(), "".into(), "id".into()]).is_err());
    }

    #[test]
    fn unknown_option_is_an_error() {
        let e = parse(&["--frobnicate".to_string()]).unwrap_err();
        assert!(
            e.0.contains("Invalid command line option: --frobnicate"),
            "{e}"
        );
    }
}
