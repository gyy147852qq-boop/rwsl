//! Command implementations for `rwsl` (Windows only).

use rwsl_core::distro::DistroState;
use rwsl_core::wslpath::{translate, PathContext, PathMode};
use rwsl_service::registry;
use rwsl_service::strings::{current_directory, ui_language_is_chinese};
use rwsl_service::{launch, LaunchRequest, UserSession};

use crate::cli;

const RSWL_VERSION: &str = env!("CARGO_PKG_VERSION");

fn tr(english: &'static str, chinese: &'static str) -> &'static str {
    if ui_language_is_chinese() {
        chinese
    } else {
        english
    }
}

/// Runs the parsed command line and returns the process exit code.
pub fn run(args: &[String]) -> i32 {
    let opts = match cli::parse(args) {
        Ok(o) => o,
        Err(e) => {
            eprintln!("rwsl: {e}");
            return 1;
        }
    };
    match dispatch(&opts) {
        Ok(code) => code,
        Err(message) => {
            eprintln!("rwsl: {message}");
            1
        }
    }
}

fn dispatch(o: &cli::Options) -> Result<i32, String> {
    if o.help {
        print_help();
        return Ok(0);
    }
    if let Some(verb) = &o.unsupported {
        return Err(format!(
            "'{verb}' is not implemented in rwsl {RSWL_VERSION} yet — use the system wsl.exe for this operation"
        ));
    }
    if o.version {
        return cmd_version();
    }
    if o.status {
        return cmd_status();
    }
    if o.list {
        return cmd_list(o);
    }
    if let Some(name) = &o.set_default {
        return cmd_set_default(name);
    }
    if let Some(v) = &o.set_default_version {
        return cmd_set_default_version(v);
    }
    if let Some(name) = &o.terminate {
        return cmd_terminate(name);
    }
    if o.shutdown {
        return cmd_shutdown();
    }
    if let Some(name) = &o.unregister {
        return cmd_unregister(name);
    }
    cmd_run(o)
}

fn connect() -> Result<UserSession, String> {
    UserSession::connect().map_err(|e| e.to_string())
}

// ---------------------------------------------------------------------------
// --list
// ---------------------------------------------------------------------------

fn cmd_list(o: &cli::Options) -> Result<i32, String> {
    if o.list_quiet && o.list_verbose {
        // wsl.exe prints its usage and exits with -1 for this combination.
        print_help();
        return Ok(-1);
    }
    if o.list_all && o.list_running {
        return Err("'--all' cannot be combined with '--running'".into());
    }

    let session = connect()?;
    let mut distros = session.enumerate_distributions().map_err(|e| e.to_string())?;
    // The default distribution is listed first, like wsl.exe does.
    distros.sort_by_key(|d| if d.is_default() { 0 } else { 1 });

    if o.list_running {
        distros.retain(|d| d.state == DistroState::Running);
        if distros.is_empty() {
            if o.list_quiet {
                return Ok(0);
            }
            println!("{}", tr("There are no running distributions.", "没有正在运行的发行版。"));
            return Ok(0);
        }
    }

    if o.list_quiet {
        for d in &distros {
            println!("{}", d.name);
        }
        return Ok(0);
    }

    if o.list_verbose && distros.is_empty() {
        return Err(tr("There are no installed distributions.", "没有已安装的发行版。").to_string());
    }

    if o.list_verbose {
        // Column layout mirrors wsl.exe: marker + space + name padded to
        // max(name length, 4) + 4, then state padded to 16, then version.
        // State labels are always English, even on Chinese systems.
        let max_name = distros.iter().map(|d| d.name.chars().count()).max().unwrap_or(0).max("NAME".len());
        let width = max_name + 4;
        println!("  {:<width$}{:<16}VERSION", "NAME", "STATE");
        for d in &distros {
            let marker = if d.is_default() { "*" } else { " " };
            println!("{} {:<width$}{:<16}{}", marker, d.name, d.state.label(), d.version);
        }
        return Ok(0);
    }

    // Default list (`-l`, `-l --all`, `-l --running`): a title line followed
    // by one name per line; the default distribution gets a suffix.
    if distros.is_empty() {
        return Err(tr("There are no installed distributions.", "没有已安装的发行版。").to_string());
    }
    println!(
        "{}",
        tr("Windows Subsystem for Linux Distributions:", "适用于 Linux 的 Windows 子系统分发:")
    );
    for d in &distros {
        if d.is_default() {
            println!("{} {}", d.name, tr("(Default)", "(默认值)"));
        } else {
            println!("{}", d.name);
        }
    }
    Ok(0)
}

// ---------------------------------------------------------------------------
// --status / --version
// ---------------------------------------------------------------------------

