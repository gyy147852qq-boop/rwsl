//! COM client for the WSL service's `ILxssUserSession` interface.
//!
//! The interface is defined in Microsoft's open-source WSL repository
//! (`src/windows/service/inc/wslservice.idl`, MIT). `wslservice.exe` is an
//! out-of-process COM server, so calling it only needs the vtable layout in
//! the right order — the proxy/stub registered for
//! `IID_ILxssUserSession` does all the marshalling.
//!
//! ```text
//!   IUnknown                        0  QueryInterface
//!                                   1  AddRef
//!                                   2  Release
//!   ILxssUserSession                3  CreateInstance
//!                                   4  RegisterDistribution
//!                                   5  RegisterDistributionPipe
//!                                   6  GetDistributionId
//!                                   7  TerminateDistribution
//!                                   8  UnregisterDistribution
//!                                   9  ConfigureDistribution
//!                                  10  GetDistributionConfiguration
//!                                  11  GetDefaultDistribution
//!                                  12  ResizeDistribution
//!                                  13  SetDefaultDistribution
//!                                  14  SetSparse
//!                                  15  EnumerateDistributions
//!                                  16  CreateLxProcess
//!                                  17  SetVersion
//!                                  18  ExportDistribution
//!                                  19  ExportDistributionPipe
//!                                  20  AttachDisk
//!                                  21  DetachDisk
//!                                  22  MountDisk
//!                                  20  AttachDisk
//!                                  21  DetachDisk
//!                                  22  MountDisk
//!                                  23  Shutdown
//!                                  24  ImportDistributionInplace
//!                                  25  MoveDistribution
//!                                  26  CompactDistribution
//! ```
//!
//! Note: the IDL explicitly says this interface is internal and may change
//! between WSL releases that ship client and service together; `rwsl` targets
//! WSL 3.x (the lifted MSI/Store package) and falls back to the in-box CLSID.

use core::ffi::c_void;
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicI32, Ordering};
use std::sync::Once;
use std::time::Duration;

use rwsl_core::distro::{DistroInfo, DistroState};
use rwsl_core::guid::{
    Guid, CLSID_LXSS_USER_SESSION, CLSID_LXSS_USER_SESSION_INBOX, IID_ICLIENT_SECURITY, IID_ILXSS_USER_SESSION,
};

use crate::error::Error;
use crate::handle::OwnedHandle;
use crate::strings::{ansi_to_string, from_wide_buf, from_wide_ptr, to_ansi, to_wide};
use crate::win32::*;

// vtable slots (see module docs)
const IDX_CREATE_INSTANCE: usize = 3;
const IDX_REGISTER_DISTRIBUTION: usize = 4;
const IDX_REGISTER_DISTRIBUTION_PIPE: usize = 5;
const IDX_GET_DISTRIBUTION_ID: usize = 6;
const IDX_TERMINATE_DISTRIBUTION: usize = 7;
const IDX_UNREGISTER_DISTRIBUTION: usize = 8;
const IDX_CONFIGURE_DISTRIBUTION: usize = 9;
const IDX_GET_DISTRIBUTION_CONFIGURATION: usize = 10;
const IDX_GET_DEFAULT_DISTRIBUTION: usize = 11;
const IDX_RESIZE_DISTRIBUTION: usize = 12;
const IDX_SET_DEFAULT_DISTRIBUTION: usize = 13;
const IDX_SET_SPARSE: usize = 14;
const IDX_ENUMERATE_DISTRIBUTIONS: usize = 15;
const IDX_CREATE_LX_PROCESS: usize = 16;
const IDX_SET_VERSION: usize = 17;
const IDX_EXPORT_DISTRIBUTION: usize = 18;
const IDX_EXPORT_DISTRIBUTION_PIPE: usize = 19;
const IDX_ATTACH_DISK: usize = 20;
const IDX_DETACH_DISK: usize = 21;
const IDX_MOUNT_DISK: usize = 22;
const IDX_SHUTDOWN: usize = 23;
const IDX_MOVE_DISTRIBUTION: usize = 25;
const IDX_COMPACT_DISTRIBUTION: usize = 26;

/// `LXSS_ERROR_INFO` from `wslservice.idl`.
#[repr(C)]
pub struct LxssErrorInfo {
    pub flags: u32,
    pub context: u64,
    pub message: *mut u16,
    pub warnings: *mut u16,
    pub warnings_pipe: u32,
}

impl Default for LxssErrorInfo {
    fn default() -> Self {
        LxssErrorInfo { flags: 0, context: 0, message: null_mut(), warnings: null_mut(), warnings_pipe: 0 }
    }
}

/// `LXSS_HANDLE` from `wslservice.idl`.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct LxssHandleInfo {
    pub handle: u32,
    pub handle_type: i32,
}

/// `LXSS_STD_HANDLES` from `wslservice.idl`.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct LxssStdHandles {
    pub std_in: LxssHandleInfo,
    pub std_out: LxssHandleInfo,
    pub std_err: LxssHandleInfo,
}

/// `LXSS_ENUMERATE_INFO` from `wslservice.idl`.
#[repr(C)]
struct LxssEnumerateInfo {
    guid: Guid,
    state: i32,
    version: u32,
    flags: u32,
    name: [u16; 257],
}

