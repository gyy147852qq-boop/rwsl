//! Command implementations for `rwsl` (Windows only).

use std::process::Command;

use rwsl_core::distro::DistroState;
use rwsl_core::guid::Guid;
use rwsl_core::wslpath::{translate, PathContext, PathMode};
use rwsl_service::registry;
use rwsl_service::strings::{current_directory, ui_language_is_chinese};
use rwsl_service::{debug_shell, launch, online, transfer, version, LaunchRequest, UserSession};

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
    if let Some(pid) = o.parent_console {
        // Hidden wsl.exe option: detach from our current console and attach
        // to the specified parent process's console before doing any work.
        unsafe {
            rwsl_service::win32::FreeConsole();
            if rwsl_service::win32::AttachConsole(pid) == 0 {
                return Err(format!(
                    "AttachConsole({pid}) failed: {}",
                    std::io::Error::last_os_error()
                ));
            }
        }
    }
    if o.help {
        print_help();
        // Installed wsl.exe exits with -1 after printing usage.
        return Ok(-1);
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
    if o.debug_shell {
        return debug_shell::run();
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
        return cmd_shutdown(o.shutdown_force);
    }
    if let Some(name) = &o.unregister {
        return cmd_unregister(name);
    }
    if let Some(export) = &o.export {
        return cmd_export(export);
    }
    if let Some(import) = &o.import {
        return cmd_import(import);
    }
    if let Some(import) = &o.import_in_place {
        return cmd_import_in_place(import);
    }
    if let Some(set_version) = &o.set_version {
        return cmd_set_version(set_version);
    }
    if let Some(manage) = &o.manage {
        return cmd_manage(manage);
    }
    if let Some(mount) = &o.mount {
        return cmd_mount(mount);
    }
    if let Some(unmount) = &o.unmount {
        return cmd_unmount(unmount);
    }
    cmd_run(o)
}

fn connect() -> Result<UserSession, String> {
    UserSession::connect().map_err(|e| e.to_string())
}

// ---------------------------------------------------------------------------
// --list
// ---------------------------------------------------------------------------

fn running_filter_active(o: &cli::Options) -> bool {
    // Installed wsl.exe (3.0.1) ignores --running when the verbose table is
    // requested: `wsl -l --running -v` still lists stopped distributions.
    o.list_running && !o.list_verbose
}