fn cmd_status() -> Result<i32, String> {
    let session = connect()?;
    let default_name = session
        .get_default_distribution()
        .ok()
        .and_then(|guid| session.get_distribution_configuration(Some(&guid)).ok())
        .map(|cfg| cfg.name)
        .filter(|n| !n.is_empty());

    match default_name {
        Some(name) => println!("{}: {name}", tr("Default Distribution", "默认分发")),
        None => println!(
            "{}",
            tr(
                "Windows Subsystem for Linux has no installed distributions.",
                "Windows Subsystem for Linux 没有已安装的分发。"
            )
        ),
    }
    if let Some(version) = registry::read_root().and_then(|r| r.default_version) {
        println!("{}: {version}", tr("Default Version", "默认版本"));
    }
    Ok(0)
}

fn cmd_version() -> Result<i32, String> {
    println!("rwsl {RSWL_VERSION}");
    if let Some(msi) = registry::msi_info() {
        if let Some(v) = msi.version {
            println!("{}: {v}", tr("WSL version", "WSL 版本"));
        }
        if let Some(kernel) = msi
            .install_location
            .map(|loc| format!("{}\\tools\\kernel", loc.trim_end_matches('\\')))
            .and_then(|p| registry::file_version(&p))
        {
            println!("{}: {kernel}", tr("Kernel version", "内核版本"));
        }
    }
    if let Some(v) = registry::windows_version() {
        if let Some(build) = v.build {
            println!("{}: 10.0.{}.{}", tr("Windows version", "Windows 版本"), build, v.ubr.unwrap_or(0));
        }
    }
    Ok(0)
}

// ---------------------------------------------------------------------------
// Management verbs
// ---------------------------------------------------------------------------

fn cmd_set_default(name: &str) -> Result<i32, String> {
    let session = connect()?;
    let guid = session.get_distribution_id(name).map_err(|e| e.to_string())?;
    session.set_default_distribution(&guid).map_err(|e| e.to_string())?;
    println!("{}", tr("Operation succeeded.", "操作成功完成。"));
    Ok(0)
}

fn cmd_set_default_version(value: &str) -> Result<i32, String> {
    let version: u32 = match value {
        "1" => 1,
        "2" => 2,
        other => return Err(format!("--set-default-version: invalid version '{other}' (expected 1 or 2)")),
    };
    registry::write_default_version(version).map_err(|e| e.to_string())?;
    println!("{}", tr("Operation succeeded.", "操作成功完成。"));
    Ok(0)
}

fn cmd_terminate(name: &str) -> Result<i32, String> {
    let session = connect()?;
    let guid = session.get_distribution_id(name).map_err(|e| e.to_string())?;
    session.terminate_distribution(&guid).map_err(|e| e.to_string())?;
    println!("{}", tr("Operation succeeded.", "操作成功完成。"));
    Ok(0)
}

fn cmd_shutdown() -> Result<i32, String> {
    let session = connect()?;
    session.shutdown(false).map_err(|e| e.to_string())?;
    Ok(0)
}

fn cmd_unregister(name: &str) -> Result<i32, String> {
    let session = connect()?;
    let guid = session.get_distribution_id(name).map_err(|e| e.to_string())?;
    session.unregister_distribution(&guid).map_err(|e| e.to_string())?;
    println!("{}", tr("Operation succeeded.", "操作成功完成。"));
    Ok(0)
}

// ---------------------------------------------------------------------------
// Running a command (the default verb)
// ---------------------------------------------------------------------------

fn cmd_run(o: &cli::Options) -> Result<i32, String> {
    let session = connect()?;
    let distro = match &o.distro {
        Some(name) => Some(session.get_distribution_id(name).map_err(|e| e.to_string())?),
        None => None,
    };

    let linux_cwd = match &o.cd {
        Some(cd) => Some(resolve_cd(cd, &session)?),
        None => None,
    };

    let (filename, args, shell_login) = build_command(o)?;
    let request = LaunchRequest {
        distro,
        filename,
        args,
        user: o.user.clone(),
        linux_cwd,
        shell_login,
    };
    launch(&request).map_err(|e| e.to_string())
}