/// `GetDistributionConfiguration` result.
#[derive(Debug, Clone, Default)]
pub struct DistroConfig {
    pub name: String,
    /// WSL version (1 or 2).
    pub version: u32,
    pub default_uid: u32,
    /// `LXSS_DISTRO_FLAGS_*`
    pub flags: u32,
    /// `KEY=VALUE` entries of the default environment.
    pub environment: Vec<String>,
}

/// Parameters for `ILxssUserSession::CreateLxProcess`.
pub struct CreateLxProcessRequest<'a> {
    /// `None` → the default distribution.
    pub distro: Option<&'a Guid>,
    /// Executable name; `None` → the user's default shell.
    pub filename: Option<&'a str>,
    /// argv (including argv[0]) passed verbatim as UTF-8 bytes.
    pub args: &'a [String],
    /// Working directory: a Linux path (`/home/me`, `~`) or a Windows path
    /// that the guest translates (`C:\Users\me`). `None` → default.
    pub cwd: Option<&'a str>,
    /// The Windows `%PATH%` expansion, exported to the distro as `PATH` for interop.
    pub nt_path: Option<&'a str>,
    /// Windows environment block (UTF-16, double-NUL terminated).
    pub environment: Option<&'a [u16]>,
    pub username: Option<&'a str>,
    pub columns: i16,
    pub rows: i16,
    pub console_handle: u32,
    pub std_handles: LxssStdHandles,
    pub flags: u32,
}

/// Handles returned by `CreateLxProcess`.
pub struct LxProcessHandles {
    pub distro_id: Guid,
    pub instance_id: Guid,
    /// Only set for WSL 1 (a real Windows process handle).
    pub process: Option<OwnedHandle>,
    pub server: Option<OwnedHandle>,
    pub std_in: Option<OwnedHandle>,
    pub std_out: Option<OwnedHandle>,
    pub std_err: Option<OwnedHandle>,
    /// Control channel: window-size changes are sent here. Closing it stops
    /// the in-VM relay, so it must be kept open for the lifetime of the process.
    pub control: Option<OwnedHandle>,
    /// Interop channel: carries `LxInitMessage*` messages (exit status, …).
    pub interop: Option<OwnedHandle>,
}

/// One-time COM initialization for the process (MTA + impersonation-capable
/// security context, mirroring what `wsl.exe` does before connecting).
fn ensure_com() -> Result<(), Error> {
    static ONCE: Once = Once::new();
    static RESULT: AtomicI32 = AtomicI32::new(i32::MIN);

    ONCE.call_once(|| {
        unsafe {
            // RPC needs Winsock initialized before it can receive the socket
            // handles that CreateLxProcess returns (otherwise it fails with
            // WSANOTINITIALISED / 0x8007276D).
            let mut wsadata = [0u64; 64];
            let ws = WSAStartup(0x0202, wsadata.as_mut_ptr() as *mut c_void);
            if ws != 0 {
                RESULT.store(hresult_from_win32(ws as u32), Ordering::SeqCst);
                return;
            }
            let hr = CoInitializeEx(null_mut(), COINIT_MULTITHREADED);
            // RPC_E_CHANGED_MODE: COM is already initialised on this thread
            // with another model — acceptable for our use.
            if failed(hr) && hr != 0x8001_0106u32 as i32 {
                RESULT.store(hr, Ordering::SeqCst);
                return;
            }
            let sec = CoInitializeSecurity(
                null_mut(),
                -1,
                null_mut(),
                null_mut(),
                0, /* RPC_C_AUTHN_LEVEL_DEFAULT */
                RPC_C_IMP_LEVEL_IMPERSONATE,
                null_mut(),
                EOAC_STATIC_CLOAKING,
                null_mut(),
            );
            // RPC_E_TOO_LATE: security was already set by the host process.
            if failed(sec) && sec != 0x8001_0119u32 as i32 {
                RESULT.store(sec, Ordering::SeqCst);
                return;
            }
            RESULT.store(0, Ordering::SeqCst);
        }
    });

    match RESULT.load(Ordering::SeqCst) {
        0 => Ok(()),
        hr => Err(Error::hr("CoInitializeSecurity", hr)),
    }
}

/// A connected `ILxssUserSession` instance (one per Windows user session).
pub struct UserSession {
    ptr: *mut c_void,
}

// The COM object is a proxy to an out-of-process server and is safe to use
// from multiple threads (we only ever call it from the thread that created it,
// but the handle itself does not alias Rust memory).
unsafe impl Send for UserSession {}

impl Drop for UserSession {
    fn drop(&mut self) {
        unsafe {
            let release: unsafe extern "system" fn(*mut c_void) -> u32 = std::mem::transmute(self.slot(2));
            release(self.ptr);
        }
    }
}