fn cmd_list(o: &cli::Options) -> Result<i32, String> {
    if o.list_quiet && o.list_verbose {
        // wsl.exe prints its usage and exits with -1 for this combination.
        print_help();
        return Ok(-1);
    }
    if o.list_online {
        // The installed wsl.exe (3.0.1) likewise rejects --online together
        // with --verbose or --all by printing its usage and exiting with -1.
        // --quiet and --running are ignored for the online list.
        if o.list_verbose || o.list_all {
            print_help();
            return Ok(-1);
        }
        let entries = online::online_distributions(false)?;
        println!(
            "{}",
            tr(
                "The following is a list of valid distributions that can be installed.\nInstall using 'wsl.exe --install <Distro>'.",
                "以下是可安装的有效分发的列表。\n使用“wsl.exe --install <Distro>”安装。"
            )
        );
        // Column layout mirrors wsl.exe: NAME padded to max(len(name), 4) + 4.
        let max_name = entries
            .iter()
            .map(|e| e.name.chars().count())
            .max()
            .unwrap_or(0)
            .max("NAME".len());
        let width = max_name + 4;
        println!();
        println!("{:<width$}FRIENDLY NAME", "NAME");
        for e in &entries {
            println!("{:<width$}{}", e.name, e.friendly_name);
        }
        return Ok(0);
    }
    if o.list_all && o.list_running {
        return Err("'--all' cannot be combined with '--running'".into());
    }

    let session = connect()?;
    let mut distros = session
        .enumerate_distributions()
        .map_err(|e| e.to_string())?;
    // The default distribution is listed first, like wsl.exe does.
    distros.sort_by_key(|d| if d.is_default() { 0 } else { 1 });

    if running_filter_active(o) {
        distros.retain(|d| d.state == DistroState::Running);
        if distros.is_empty() {
            if o.list_quiet {
                return Ok(0);
            }
            println!(
                "{}",
                tr(
                    "There are no running distributions.",
                    "没有正在运行的发行版。"
                )
            );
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
        return Err(tr(
            "There are no installed distributions.",
            "没有已安装的发行版。",
        )
        .to_string());
    }

    if o.list_verbose {
        // Column layout mirrors wsl.exe: marker + space + name padded to
        // max(name length, 4) + 4, then state padded to 16, then version.
        // State labels are always English, even on Chinese systems.
        let max_name = distros
            .iter()
            .map(|d| d.name.chars().count())
            .max()
            .unwrap_or(0)
            .max("NAME".len());
        let width = max_name + 4;
        println!("  {:<width$}{:<16}VERSION", "NAME", "STATE");
        for d in &distros {
            let marker = if d.is_default() { "*" } else { " " };
            println!(
                "{} {:<width$}{:<16}{}",
                marker,
                d.name,
                d.state.label(),
                d.version
            );
        }
        return Ok(0);
    }

    // Default list (`-l`, `-l --all`, `-l --running`): a title line followed
    // by one name per line; the default distribution gets a suffix.
    if distros.is_empty() {
        return Err(tr(
            "There are no installed distributions.",
            "没有已安装的发行版。",
        )
        .to_string());
    }
    println!(
        "{}",
        tr(
            "Windows Subsystem for Linux Distributions:",
            "适用于 Linux 的 Windows 子系统分发:"
        )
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
    let versions = version::wsl_versions();
    if let Some(v) = versions.wsl {
        println!("{}: {v}", tr("WSL version", "WSL 版本"));
    }
    if let Some(v) = versions.kernel {
        println!("{}: {v}", tr("Kernel version", "内核版本"));
    }
    if let Some(v) = versions.wslg {
        println!("{}: {v}", tr("WSLg version", "WSLg 版本"));
    }
    if let Some(v) = versions.msrdc {
        println!("{}: {v}", tr("MSRDC version", "MSRDC 版本"));
    }
    if let Some(v) = versions.direct3d {
        println!("{}: {v}", tr("Direct3D version", "Direct3D 版本"));
    }
    if let Some(v) = versions.dxcore {
        println!("{}: {v}", tr("DXCore version", "DXCore 版本"));
    }
    if let Some(v) = registry::windows_version() {
        if let Some(build) = v.build {
            println!(
                "{}: 10.0.{}.{}",
                tr("Windows version", "Windows 版本"),
                build,
                v.ubr.unwrap_or(0)
            );
        }
    }
    Ok(0)
}

// ---------------------------------------------------------------------------
// Management verbs
// ---------------------------------------------------------------------------

fn cmd_set_default(name: &str) -> Result<i32, String> {
    let session = connect()?;
    let guid = session
        .get_distribution_id(name)
        .map_err(|e| e.to_string())?;
    session
        .set_default_distribution(&guid)
        .map_err(|e| e.to_string())?;
    println!("{}", tr("Operation succeeded.", "操作成功完成。"));
    Ok(0)
}

fn cmd_set_default_version(value: &str) -> Result<i32, String> {
    let version: u32 = cli::parse_wsl_version(value).map_err(|_| {
        format!("--set-default-version: invalid version '{value}' (expected 1 or 2)")
    })?;
    registry::write_default_version(version).map_err(|e| e.to_string())?;
    println!("{}", tr("Operation succeeded.", "操作成功完成。"));
    Ok(0)
}

fn cmd_terminate(name: &str) -> Result<i32, String> {
    let session = connect()?;
    let guid = session
        .get_distribution_id(name)
        .map_err(|e| e.to_string())?;
    session
        .terminate_distribution(&guid)
        .map_err(|e| e.to_string())?;
    println!("{}", tr("Operation succeeded.", "操作成功完成。"));
    Ok(0)
}

fn cmd_shutdown(force: bool) -> Result<i32, String> {
    let session = connect()?;
    session.shutdown(force).map_err(|e| e.to_string())?;
    Ok(0)
}

fn cmd_unregister(name: &str) -> Result<i32, String> {
    let session = connect()?;
    let guid = session
        .get_distribution_id(name)
        .map_err(|e| e.to_string())?;
    session
        .unregister_distribution(&guid)
        .map_err(|e| e.to_string())?;
    println!("{}", tr("Operation succeeded.", "操作成功完成。"));
    Ok(0)
}

// ---------------------------------------------------------------------------
// --export / --import / --set-version / --manage
// ---------------------------------------------------------------------------

fn cmd_export(o: &cli::ExportOptions) -> Result<i32, String> {
    let session = connect()?;
    transfer::export(&session, &o.distro, &o.file, o.flags).map_err(|e| e.to_string())?;
    if o.file != "-" {
        println!("{}", tr("Operation succeeded.", "操作成功完成。"));
    }
    Ok(0)
}

fn cmd_import(o: &cli::ImportOptions) -> Result<i32, String> {
    let session = connect()?;
    transfer::import(
        &session,
        &o.distro,
        &o.location,
        &o.file,
        o.version,
        o.flags,
    )
    .map_err(|e| e.to_string())?;
    println!("{}", tr("Operation succeeded.", "操作成功完成。"));
    Ok(0)
}

/// `--import-in-place <Distro> <FileName>`: registers an existing ext4
/// VHD/VHDX file in place as a new distribution.
fn cmd_import_in_place(o: &cli::ImportInPlaceOptions) -> Result<i32, String> {
    let session = connect()?;
    session
        .import_distribution_inplace(&o.distro, &o.file)
        .map_err(|e| e.to_string())?;
    println!("{}", tr("Operation succeeded.", "操作成功完成。"));
    Ok(0)
}

fn cmd_set_version(o: &cli::SetVersionOptions) -> Result<i32, String> {
    let session = connect()?;
    if o.version == 2 {
        println!(
            "{}",
            tr(
                "Converting to WSL 2. This may take a few minutes; the distribution will be unavailable until it completes.",
                "正在转换为 WSL 2。此操作可能需要几分钟，完成后发行版才可再次使用。"
            )
        );
    }
    transfer::set_version(&session, &o.distro, o.version).map_err(|e| e.to_string())?;
    println!("{}", tr("Operation succeeded.", "操作成功完成。"));
    Ok(0)
}

fn cmd_manage(o: &cli::ManageOptions) -> Result<i32, String> {
    let session = connect()?;
    match &o.action {
        cli::ManageAction::SetSparse {
            sparse,
            allow_unsafe,
        } => {
            transfer::set_sparse(&session, &o.distro, *sparse, *allow_unsafe)
                .map_err(|e| e.to_string())?;
        }
        cli::ManageAction::Move(path) => {
            transfer::move_distro(&session, &o.distro, path).map_err(|e| e.to_string())?;
        }
        cli::ManageAction::SetDefaultUser(user) => {
            set_default_user(&session, &o.distro, user)?;
        }
        cli::ManageAction::Resize(size) => {
            transfer::resize(&session, &o.distro, *size).map_err(|e| e.to_string())?;
        }
        cli::ManageAction::Compact => {
            transfer::compact(&session, &o.distro).map_err(|e| e.to_string())?;
        }
    }
    println!("{}", tr("Operation succeeded.", "操作成功完成。"));
    Ok(0)
}

/// `--manage <Distro> --set-default-user <user>`: resolves the user's uid by
/// running `/usr/bin/id -u -- <user>` as root inside the distribution (our own
/// executable with captured stdout), then stores that uid as the default.
fn set_default_user(session: &UserSession, distro: &str, user: &str) -> Result<(), String> {
    let exe = std::env::current_exe().map_err(|e| format!("cannot locate rwsl.exe: {e}"))?;
    let output = Command::new(exe)
        .args([
            "-d",
            distro,
            "-u",
            "root",
            "-e",
            "/usr/bin/id",
            "-u",
            "--",
            user,
        ])
        .output()
        .map_err(|e| format!("failed to run id inside '{distro}': {e}"))?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        let detail = stderr.trim();
        return Err(if detail.is_empty() {
            format!(
                "failed to resolve user '{user}' inside '{distro}' (exit status {})",
                output.status
            )
        } else {
            detail.to_string()
        });
    }
    let stdout = String::from_utf8_lossy(&output.stdout);
    let uid: u32 = stdout
        .trim()
        .parse()
        .map_err(|_| format!("unexpected output from id: '{}'", stdout.trim()))?;
    let guid = session
        .get_distribution_id(distro)
        .map_err(|e| e.to_string())?;
    // `LXSS_DISTRO_FLAGS_UNCHANGED`: keep the distribution's other flags.
    session
        .configure_distribution(Some(&guid), uid, 0xFFFF_FFFE)
        .map_err(|e| e.to_string())
}

// ---------------------------------------------------------------------------
// --mount / --unmount
// ---------------------------------------------------------------------------

fn cmd_mount(o: &cli::MountOptions) -> Result<i32, String> {
    let session = connect()?;
    let req = transfer::MountRequest {
        disk: &o.disk,
        vhd: o.vhd,
        bare: o.bare,
        partition: o.partition,
        name: o.name.as_deref(),
        fs_type: o.fs_type.as_deref(),
        options: o.options.as_deref(),
    };
    match transfer::mount(&session, &req).map_err(|e| e.to_string())? {
        transfer::MountOutcome::Bare => {
            println!("{}", tr("Operation succeeded.", "操作成功完成。"));
            Ok(0)
        }
        transfer::MountOutcome::Mounted { mount_name, disk } => {
            if ui_language_is_chinese() {
                println!("已成功将磁盘装载为“/mnt/wsl/{mount_name}”。");
                println!(
                    "注意: 如果修改了 /etc/wsl.conf 中的 automount.root 设置，则位置会有所不同。"
                );
                println!("若要卸载和分离磁盘，请运行“rwsl --unmount {disk}”。");
            } else {
                println!("The disk was successfully mounted as '/mnt/wsl/{mount_name}'.");
                println!(
                    "Note: The location will be different if you have modified the automount.root setting in /etc/wsl.conf."
                );
                println!("To unmount and detach the disk, run 'rwsl --unmount {disk}'.");
            }
            Ok(0)
        }
        transfer::MountOutcome::MountFailed { linux_error, disk } => {
            if ui_language_is_chinese() {
                println!("磁盘已附加但装载失败: Linux 错误 {linux_error}。");
                println!("如需更多详细信息，请在 WSL2 中运行 \"dmesg\"。");
                println!("若要分离磁盘，请运行 \"rwsl --unmount {disk}\"。");
            } else {
                println!("The disk was attached but failed to mount: Linux error {linux_error}.");
                println!("For more details, run 'dmesg' inside WSL2.");
                println!("To detach the disk, run 'rwsl --unmount {disk}'.");
            }
            Ok(1)
        }
    }
}

fn cmd_unmount(o: &cli::UnmountOptions) -> Result<i32, String> {
    let session = connect()?;
    match transfer::unmount(&session, o.disk.as_deref()).map_err(|e| e.to_string())? {
        transfer::UnmountOutcome::Detached => {
            println!("{}", tr("Operation succeeded.", "操作成功完成。"));
            Ok(0)
        }
        transfer::UnmountOutcome::DetachFailed { linux_error } => {
            if ui_language_is_chinese() {
                println!("磁盘分离失败: Linux 错误 {linux_error}。如需更多详细信息，请在 WSL2 中运行 \"dmesg\"。");
                println!("若要强制 WSL2 停止并分离磁盘，请运行 \"rwsl --shutdown\"。");
            } else {
                println!(
                    "The disk failed to detach: Linux error {linux_error}. For more details, please run 'dmesg' inside WSL2."
                );
                println!("To force WSL2 to stop and detach the disk, run 'rwsl --shutdown'.");
            }
            Ok(-1)
        }
    }
}

// ---------------------------------------------------------------------------
// Running a command (the default verb)
// ---------------------------------------------------------------------------

fn cmd_run(o: &cli::Options) -> Result<i32, String> {
    let session = connect()?;
    let distro = if let Some(id) = &o.distro_id {
        // Validated by the parser; parse again to get the in-memory layout.
        Some(
            id.parse::<Guid>()
                .map_err(|_| format!("Invalid distribution ID '{id}'"))?,
        )
    } else {
        match &o.distro {
            Some(name) => Some(
                session
                    .get_distribution_id(name)
                    .map_err(|e| e.to_string())?,
            ),
            None => None,
        }
    };

    let linux_cwd = match &o.cd {
        Some(cd) => resolve_cd(cd, &session, distro.as_ref())?,
        None => None,
    };

    let (filename, args, shell_login) = build_command(o)?;
    if filename.as_deref() == Some("") {
        // `rwsl -e ""`: wsl.exe reports no output and exit code 0 without
        // starting a process (CreateLxProcess rejects an empty filename).
        // An empty command *with* arguments is Wsl/Service/E_INVALIDARG.
        if args.len() > 1 {
            return Err(
                "empty command name cannot be combined with arguments (Wsl/Service/E_INVALIDARG)"
                    .into(),
            );
        }
        return Ok(0);
    }
    let request = LaunchRequest {
        distro,
        filename,
        args,
        user: o.user.clone(),
        linux_cwd,
        shell_login,
        system: o.system,
    };
    launch(&request).map_err(|e| e.to_string())
}

/// Turns `--cd <dir>` into what `CreateLxProcess` expects: a Linux path
/// (`/…` or `~`) or a Windows path that the guest translates at start-up.
///
/// For Windows paths `wsl.exe` calls `SetCurrentDirectoryW` before launching,
/// so a missing path or a regular file fails immediately on the Windows side
/// (`ERROR_PATH_NOT_FOUND` / `ERROR_DIRECTORY`). `rwsl` performs the same
/// existence/directory validation up front instead of letting the guest chdir
/// fail while still exiting 0.
fn resolve_cd(
    cd: &str,
    session: &UserSession,
    distro: Option<&Guid>,
) -> Result<Option<String>, String> {
    if cd.starts_with('~') || cd.starts_with('/') {
        return Ok(Some(cd.to_string()));
    }
    let is_windows_path = (cd.len() >= 2 && cd.as_bytes()[1] == b':') || cd.starts_with("\\\\");
    if is_windows_path {
        if !is_absolute_windows_path(cd) {
            return Err(format!(
                "--cd: '{cd}' is neither a Linux path (starting with '/' or '~') nor an absolute Windows path"
            ));
        }
        match std::fs::metadata(cd) {
            Ok(meta) if !meta.is_dir() => {
                return Err(format!("--cd: Windows path '{cd}' is not a directory"));
            }
            Ok(_) => {}
            Err(err) => {
                return Err(format!(
                    "--cd: Windows directory '{cd}' is not accessible: {err}"
                ));
            }
        }
        let distro_name = distro
            .and_then(|g| session.get_distribution_configuration(Some(g)).ok())
            .or_else(|| {
                session
                    .get_default_distribution()
                    .ok()
                    .and_then(|g| session.get_distribution_configuration(Some(&g)).ok())
            })
            .map(|c| c.name)
            .unwrap_or_default();
        let ctx = PathContext::new(distro_name, current_directory());
        return match translate(cd, PathMode::ToUnix, true, &ctx) {
            Ok(path) => Ok(Some(path)),
            Err(_) => {
                // wsl.exe prints a non-fatal warning when SetCurrentDirectoryW
                // accepted the path but wslpath cannot translate it (e.g. a
                // \\wsl.localhost\<other-distro> path), then starts the process
                // in the user's home directory with exit code 0.
                eprintln!("wsl: Failed to translate '{cd}'");
                Ok(Some("~".to_string()))
            }
        };
    }
    Err(format!(
        "--cd: '{cd}' is neither a Linux path (starting with '/' or '~') nor a Windows path"
    ))
}

/// True for `X:\…` / `X:/…` and UNC paths (`\\server\…`). Drive-relative
/// forms such as `C:foo` are deliberately rejected, matching
/// `std::filesystem::path::is_absolute` in `WslClient.cpp::ChangeDirectory`.
fn is_absolute_windows_path(path: &str) -> bool {
    let bytes = path.as_bytes();
    let drive_absolute = bytes.len() >= 3
        && bytes[0].is_ascii_alphabetic()
        && bytes[1] == b':'
        && (bytes[2] == b'\\' || bytes[2] == b'/');
    drive_absolute || path.starts_with("\\\\")
}

/// Decides what to send: the user's default shell (`None`), the command run
/// through the shell (`--shell-type login|standard`), or the argv
/// executed directly.
fn build_command(o: &cli::Options) -> Result<(Option<String>, Vec<String>, bool), String> {
    let shell_type = o.shell_type.as_deref().unwrap_or("none");
    let (use_shell, shell_login) = match shell_type {
        "none" => (false, false),
        "login" => (true, true),
        "standard" => (true, false),
        other => {
            return Err(format!(
                "--shell-type: invalid value '{other}' (expected none, standard or login)"
            ))
        }
    };

    if o.command.is_empty() {
        // Interactive session in the user's default shell. Like wsl.exe, the
        // default interactive shell is a login shell; an explicit
        // `--shell-type standard` keeps it non-login.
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
      --distribution-id <GUID>    在具有指定发行版 ID 的发行版中运行
      --system                在 WSLg 系统发行版中运行（默认 shell 或指定命令）
  -u, --user <用户>           以指定用户身份运行
      --cd <目录>             设置工作目录（Windows 路径或 Linux 路径）
  -e, --exec <命令...>        直接执行其后的命令行（不经过默认外壳）
      --shell-type <类型>     外壳类型: none | standard | login
  -s, --set-default <名称>    将发行版设为默认
  -t, --terminate <名称>      终止指定发行版
      --shutdown              关闭所有正在运行的发行版（相当于关闭 WSL 虚拟机）
          --force             与 --shutdown 一起使用：强制终止正在运行的交互进程
  -l, --list                  列出已安装的发行版
      --all                   列出全部发行版（配合 --list）
      --running               只列出正在运行的发行版（配合 --list）
  -q, --quiet                 只显示名称（配合 --list）
  -v, --verbose               显示详细信息（--list 之后的 -v；顶层 -v 等同 --version）
  -o, --online                在线列出可安装的发行版（配合 --list）
      --status                显示默认发行版与默认版本
      --version, -v           显示版本信息（WSL/内核/WSLg/MSRDC/Direct3D/DXCore/Windows）
      --set-default-version <1|2>  设置新发行版使用的默认 WSL 版本
      --unregister <名称>     注销（删除）发行版
      --export <名称> <文件名>     导出发行版（文件名用 - 表示写到标准输出）
          [--format tar|tar.gz|tar.xz|vhd] [--vhd]
      --import <名称> <安装目录> <文件名>  导入为新发行版（文件名用 - 表示从标准输入读取）
          [--version <1|2>] [--vhd]
      --import-in-place <名称> <文件名>  将现有 ext4 VHD/VHDX 文件就地导入为新发行版
      --set-version <名称> <1|2>  在 WSL 1 与 WSL 2 之间转换发行版
      --manage <名称> [操作]      管理发行版:
          --set-sparse, -s <true|false> [--allow-unsafe]  设置稀疏 VHD
          --move <目录>           移动发行版到新目录
          --set-default-user <用户>  设置默认登录用户
          --resize <大小>         调整虚拟磁盘大小（如 40GB）
          --compact               压缩虚拟磁盘
      --mount <磁盘> [选项]       将物理磁盘或 VHD 挂载到 WSL 2:
          --vhd                   磁盘是 VHD/VHDX 文件
          --bare                  只附加磁盘，不挂载文件系统
          --name <名称>, -n       自定义挂载点名称
          --type <类型>, -t       文件系统类型（默认 ext4）
          --options <选项>, -o    额外的挂载选项
          --partition <序号>, -p  要挂载的分区序号
      --unmount [磁盘]            卸载并分离已挂载的磁盘（省略磁盘 = 全部）
      --debug-shell           连接到 WSL 2 调试 shell（需要管理员权限）
  --help                     显示此帮助

示例:
  rwsl -d Ubuntu-24.04 -- uname -a
  rwsl -d Ubuntu-24.04 -u root -e ls -la /root
  rwsl -d Ubuntu-24.04 --cd /tmp -- ls
  rwsl -l -v
  rwsl -l -o"
    } else {
        "\
Usage: rwsl [options] [command]

Default behaviour: start an interactive Linux shell in the default distribution,
or run the given command.

Options:
  -d, --distribution <name>   run in the given distribution
      --distribution-id <GUID>    run in the distribution with this ID
      --system                run in the WSLg system distribution (shell or command)
  -u, --user <name>           run as the given user
      --cd <dir>              working directory (Windows or Linux path)
  -e, --exec <command...>     execute the following command line directly
      --shell-type <type>     shell type: none | standard | login
  -s, --set-default <name>    set the default distribution
  -t, --terminate <name>      terminate the distribution
      --shutdown              shut down all running distributions (the WSL VM)
          --force             with --shutdown: forcibly terminate running interactive processes
  -l, --list                  list installed distributions
      --all                   list all distributions (with --list)
      --running               list running distributions only (with --list)
  -q, --quiet                 show names only (with --list)
  -v, --verbose               verbose output (after --list; top-level -v = --version)
  -o, --online                list installable distributions online (with --list)
      --status                show the default distribution and version
      --version, -v           show version information (WSL/kernel/WSLg/MSRDC/Direct3D/DXCore/Windows)
      --set-default-version <1|2>  default WSL version for new distributions
      --unregister <name>     unregister (delete) the distribution
      --export <name> <file>  export a distribution (file '-' = stdout)
          [--format tar|tar.gz|tar.xz|vhd] [--vhd]
      --import <name> <location> <file>  import a new distribution ('-' = stdin)
          [--version <1|2>] [--vhd]
      --import-in-place <name> <file>  import an existing ext4 VHD/VHDX file in place
      --set-version <name> <1|2>  convert a distribution between WSL 1 and WSL 2
      --manage <name> <action>    manage a distribution:
          --set-sparse, -s <true|false> [--allow-unsafe]  set sparse VHD mode
          --move <dir>            move the distribution to a new directory
          --set-default-user <user>  set the default login user
          --resize <size>         resize the virtual disk (e.g. 40GB)
          --compact               compact the virtual disk
      --mount <disk> [options]    attach a disk or VHD to WSL 2 (and mount it):
          --vhd                   <disk> is a VHD/VHDX file
          --bare                  attach the disk without mounting a filesystem
          --name <name>, -n       custom mount point name
          --type <type>, -t       filesystem type (default ext4)
          --options <opts>, -o    extra mount options
          --partition <index>, -p partition index to mount
      --unmount [disk]            unmount and detach a disk (omit disk = all)
      --debug-shell           attach to the WSL 2 debug shell (requires administrator)
  --help                     show this help

Examples:
  rwsl -d Ubuntu-24.04 -- uname -a
  rwsl -d Ubuntu-24.04 -u root -e ls -la /root
  rwsl -d Ubuntu-24.04 --cd /tmp -- ls
  rwsl -l -v
  rwsl -l -o"
    };
    println!("{text}");
}

#[cfg(test)]
mod tests {
    use super::{is_absolute_windows_path, running_filter_active};
    use crate::cli;

    #[test]
    fn windows_cd_paths_must_be_absolute() {
        for ok in [
            r"C:\Windows",
            "C:/Windows",
            r"\\wsl.localhost\Ubuntu-24.04\tmp",
            r"\\?\C:\Windows",
        ] {
            assert!(is_absolute_windows_path(ok), "{ok}");
        }
        for bad in ["C:Windows", "C:", r"\Windows", "sub", ".", ""] {
            assert!(!is_absolute_windows_path(bad), "{bad}");
        }
    }

    #[test]
    fn verbose_list_ignores_running_filter_like_wsl() {
        let running = cli::parse(&["-l".into(), "--running".into()]).unwrap();
        assert!(running_filter_active(&running));
        let verbose_running = cli::parse(&["-l".into(), "--running".into(), "-v".into()]).unwrap();
        assert!(!running_filter_active(&verbose_running));
    }
}