/// Turns `--cd <dir>` into what `CreateLxProcess` expects: a Linux path
/// (`/…` or `~`) or a Windows path that the guest translates at start-up.
fn resolve_cd(cd: &str, session: &UserSession) -> Result<String, String> {
    if cd.starts_with('~') || cd.starts_with('/') {
        return Ok(cd.to_string());
    }
    let is_windows_path = (cd.len() >= 2 && cd.as_bytes()[1] == b':') || cd.starts_with("\\\\");
    if is_windows_path {
        let distro_name = session
            .get_default_distribution()
            .ok()
            .and_then(|g| session.get_distribution_configuration(Some(&g)).ok())
            .map(|c| c.name)
            .unwrap_or_default();
        let ctx = PathContext::new(distro_name, current_directory());
        // `absolute = true`: relative Windows fragments (e.g. `--cd sub`) are
        // resolved against the Windows current directory.
        return translate(cd, PathMode::ToUnix, true, &ctx).map_err(|e| e.to_string());
    }
    Err(format!("--cd: '{cd}' is neither a Linux path (starting with '/' or '~') nor a Windows path"))
}

/// Decides what to send: the user's default shell (`None`), the command run
/// through the shell (`--shell-type login|standard|noprofile`), or the argv
/// executed directly.
fn build_command(o: &cli::Options) -> Result<(Option<String>, Vec<String>, bool), String> {
    let shell_type = o.shell_type.as_deref().unwrap_or("none").to_ascii_lowercase();
    let (use_shell, shell_login) = match shell_type.as_str() {
        "none" => (false, false),
        "login" => (true, true),
        "standard" | "noprofile" => (true, false),
        other => {
            return Err(format!(
                "--shell-type: invalid value '{other}' (expected none, standard, login or noprofile)"
            ))
        }
    };

    if o.command.is_empty() {
        // Interactive session in the user's default shell. Like wsl.exe, the
        // default interactive shell is a login shell; an explicit
        // `--shell-type standard|noprofile` keeps it non-login.
        return Ok((None, Vec::new(), shell_login || shell_type == "none"));
    }

    if use_shell {
        // Hand the whole command line to the default shell as one argument.
        return Ok((None, vec![o.command.join(" ")], shell_login));
    }

    Ok((Some(o.command[0].clone()), o.command.clone(), shell_login))
}

fn print_help() {
    let zh = ui_language_is_chinese();
    let text = if zh {
        "\
用法: rwsl [选项] [命令]

默认行为: 在默认发行版中启动交互式 Linux 外壳，或运行指定的命令。

选项:
  -d, --distribution <名称>   在指定发行版中运行
  -u, --user <用户>           以指定用户身份运行
      --cd <目录>             设置工作目录（Windows 路径或 Linux 路径）
  -e, --exec <命令...>        直接执行其后的命令行（不经过默认外壳）
      --shell-type <类型>     外壳类型: none | standard | login | noprofile
  -s, --set-default <名称>    将发行版设为默认
  -t, --terminate <名称>      终止指定发行版
      --shutdown              关闭所有正在运行的发行版（相当于关闭 WSL 虚拟机）
  -l, --list                  列出已安装的发行版
      --all                   列出全部发行版（配合 --list）
      --running               只列出正在运行的发行版（配合 --list）
  -q, --quiet                 只显示名称（配合 --list）
  -v, --verbose               显示详细信息（配合 --list）
      --status                显示默认发行版与默认版本
      --version               显示版本信息
      --set-default-version <1|2>  设置新发行版使用的默认 WSL 版本
      --unregister <名称>     注销（删除）发行版
  -h, --help                  显示此帮助

示例:
  rwsl -d Ubuntu-24.04 -- uname -a
  rwsl -d Ubuntu-24.04 -u root -e ls -la /root
  rwsl -d Ubuntu-24.04 --cd /tmp -- ls
  rwsl -l -v"
    } else {
        "\
Usage: rwsl [options] [command]

Default behaviour: start an interactive Linux shell in the default distribution,
or run the given command.

Options:
  -d, --distribution <name>   run in the given distribution
  -u, --user <name>           run as the given user
      --cd <dir>              working directory (Windows or Linux path)
  -e, --exec <command...>     execute the following command line directly
      --shell-type <type>     shell type: none | standard | login | noprofile
  -s, --set-default <name>    set the default distribution
  -t, --terminate <name>      terminate the distribution
      --shutdown              shut down all running distributions (the WSL VM)
  -l, --list                  list installed distributions
      --all                   list all distributions (with --list)
      --running               list running distributions only (with --list)
  -q, --quiet                 show names only (with --list)
  -v, --verbose               verbose output (with --list)
      --status                show the default distribution and version
      --version               show version information
      --set-default-version <1|2>  default WSL version for new distributions
      --unregister <name>     unregister (delete) the distribution
  -h, --help                  show this help

Examples:
  rwsl -d Ubuntu-24.04 -- uname -a
  rwsl -d Ubuntu-24.04 -u root -e ls -la /root
  rwsl -d Ubuntu-24.04 --cd /tmp -- ls
  rwsl -l -v"
    };
    println!("{text}");
}