impl UserSession {
    /// Connects to `wslservice.exe` via COM.
    pub fn connect() -> Result<Self, Error> {
        ensure_com()?;

        let mut last: HRESULT = 0;
        // Cold-starting the service can transiently fail; retry like wsl.exe.
        for attempt in 0..10 {
            let mut ptr: *mut c_void = null_mut();
            let mut hr = unsafe {
                CoCreateInstance(&CLSID_LXSS_USER_SESSION, null_mut(), CLSCTX_LOCAL_SERVER, &IID_ILXSS_USER_SESSION, &mut ptr)
            };
            if hr == REGDB_E_CLASSNOTREG {
                // Lifted WSL not installed → try the in-box session object.
                hr = unsafe {
                    CoCreateInstance(
                        &CLSID_LXSS_USER_SESSION_INBOX,
                        null_mut(),
                        CLSCTX_LOCAL_SERVER,
                        &IID_ILXSS_USER_SESSION,
                        &mut ptr,
                    )
                };
            }
            if succeeded(hr) && !ptr.is_null() {
                let session = UserSession { ptr };
                session.enable_dynamic_cloaking()?;
                return Ok(session);
            }
            last = hr;
            let transient = hr == CO_E_SERVER_EXEC_FAILURE
                || hr == REGDB_E_CLASSNOTREG
                || hr == hresult_from_win32(1060); // ERROR_SERVICE_DOES_NOT_EXIST
            if attempt < 9 && transient {
                std::thread::sleep(Duration::from_millis(300));
                continue;
            }
            break;
        }
        Err(Error::hr("CoCreateInstance(ILxssUserSession)", last))
    }

    #[inline]
    fn slot(&self, index: usize) -> *const c_void {
        unsafe {
            let vtable = *(self.ptr as *const *const *const c_void);
            *vtable.add(index)
        }
    }

    /// Switches the proxy blanket to dynamic cloaking with impersonation,
    /// exactly like `SvcComm` does in `svccomm.cpp` (the service impersonates
    /// the caller to duplicate handles and access the user's registry).
    fn enable_dynamic_cloaking(&self) -> Result<(), Error> {
        unsafe {
            let mut security: *mut c_void = null_mut();
            let qi: unsafe extern "system" fn(*mut c_void, *const Guid, *mut *mut c_void) -> HRESULT =
                std::mem::transmute(self.slot(0));
            let hr = qi(self.ptr, &IID_ICLIENT_SECURITY, &mut security);
            if failed(hr) || security.is_null() {
                return Err(Error::hr("QueryInterface(IClientSecurity)", hr));
            }

            let vtbl = *(security as *const *const *const c_void);
            let release: unsafe extern "system" fn(*mut c_void) -> u32 = std::mem::transmute(*vtbl.add(2));
            let query_blanket: unsafe extern "system" fn(
                *mut c_void,
                *mut c_void,
                *mut u32,
                *mut u32,
                *mut *mut u16,
                *mut u32,
                *mut u32,
                *mut *mut c_void,
                *mut u32,
            ) -> HRESULT = std::mem::transmute(*vtbl.add(3));
            let set_blanket: unsafe extern "system" fn(
                *mut c_void,
                *mut c_void,
                u32,
                u32,
                *const u16,
                u32,
                u32,
                *mut c_void,
                u32,
            ) -> HRESULT = std::mem::transmute(*vtbl.add(4));

            let mut authn_svc = 0u32;
            let mut authz_svc = 0u32;
            let mut authn_level = 0u32;
            let mut imp_level = 0u32;
            let mut capabilities = 0u32;
            let mut server_princ: *mut u16 = null_mut();
            let mut auth_info: *mut c_void = null_mut();

            let hr = query_blanket(
                security,
                self.ptr,
                &mut authn_svc,
                &mut authz_svc,
                &mut server_princ,
                &mut authn_level,
                &mut imp_level,
                &mut auth_info,
                &mut capabilities,
            );
            if !server_princ.is_null() {
                CoTaskMemFree(server_princ as *mut c_void);
            }

            let mut result = Err(Error::hr("IClientSecurity::QueryBlanket", hr));
            if succeeded(hr) {
                let caps = (capabilities & !EOAC_STATIC_CLOAKING) | EOAC_DYNAMIC_CLOAKING;
                let hr2 = set_blanket(
                    security,
                    self.ptr,
                    authn_svc,
                    authz_svc,
                    null(),
                    authn_level,
                    RPC_C_IMP_LEVEL_IMPERSONATE,
                    null_mut(),
                    caps,
                );
                result = if failed(hr2) { Err(Error::hr("IClientSecurity::SetBlanket", hr2)) } else { Ok(()) };
            }
            release(security);
            result
        }
    }

    // -----------------------------------------------------------------------
    // ILxssUserSession methods
    // -----------------------------------------------------------------------

    pub fn enumerate_distributions(&self) -> Result<Vec<DistroInfo>, Error> {
        let mut err = LxssErrorInfo::default();
        let mut count: u32 = 0;
        let mut array: *mut LxssEnumerateInfo = null_mut();
        let hr = unsafe {
            let f: unsafe extern "system" fn(
                *mut c_void,
                *mut u32,
                *mut *mut LxssEnumerateInfo,
                *mut LxssErrorInfo,
            ) -> HRESULT = std::mem::transmute(self.slot(IDX_ENUMERATE_DISTRIBUTIONS));
            f(self.ptr, &mut count, &mut array, &mut err)
        };
        finish("EnumerateDistributions", hr, &mut err)?;

        let mut out = Vec::with_capacity(count as usize);
        if !array.is_null() {
            unsafe {
                for i in 0..count as usize {
                    let info = &*array.add(i);
                    out.push(DistroInfo {
                        guid: info.guid,
                        name: from_wide_buf(&info.name),
                        state: DistroState::from_raw(info.state as u32),
                        version: info.version,
                        flags: info.flags,
                    });
                }
                CoTaskMemFree(array as *mut c_void);
            }
        }
        Ok(out)
    }

