//! Higher-level distribution management on top of the raw COM calls:
//! `--export`, `--import`, `--set-version`, the `--manage` actions and disk
//! mounting (`--mount` / `--unmount`).
//!
//! These mirror what `wsl.exe` does around `ILxssUserSession`:
//!
//! * a pipe is created for the service's stderr output (bsdtar progress and
//!   errors) and relayed to our own standard error while the blocking COM
//!   call runs;
//! * `--export` opens/creates the target file (`-` → stdout) and calls
//!   `ExportDistribution`, or `ExportDistributionPipe` when the target is a
//!   pipe;
//! * `--import` creates the install directory, opens the archive (`-` → stdin)
//!   and calls `RegisterDistribution`, or `RegisterDistributionPipe` when the
//!   source is a pipe.

use std::ptr::null_mut;
use std::thread::{self, JoinHandle};

use crate::com::UserSession;
use crate::error::Error;
use crate::handle::{std_handle, OwnedHandle};
use crate::strings::{from_wide_buf, to_wide};
use crate::win32::*;

/// `LXSS_EXPORT_DISTRO_FLAGS_*` from `wslservice.idl`.
pub const EXPORT_FLAG_VHD: u32 = 0x1;
pub const EXPORT_FLAG_GZIP: u32 = 0x2;
pub const EXPORT_FLAG_XZIP: u32 = 0x4;

/// `LXSS_IMPORT_DISTRO_FLAGS_*` from `wslservice.idl`.
pub const IMPORT_FLAG_VHD: u32 = 0x1;
pub const IMPORT_FLAG_CREATE_SHORTCUT: u32 = 0x2;
pub const IMPORT_FLAG_NO_OOBE: u32 = 0x4;

/// `LXSS_ATTACH_MOUNT_FLAGS_*` from `wslservice.idl`.
pub const ATTACH_MOUNT_FLAG_PASS_THROUGH: u32 = 0x1;
pub const ATTACH_MOUNT_FLAG_VHD: u32 = 0x2;

const WSL_E_USER_VHD_ALREADY_ATTACHED: i32 = 0x8004_0312u32 as i32;
const WSL_E_DISK_ALREADY_ATTACHED: i32 = 0x8004_0318u32 as i32;
const HRESULT_FROM_WIN32_ERROR_FILE_NOT_FOUND: i32 = 0x8007_0002u32 as i32;

/// A pipe whose write end is handed to the service and whose read end is
/// pumped to this process's stderr by a background thread.
struct StderrRelay {
    write: Option<OwnedHandle>,
    thread: Option<JoinHandle<()>>,
}

impl StderrRelay {
    fn start() -> Result<Self, Error> {
        let mut read: HANDLE = null_mut();
        let mut write: HANDLE = null_mut();
        let ok = unsafe { CreatePipe(&mut read, &mut write, null_mut(), 0) };
        if ok == 0 {
            return Err(Error::last_win32("CreatePipe"));
        }
        let read = OwnedHandle::new(read).ok_or_else(|| Error::msg("CreatePipe returned no read handle"))?;
        let write = OwnedHandle::new(write).ok_or_else(|| Error::msg("CreatePipe returned no write handle"))?;
        let thread = thread::spawn(move || {
            let stderr = std_handle(STD_ERROR_HANDLE);
            let mut buf = [0u8; 8192];
            loop {
                match read.read(&mut buf) {
                    Ok(0) | Err(_) => break,
                    Ok(n) => {
                        if let Some(err) = stderr {
                            // No destination would just drain the pipe.
                            let _ = err.write_all(&buf[..n]);
                        }
                    }
                }
            }
        });
        Ok(Self { write: Some(write), thread: Some(thread) })
    }

    fn raw(&self) -> HANDLE {
        self.write.as_ref().map_or(null_mut(), |h| h.raw())
    }