    pub fn get_distribution_id(&self, name: &str) -> Result<Guid, Error> {
        let mut err = LxssErrorInfo::default();
        let wide = to_wide(name);
        let mut guid = Guid::ZERO;
        let hr = unsafe {
            let f: unsafe extern "system" fn(*mut c_void, *const u16, u32, *mut LxssErrorInfo, *mut Guid) -> HRESULT =
                std::mem::transmute(self.slot(IDX_GET_DISTRIBUTION_ID));
            f(self.ptr, wide.as_ptr(), 0, &mut err, &mut guid)
        };
        finish("GetDistributionId", hr, &mut err)?;
        Ok(guid)
    }

    pub fn get_default_distribution(&self) -> Result<Guid, Error> {
        let mut err = LxssErrorInfo::default();
        let mut guid = Guid::ZERO;
        let hr = unsafe {
            let f: unsafe extern "system" fn(*mut c_void, *mut LxssErrorInfo, *mut Guid) -> HRESULT =
                std::mem::transmute(self.slot(IDX_GET_DEFAULT_DISTRIBUTION));
            f(self.ptr, &mut err, &mut guid)
        };
        finish("GetDefaultDistribution", hr, &mut err)?;
        Ok(guid)
    }

    pub fn get_distribution_configuration(&self, guid: Option<&Guid>) -> Result<DistroConfig, Error> {
        let mut err = LxssErrorInfo::default();
        let mut name: *mut u16 = null_mut();
        let mut version: u32 = 0;
        let mut default_uid: u32 = 0;
        let mut env_count: u32 = 0;
        let mut env: *mut *mut i8 = null_mut();
        let mut flags: u32 = 0;
        let guid_ptr = guid.map_or(null(), |g| g as *const Guid);

        let hr = unsafe {
            let f: unsafe extern "system" fn(
                *mut c_void,
                *const Guid,
                *mut *mut u16,
                *mut u32,
                *mut u32,
                *mut u32,
                *mut *mut *mut i8,
                *mut u32,
                *mut LxssErrorInfo,
            ) -> HRESULT = std::mem::transmute(self.slot(IDX_GET_DISTRIBUTION_CONFIGURATION));
            f(
                self.ptr,
                guid_ptr,
                &mut name,
                &mut version,
                &mut default_uid,
                &mut env_count,
                &mut env as *mut *mut *mut i8,
                &mut flags,
                &mut err,
            )
        };

        let mut config = DistroConfig::default();
        unsafe {
            if !name.is_null() {
                config.name = from_wide_ptr(name);
                CoTaskMemFree(name as *mut c_void);
            }
            if !env.is_null() {
                for i in 0..env_count as usize {
                    let item = *env.add(i);
                    if !item.is_null() {
                        let mut len = 0usize;
                        while *item.add(len) as u8 != 0 {
                            len += 1;
                        }
                        let bytes = std::slice::from_raw_parts(item as *const u8, len);
                        config.environment.push(ansi_to_string(bytes));
                        CoTaskMemFree(item as *mut c_void);
                    }
                }
                CoTaskMemFree(env as *mut c_void);
            }
        }
        finish("GetDistributionConfiguration", hr, &mut err)?;
        config.version = version;
        config.default_uid = default_uid;
        config.flags = flags;
        Ok(config)
    }

    pub fn terminate_distribution(&self, guid: &Guid) -> Result<(), Error> {
        let mut err = LxssErrorInfo::default();
        let hr = unsafe {
            let f: unsafe extern "system" fn(*mut c_void, *const Guid, *mut LxssErrorInfo) -> HRESULT =
                std::mem::transmute(self.slot(IDX_TERMINATE_DISTRIBUTION));
            f(self.ptr, guid, &mut err)
        };
        finish("TerminateDistribution", hr, &mut err)
    }

    pub fn unregister_distribution(&self, guid: &Guid) -> Result<(), Error> {
        let mut err = LxssErrorInfo::default();
        let hr = unsafe {
            let f: unsafe extern "system" fn(*mut c_void, *const Guid, *mut LxssErrorInfo) -> HRESULT =
                std::mem::transmute(self.slot(IDX_UNREGISTER_DISTRIBUTION));
            f(self.ptr, guid, &mut err)
        };
        finish("UnregisterDistribution", hr, &mut err)
    }

    pub fn configure_distribution(&self, guid: Option<&Guid>, default_uid: u32, flags: u32) -> Result<(), Error> {
        let mut err = LxssErrorInfo::default();
        let hr = unsafe {
            let f: unsafe extern "system" fn(*mut c_void, *const Guid, u32, u32, *mut LxssErrorInfo) -> HRESULT =
                std::mem::transmute(self.slot(IDX_CONFIGURE_DISTRIBUTION));
            f(self.ptr, guid.map_or(null(), |g| g as *const Guid), default_uid, flags, &mut err)
        };
        finish("ConfigureDistribution", hr, &mut err)
    }

    pub fn set_default_distribution(&self, guid: &Guid) -> Result<(), Error> {
        let mut err = LxssErrorInfo::default();
        let hr = unsafe {
            let f: unsafe extern "system" fn(*mut c_void, *const Guid, *mut LxssErrorInfo) -> HRESULT =
                std::mem::transmute(self.slot(IDX_SET_DEFAULT_DISTRIBUTION));
            f(self.ptr, guid, &mut err)
        };
        finish("SetDefaultDistribution", hr, &mut err)
    }

    pub fn create_instance(&self, guid: Option<&Guid>, flags: u32) -> Result<(), Error> {
        let mut err = LxssErrorInfo::default();
        let hr = unsafe {
            let f: unsafe extern "system" fn(*mut c_void, *const Guid, u32, *mut LxssErrorInfo) -> HRESULT =
                std::mem::transmute(self.slot(IDX_CREATE_INSTANCE));
            f(self.ptr, guid.map_or(null(), |g| g as *const Guid), flags, &mut err)
        };
        finish("CreateInstance", hr, &mut err)
    }

    /// Terminates every running distribution (`wsl --shutdown`).
    pub fn shutdown(&self, force: bool) -> Result<(), Error> {
        let hr = unsafe {
            let f: unsafe extern "system" fn(*mut c_void, BOOL) -> HRESULT = std::mem::transmute(self.slot(IDX_SHUTDOWN));
            f(self.ptr, if force { 1 } else { 0 })
        };
        if failed(hr) {
            Err(Error::hr("Shutdown", hr))
        } else {
            Ok(())
        }
    }

    /// Starts a process inside a distribution (`CreateLxProcess`).
    pub fn create_lx_process(&self, req: &CreateLxProcessRequest<'_>) -> Result<LxProcessHandles, Error> {
        let filename_c = req.filename.map(to_ansi);
        let args_c: Vec<Vec<u8>> = req.args.iter().map(|a| to_ansi(a)).collect();
        let args_ptrs: Vec<*const i8> = args_c.iter().map(|a| a.as_ptr() as *const i8).collect();
        let cwd_w = req.cwd.map(to_wide);
        let nt_path_w = req.nt_path.map(to_wide);
        let user_w = req.username.map(to_wide);

        let mut err = LxssErrorInfo::default();
        let mut distro_id = Guid::ZERO;
        let mut instance_id = Guid::ZERO;
        let mut process: HANDLE = null_mut();
        let mut server: HANDLE = null_mut();
        let mut std_in: HANDLE = null_mut();
        let mut std_out: HANDLE = null_mut();
        let mut std_err: HANDLE = null_mut();
        let mut control: HANDLE = null_mut();
        let mut interop: HANDLE = null_mut();

        #[allow(clippy::type_complexity)]
        let hr = unsafe {
            let f: unsafe extern "system" fn(
                *mut c_void,   // this
                *const Guid,   // DistroGuid
                *const i8,     // Filename
                u32,           // CommandLineCount
                *const *const i8, // CommandLine
                *const u16,    // CurrentWorkingDirectory
                *const u16,    // NtPath
                *const u16,    // NtEnvironment
                u32,           // NtEnvironmentLength
                *const u16,    // Username
                i16,           // Columns
                i16,           // Rows
                u32,           // ConsoleHandle
                *const LxssStdHandles, // StdHandles
                u32,           // Flags
                *mut Guid,     // DistributionId
                *mut Guid,     // InstanceId
                *mut HANDLE,   // ProcessHandle
                *mut HANDLE,   // ServerHandle
                *mut HANDLE,   // StandardIn
                *mut HANDLE,   // StandardOut
                *mut HANDLE,   // StandardErr
                *mut HANDLE,   // CommunicationChannel
                *mut HANDLE,   // InteropSocket
                *mut LxssErrorInfo,
            ) -> HRESULT = std::mem::transmute(self.slot(IDX_CREATE_LX_PROCESS));
            f(
                self.ptr,
                req.distro.map_or(null(), |g| g as *const Guid),
                filename_c.as_ref().map_or(null(), |c| c.as_ptr() as *const i8),
                args_ptrs.len() as u32,
                if args_ptrs.is_empty() { null() } else { args_ptrs.as_ptr() },
                cwd_w.as_ref().map_or(null(), |w| w.as_ptr()),
                nt_path_w.as_ref().map_or(null(), |w| w.as_ptr()),
                req.environment.map_or(null(), |e| e.as_ptr()),
                req.environment.map_or(0, |e| e.len() as u32),
                user_w.as_ref().map_or(null(), |w| w.as_ptr()),
                req.columns,
                req.rows,
                req.console_handle,
                &req.std_handles,
                req.flags,
                &mut distro_id,
                &mut instance_id,
                &mut process,
                &mut server,
                &mut std_in,
                &mut std_out,
                &mut std_err,
                &mut control,
                &mut interop,
                &mut err,
            )
        };
        finish("CreateLxProcess", hr, &mut err)?;

        Ok(LxProcessHandles {
            distro_id,
            instance_id,
            process: OwnedHandle::new(process),
            server: OwnedHandle::new(server),
            std_in: OwnedHandle::new(std_in),
            std_out: OwnedHandle::new(std_out),
            std_err: OwnedHandle::new(std_err),
            control: OwnedHandle::new(control),
            interop: OwnedHandle::new(interop),
        })
    }