    /// Closes the write end (the relay thread then sees EOF once the service
    /// has also closed its duplicate) and waits for the thread to finish.
    fn finish(mut self) {
        drop(self.write.take());
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

/// Resolves a path to its absolute form (`GetFullPathNameW`).
pub fn full_path(path: &str) -> String {
    let wide = to_wide(path);
    let needed = unsafe { GetFullPathNameW(wide.as_ptr(), 0, null_mut(), null_mut()) };
    if needed == 0 {
        return path.to_string();
    }
    let mut buf = vec![0u16; needed as usize + 1];
    let n = unsafe { GetFullPathNameW(wide.as_ptr(), buf.len() as u32, buf.as_mut_ptr(), null_mut()) };
    if n == 0 || n as usize >= buf.len() {
        return path.to_string();
    }
    from_wide_buf(&buf[..n as usize])
}

fn is_vhd_file(path: &str) -> bool {
    let lower = path.to_ascii_lowercase();
    lower.ends_with(".vhd") || lower.ends_with(".vhdx")
}

/// `wsl --export <Distro> <FileName> [--vhd] [--format tar|tar.gz|tar.xz|vhd]`
///
/// `file == "-"` writes the archive to stdout. On failure a partially written
/// archive is deleted, like `wsl.exe` does.
pub fn export(session: &UserSession, distro: &str, file: &str, flags: u32) -> Result<(), Error> {
    let guid = session.get_distribution_id(distro)?;
    let to_stdout = file == "-";
    let owned;
    let handle;
    if to_stdout {
        handle = unsafe { GetStdHandle(STD_OUTPUT_HANDLE) };
        if handle.is_null() || handle == INVALID_HANDLE_VALUE {
            return Err(Error::last_win32("GetStdHandle(STD_OUTPUT_HANDLE)"));
        }
        owned = None;
    } else {
        let wide = to_wide(file);
        let h = unsafe {
            CreateFileW(
                wide.as_ptr(),
                GENERIC_WRITE,
                FILE_SHARE_READ | FILE_SHARE_DELETE,
                null_mut(),
                CREATE_ALWAYS,
                FILE_ATTRIBUTE_NORMAL,
                null_mut(),
            )
        };
        if h.is_null() || h == INVALID_HANDLE_VALUE {
            return Err(Error::last_win32("CreateFileW"));
        }
        handle = h;
        owned = OwnedHandle::new(h);
    }

    let relay = StderrRelay::start()?;
    let file_type = unsafe { GetFileType(handle) };
    let result = if file_type == FILE_TYPE_PIPE {
        session.export_distribution_pipe(&guid, handle, relay.raw(), flags)
    } else {
        session.export_distribution(&guid, handle, relay.raw(), flags)
    };
    relay.finish();
    drop(owned);

    if result.is_err() && !to_stdout {
        let wide = to_wide(file);
        unsafe {
            DeleteFileW(wide.as_ptr());
        }
    }
    result
}

/// `wsl --import <Distro> <InstallLocation> <FileName> [--version <1|2>] [--vhd]`
///
/// Creates the install directory if needed and returns the installed
/// distribution name reported by the service.
pub fn import(
    session: &UserSession,
    name: &str,
    location: &str,
    file: &str,
    version: u32,
    flags: u32,
) -> Result<String, Error> {
    let location = full_path(location);
    let location_w = to_wide(&location);
    let mut created_dir = false;
    if unsafe { CreateDirectoryW(location_w.as_ptr(), null_mut()) } != 0 {
        created_dir = true;
    } else {
        let e = unsafe { GetLastError() };
        if e != ERROR_ALREADY_EXISTS {
            return Err(Error::Win32 { context: "CreateDirectoryW", code: e });
        }
    }
    let cleanup_dir = |created: bool, location: &str| {
        if created {
            let w = to_wide(location);
            unsafe {
                RemoveDirectoryW(w.as_ptr());
            }
        }
    };

    let from_stdin = file == "-";
    let owned;
    let handle;
    if from_stdin {
        handle = unsafe { GetStdHandle(STD_INPUT_HANDLE) };
        if handle.is_null() || handle == INVALID_HANDLE_VALUE {
            cleanup_dir(created_dir, &location);
            return Err(Error::last_win32("GetStdHandle(STD_INPUT_HANDLE)"));
        }
        owned = None;
    } else {
        if flags & IMPORT_FLAG_VHD == 0 && is_vhd_file(file) {
            cleanup_dir(created_dir, &location);
            return Err(Error::msg(
                "the source file is a VHD image; pass --vhd to import it as a virtual disk",
            ));
        }
        let wide = to_wide(file);
        let h = unsafe {
            CreateFileW(
                wide.as_ptr(),
                GENERIC_READ,
                FILE_SHARE_READ | FILE_SHARE_DELETE,
                null_mut(),
                OPEN_EXISTING,
                FILE_ATTRIBUTE_NORMAL,
                null_mut(),
            )
        };
        if h.is_null() || h == INVALID_HANDLE_VALUE {
            let e = unsafe { GetLastError() };
            cleanup_dir(created_dir, &location);
            return Err(Error::Win32 { context: "CreateFileW", code: e });
        }
        handle = h;
        owned = OwnedHandle::new(h);
    }

    let relay = match StderrRelay::start() {
        Ok(r) => r,
        Err(e) => {
            cleanup_dir(created_dir, &location);
            return Err(e);
        }
    };
    let file_type = unsafe { GetFileType(handle) };
    let result = if file_type == FILE_TYPE_PIPE {
        session.register_distribution_pipe(Some(name), version, handle, relay.raw(), Some(&location), flags, 0, None)
    } else {
        session.register_distribution(Some(name), version, handle, relay.raw(), Some(&location), flags, 0, None)
    };
    relay.finish();
    drop(owned);

    match result {
        Ok((_guid, installed)) => Ok(if installed.is_empty() { name.to_string() } else { installed }),
        Err(e) => {
            cleanup_dir(created_dir, &location);
            Err(e)
        }
    }
}

/// `wsl --set-version <Distro> <1|2>`
pub fn set_version(session: &UserSession, distro: &str, version: u32) -> Result<(), Error> {
    let guid = session.get_distribution_id(distro)?;
    let relay = StderrRelay::start()?;
    let result = session.set_version(&guid, version, relay.raw());
    relay.finish();
    result
}

/// `wsl --manage <Distro> --set-sparse <true|false> [--allow-unsafe]`
pub fn set_sparse(session: &UserSession, distro: &str, sparse: bool, allow_unsafe: bool) -> Result<(), Error> {
    let guid = session.get_distribution_id(distro)?;
    session.set_sparse(&guid, sparse, allow_unsafe)
}

/// `wsl --manage <Distro> --resize <size>`
pub fn resize(session: &UserSession, distro: &str, new_size: u64) -> Result<(), Error> {
    let guid = session.get_distribution_id(distro)?;
    let relay = StderrRelay::start()?;
    let result = session.resize_distribution(&guid, relay.raw(), new_size);
    relay.finish();
    result
}

/// `wsl --manage <Distro> --compact`
pub fn compact(session: &UserSession, distro: &str) -> Result<(), Error> {
    let guid = session.get_distribution_id(distro)?;
    session.compact_distribution(&guid)
}

/// `wsl --manage <Distro> --move <Location>`
pub fn move_distro(session: &UserSession, distro: &str, location: &str) -> Result<(), Error> {
    let guid = session.get_distribution_id(distro)?;
    let location = full_path(location);
    session.move_distribution(&guid, &location)
}

/// Parameters of `wsl --mount <Disk> [options]`.
pub struct MountRequest<'a> {
    pub disk: &'a str,
    pub vhd: bool,
    pub bare: bool,
    pub partition: u32,
    pub name: Option<&'a str>,
    pub fs_type: Option<&'a str>,
    pub options: Option<&'a str>,
}

/// What `--mount` ended up doing, mirroring `Mount()` in `WslClient.cpp`.
#[derive(Debug)]
pub enum MountOutcome {
    /// `--bare`: the disk is attached as a block device but not mounted.
    Bare,
    /// Mounted successfully; the payload is the directory name under `/mnt/wsl`.
    Mounted { mount_name: String, disk: String },
    /// The disk was attached but the guest-side mount failed with a Linux errno.
    MountFailed { linux_error: i32, disk: String },
}

/// `wsl --mount <Disk> [--vhd] [--bare] [--partition <n>] [--type <t>] [--options <o>] [--name <n>]`
///
/// Like `wsl.exe`: attaches the disk first (ignoring "already attached" errors
/// unless `--bare` was requested, since several partitions of one disk can be
/// mounted), then mounts the requested partition inside WSL 2.
pub fn mount(session: &UserSession, req: &MountRequest<'_>) -> Result<MountOutcome, Error> {
    let flags = if req.vhd { ATTACH_MOUNT_FLAG_VHD } else { ATTACH_MOUNT_FLAG_PASS_THROUGH };
    let disk = if req.vhd { full_path(req.disk) } else { req.disk.to_string() };

    if let Err(e) = session.attach_disk(&disk, flags) {
        let ignorable = matches!(
            e,
            Error::HResult { hr, .. }
                if hr == WSL_E_DISK_ALREADY_ATTACHED || hr == WSL_E_USER_VHD_ALREADY_ATTACHED
        );
        if req.bare || !ignorable {
            return Err(e);
        }
    }

    if req.bare {
        return Ok(MountOutcome::Bare);
    }

    let result = session.mount_disk(&disk, flags, req.partition, req.name, req.fs_type, req.options)?;
    if result.result != 0 {
        Ok(MountOutcome::MountFailed { linux_error: -result.result, disk })
    } else {
        Ok(MountOutcome::Mounted { mount_name: result.mount_name, disk })
    }
}

/// Result of `--unmount`.
#[derive(Debug)]
pub enum UnmountOutcome {
    Detached,
    /// The guest-side unmount/detach failed with a Linux errno.
    DetachFailed { linux_error: i32 },
}

/// `wsl --unmount [<Disk>]`
///
/// `disk == None` detaches every disk mounted by WSL. A bare `ERROR_FILE_NOT_FOUND`
/// from the service is retried once with the absolute path, like `wsl.exe` does.
pub fn unmount(session: &UserSession, disk: Option<&str>) -> Result<UnmountOutcome, Error> {
    let (result, _step) = match session.detach_disk(disk) {
        Ok(v) => v,
        Err(e) => {
            let not_found = matches!(e, Error::HResult { hr, .. } if hr == HRESULT_FROM_WIN32_ERROR_FILE_NOT_FOUND);
            match disk {
                Some(path) if not_found => {
                    let absolute = full_path(path);
                    session.detach_disk(Some(&absolute))?
                }
                _ => return Err(e),
            }
        }
    };
    if result != 0 {
        Ok(UnmountOutcome::DetachFailed { linux_error: -result })
    } else {
        Ok(UnmountOutcome::Detached)
    }
}