    /// Exports a distribution to a file handle (`ExportDistribution`).
    /// `stderr` is a write end of a pipe that receives the service's progress
    /// messages (bsdtar output).
    // The `HANDLE` arguments are opaque Win32 handle values forwarded to the
    // out-of-process COM proxy; they are never dereferenced here.
    #[allow(clippy::not_unsafe_ptr_arg_deref)]
    pub fn export_distribution(
        &self,
        guid: &Guid,
        file: HANDLE,
        stderr: HANDLE,
        flags: u32,
    ) -> Result<(), Error> {
        let mut err = LxssErrorInfo::default();
        let hr = unsafe {
            let f: unsafe extern "system" fn(
                *mut c_void,
                *const Guid,
                HANDLE,
                HANDLE,
                u32,
                *mut LxssErrorInfo,
            ) -> HRESULT = std::mem::transmute(self.slot(IDX_EXPORT_DISTRIBUTION));
            f(self.ptr, guid, file, stderr, flags, &mut err)
        };
        finish("ExportDistribution", hr, &mut err)
    }

    /// Exports a distribution to a pipe handle (`ExportDistributionPipe`).
    #[allow(clippy::not_unsafe_ptr_arg_deref)]
    pub fn export_distribution_pipe(
        &self,
        guid: &Guid,
        pipe: HANDLE,
        stderr: HANDLE,
        flags: u32,
    ) -> Result<(), Error> {
        let mut err = LxssErrorInfo::default();
        let hr = unsafe {
            let f: unsafe extern "system" fn(
                *mut c_void,
                *const Guid,
                HANDLE,
                HANDLE,
                u32,
                *mut LxssErrorInfo,
            ) -> HRESULT = std::mem::transmute(self.slot(IDX_EXPORT_DISTRIBUTION_PIPE));
            f(self.ptr, guid, pipe, stderr, flags, &mut err)
        };
        finish("ExportDistributionPipe", hr, &mut err)
    }

    /// Registers a new distribution from an archive file handle
    /// (`RegisterDistribution`). Returns the installed name and its GUID.
    #[allow(clippy::too_many_arguments, clippy::not_unsafe_ptr_arg_deref)]
    pub fn register_distribution(
        &self,
        name: Option<&str>,
        version: u32,
        file: HANDLE,
        stderr: HANDLE,
        target_directory: Option<&str>,
        flags: u32,
        vhd_size: u64,
        package_family_name: Option<&str>,
    ) -> Result<(Guid, String), Error> {
        let name_w = name.map(to_wide);
        let target_w = target_directory.map(to_wide);
        let family_w = package_family_name.map(to_wide);
        let mut err = LxssErrorInfo::default();
        let mut installed: *mut u16 = null_mut();
        let mut guid = Guid::ZERO;
        let hr = unsafe {
            let f: unsafe extern "system" fn(
                *mut c_void,
                *const u16, // DistributionName
                u32,        // Version
                HANDLE,     // FileHandle
                HANDLE,     // StderrHandle
                *const u16, // TargetDirectory
                u32,        // Flags
                u64,        // VhdSize
                *const u16, // PackageFamilyName
                *mut *mut u16, // InstalledDistributionName
                *mut LxssErrorInfo,
                *mut Guid,  // pDistroGuid
            ) -> HRESULT = std::mem::transmute(self.slot(IDX_REGISTER_DISTRIBUTION));
            f(
                self.ptr,
                name_w.as_ref().map_or(null(), |w| w.as_ptr()),
                version,
                file,
                stderr,
                target_w.as_ref().map_or(null(), |w| w.as_ptr()),
                flags,
                vhd_size,
                family_w.as_ref().map_or(null(), |w| w.as_ptr()),
                &mut installed,
                &mut err,
                &mut guid,
            )
        };
        let mut installed_name = String::new();
        unsafe {
            if !installed.is_null() {
                installed_name = from_wide_ptr(installed);
                CoTaskMemFree(installed as *mut c_void);
            }
        }
        finish("RegisterDistribution", hr, &mut err)?;
        Ok((guid, installed_name))
    }

    /// Same as [`Self::register_distribution`] for a pipe (stdin) source:
    /// `RegisterDistributionPipe`.
    #[allow(clippy::too_many_arguments, clippy::not_unsafe_ptr_arg_deref)]
    pub fn register_distribution_pipe(
        &self,
        name: Option<&str>,
        version: u32,
        pipe: HANDLE,
        stderr: HANDLE,
        target_directory: Option<&str>,
        flags: u32,
        vhd_size: u64,
        package_family_name: Option<&str>,
    ) -> Result<(Guid, String), Error> {
        let name_w = name.map(to_wide);
        let target_w = target_directory.map(to_wide);
        let family_w = package_family_name.map(to_wide);
        let mut err = LxssErrorInfo::default();
        let mut installed: *mut u16 = null_mut();
        let mut guid = Guid::ZERO;
        let hr = unsafe {
            let f: unsafe extern "system" fn(
                *mut c_void,
                *const u16,
                u32,
                HANDLE,
                HANDLE,
                *const u16,
                u32,
                u64,
                *const u16,
                *mut *mut u16,
                *mut LxssErrorInfo,
                *mut Guid,
            ) -> HRESULT = std::mem::transmute(self.slot(IDX_REGISTER_DISTRIBUTION_PIPE));
            f(
                self.ptr,
                name_w.as_ref().map_or(null(), |w| w.as_ptr()),
                version,
                pipe,
                stderr,
                target_w.as_ref().map_or(null(), |w| w.as_ptr()),
                flags,
                vhd_size,
                family_w.as_ref().map_or(null(), |w| w.as_ptr()),
                &mut installed,
                &mut err,
                &mut guid,
            )
        };
        let mut installed_name = String::new();
        unsafe {
            if !installed.is_null() {
                installed_name = from_wide_ptr(installed);
                CoTaskMemFree(installed as *mut c_void);
            }
        }
        finish("RegisterDistributionPipe", hr, &mut err)?;
        Ok((guid, installed_name))
    }

    /// Converts a distribution between WSL 1 and WSL 2 (`SetVersion`).
    #[allow(clippy::not_unsafe_ptr_arg_deref)]
    pub fn set_version(&self, guid: &Guid, version: u32, stderr: HANDLE) -> Result<(), Error> {
        let mut err = LxssErrorInfo::default();
        let hr = unsafe {
            let f: unsafe extern "system" fn(
                *mut c_void,
                *const Guid,
                u32,
                HANDLE,
                *mut LxssErrorInfo,
            ) -> HRESULT = std::mem::transmute(self.slot(IDX_SET_VERSION));
            f(self.ptr, guid, version, stderr, &mut err)
        };
        finish("SetVersion", hr, &mut err)
    }

    /// Enables or disables sparse VHD mode (`SetSparse`).
    pub fn set_sparse(&self, guid: &Guid, sparse: bool, allow_unsafe: bool) -> Result<(), Error> {
        let mut err = LxssErrorInfo::default();
        let hr = unsafe {
            let f: unsafe extern "system" fn(*mut c_void, *const Guid, u8, u8, *mut LxssErrorInfo) -> HRESULT =
                std::mem::transmute(self.slot(IDX_SET_SPARSE));
            f(self.ptr, guid, u8::from(sparse), u8::from(allow_unsafe), &mut err)
        };
        finish("SetSparse", hr, &mut err)
    }

    /// Resizes a distribution's virtual disk (`ResizeDistribution`).
    #[allow(clippy::not_unsafe_ptr_arg_deref)]
    pub fn resize_distribution(&self, guid: &Guid, output: HANDLE, new_size: u64) -> Result<(), Error> {
        let mut err = LxssErrorInfo::default();
        let hr = unsafe {
            let f: unsafe extern "system" fn(
                *mut c_void,
                *const Guid,
                HANDLE,
                u64,
                *mut LxssErrorInfo,
            ) -> HRESULT = std::mem::transmute(self.slot(IDX_RESIZE_DISTRIBUTION));
            f(self.ptr, guid, output, new_size, &mut err)
        };
        finish("ResizeDistribution", hr, &mut err)
    }

    /// Moves a distribution's files to another directory (`MoveDistribution`).
    pub fn move_distribution(&self, guid: &Guid, location: &str) -> Result<(), Error> {
        let location_w = to_wide(location);
        let mut err = LxssErrorInfo::default();
        let hr = unsafe {
            let f: unsafe extern "system" fn(*mut c_void, *const Guid, *const u16, *mut LxssErrorInfo) -> HRESULT =
                std::mem::transmute(self.slot(IDX_MOVE_DISTRIBUTION));
            f(self.ptr, guid, location_w.as_ptr(), &mut err)
        };
        finish("MoveDistribution", hr, &mut err)
    }

    /// Compacts a distribution's virtual disk (`CompactDistribution`).
    pub fn compact_distribution(&self, guid: &Guid) -> Result<(), Error> {
        let mut err = LxssErrorInfo::default();
        let hr = unsafe {
            let f: unsafe extern "system" fn(*mut c_void, *const Guid, *mut LxssErrorInfo) -> HRESULT =
                std::mem::transmute(self.slot(IDX_COMPACT_DISTRIBUTION));
            f(self.ptr, guid, &mut err)
        };
        finish("CompactDistribution", hr, &mut err)
    }

    /// Attaches a disk (physical pass-through or a VHD/VHDX file) to the
    /// WSL 2 virtual machine (`AttachDisk`).
    pub fn attach_disk(&self, disk: &str, flags: u32) -> Result<(), Error> {
        let disk_w = to_wide(disk);
        let mut err = LxssErrorInfo::default();
        let hr = unsafe {
            let f: unsafe extern "system" fn(*mut c_void, *const u16, u32, *mut LxssErrorInfo) -> HRESULT =
                std::mem::transmute(self.slot(IDX_ATTACH_DISK));
            f(self.ptr, disk_w.as_ptr(), flags, &mut err)
        };
        finish("AttachDisk", hr, &mut err)
    }

    /// Detaches a disk (`DetachDisk`). `disk == None` detaches every disk
    /// mounted by WSL. Returns `(Result, Step)`: `Result` is 0 on success or a
    /// negated Linux errno when the guest side failed.
    pub fn detach_disk(&self, disk: Option<&str>) -> Result<(i32, i32), Error> {
        let disk_w = disk.map(to_wide);
        let mut err = LxssErrorInfo::default();
        let mut result: i32 = -1;
        let mut step: i32 = 0;
        let hr = unsafe {
            let f: unsafe extern "system" fn(
                *mut c_void,
                *const u16,
                *mut i32,
                *mut i32,
                *mut LxssErrorInfo,
            ) -> HRESULT = std::mem::transmute(self.slot(IDX_DETACH_DISK));
            f(
                self.ptr,
                disk_w.as_ref().map_or(null(), |w| w.as_ptr()),
                &mut result,
                &mut step,
                &mut err,
            )
        };
        finish("DetachDisk", hr, &mut err)?;
        Ok((result, step))
    }

    /// Mounts a partition of an attached disk inside WSL 2 (`MountDisk`).
    /// `result == 0` means success and `mount_name` is the directory under
    /// `/mnt/wsl`; a non-zero `result` is a negated Linux errno.
    #[allow(clippy::too_many_arguments)]
    pub fn mount_disk(
        &self,
        disk: &str,
        flags: u32,
        partition_index: u32,
        name: Option<&str>,
        fs_type: Option<&str>,
        options: Option<&str>,
    ) -> Result<MountDiskResult, Error> {
        let disk_w = to_wide(disk);
        let name_w = name.map(to_wide);
        let type_w = fs_type.map(to_wide);
        let options_w = options.map(to_wide);
        let mut err = LxssErrorInfo::default();
        let mut result: i32 = 0;
        let mut step: i32 = 0;
        let mut mount_name: *mut u16 = null_mut();
        let hr = unsafe {
            let f: unsafe extern "system" fn(
                *mut c_void,
                *const u16,   // Disk
                u32,          // Flags
                u32,          // PartitionIndex
                *const u16,   // Name
                *const u16,   // Type
                *const u16,   // Options
                *mut i32,     // Result
                *mut i32,     // Step
                *mut *mut u16, // MountName
                *mut LxssErrorInfo,
            ) -> HRESULT = std::mem::transmute(self.slot(IDX_MOUNT_DISK));
            f(
                self.ptr,
                disk_w.as_ptr(),
                flags,
                partition_index,
                name_w.as_ref().map_or(null(), |w| w.as_ptr()),
                type_w.as_ref().map_or(null(), |w| w.as_ptr()),
                options_w.as_ref().map_or(null(), |w| w.as_ptr()),
                &mut result,
                &mut step,
                &mut mount_name,
                &mut err,
            )
        };
        let mut mount_name_str = String::new();
        unsafe {
            if !mount_name.is_null() {
                mount_name_str = from_wide_ptr(mount_name);
                CoTaskMemFree(mount_name as *mut c_void);
            }
        }
        finish("MountDisk", hr, &mut err)?;
        Ok(MountDiskResult { result, step, mount_name: mount_name_str })
    }
}

/// Result of `ILxssUserSession::MountDisk`.
#[derive(Debug, Clone, Default)]
pub struct MountDiskResult {
    /// 0 on success, otherwise a negated Linux errno (e.g. `-22` = `EINVAL`).
    pub result: i32,
    /// The mount step that failed (`LxInitCreateInstanceStep*`).
    pub step: i32,
    /// Directory name under `/mnt/wsl` on success.
    pub mount_name: String,
}

/// Converts a failed `HRESULT` + `LXSS_ERROR_INFO` into an [`Error`] and frees
/// the strings the service allocated.
fn finish(context: &'static str, hr: HRESULT, err: &mut LxssErrorInfo) -> Result<(), Error> {
    let mut message = None;
    unsafe {
        if !err.message.is_null() {
            let m = from_wide_ptr(err.message);
            if !m.is_empty() {
                message = Some(m);
            }
            CoTaskMemFree(err.message as *mut c_void);
            err.message = null_mut();
        }
        if !err.warnings.is_null() {
            CoTaskMemFree(err.warnings as *mut c_void);
            err.warnings = null_mut();
        }
    }
    if succeeded(hr) {
        Ok(())
    } else {
        Err(Error::HResult { context, hr, message })
    }
}

// Keep the layout assumptions documented in the module header honest: the
// structs below are passed straight to the service across COM.
const _: () = {
    assert!(std::mem::size_of::<LxssErrorInfo>() == 40);
    assert!(std::mem::size_of::<LxssHandleInfo>() == 8);
    assert!(std::mem::size_of::<LxssStdHandles>() == 24);
    assert!(std::mem::size_of::<LxssEnumerateInfo>() == 544);
    assert!(std::mem::size_of::<Guid>() == 16);
};
