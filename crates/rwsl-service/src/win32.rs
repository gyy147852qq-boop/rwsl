//! Minimal hand-written Win32 / COM FFI bindings.
//!
//! `rwsl` intentionally has **zero crate dependencies** — it only links against
//! the Windows system DLLs (`ole32`, `kernel32`, `advapi32`, `version`, `ws2_32`,
//! `wininet`), so the whole workspace builds offline with nothing but the Rust
//! toolchain.

#![allow(non_snake_case, clippy::upper_case_acronyms)]

use core::ffi::c_void;

use rwsl_core::guid::Guid;

pub type HRESULT = i32;
pub type HANDLE = *mut c_void;
pub type HKEY = *mut c_void;
pub type BOOL = i32;
pub type DWORD = u32;
pub type ULONG = u32;
pub type LPCWSTR = *const u16;
pub type LPWSTR = *mut u16;
pub type SOCKET = usize;
/// `HPCON` from `consoleapi.h`
pub type HPCON = *mut c_void;

pub const S_OK: HRESULT = 0;

/// `HRESULT_FROM_WIN32`
pub fn hresult_from_win32(e: u32) -> HRESULT {
    if e == 0 {
        0
    } else {
        ((e & 0xFFFF) | 0x8007_0000) as i32
    }
}

pub fn succeeded(hr: HRESULT) -> bool {
    hr >= 0
}

pub fn failed(hr: HRESULT) -> bool {
    hr < 0
}

// ---------------------------------------------------------------------------
// constants
// ---------------------------------------------------------------------------

pub const COINIT_MULTITHREADED: u32 = 0x0;
pub const CLSCTX_LOCAL_SERVER: u32 = 0x4;
/// `RPC_C_IMP_LEVEL_IMPERSONATE`
pub const RPC_C_IMP_LEVEL_IMPERSONATE: u32 = 3;
/// `EOAC_STATIC_CLOAKING` / `EOAC_DYNAMIC_CLOAKING`
pub const EOAC_STATIC_CLOAKING: u32 = 0x20;
pub const EOAC_DYNAMIC_CLOAKING: u32 = 0x40;

pub const REGDB_E_CLASSNOTREG: HRESULT = 0x8004_0154u32 as HRESULT;
pub const CO_E_SERVER_EXEC_FAILURE: HRESULT = 0x8008_0005u32 as HRESULT;

pub const STD_INPUT_HANDLE: u32 = -10i32 as u32;
pub const STD_OUTPUT_HANDLE: u32 = -11i32 as u32;
pub const STD_ERROR_HANDLE: u32 = -12i32 as u32;

pub const INVALID_HANDLE_VALUE: HANDLE = -1isize as HANDLE;

pub const CP_UTF8: u32 = 65001;

pub const GENERIC_READ: u32 = 0x8000_0000;
pub const GENERIC_WRITE: u32 = 0x4000_0000;
pub const FILE_SHARE_READ: u32 = 0x1;
pub const FILE_SHARE_WRITE: u32 = 0x2;
pub const FILE_SHARE_DELETE: u32 = 0x4;
pub const CREATE_ALWAYS: u32 = 2;
pub const OPEN_EXISTING: u32 = 3;
pub const FILE_ATTRIBUTE_NORMAL: u32 = 0x80;
pub const FILE_TYPE_PIPE: u32 = 3;
pub const ERROR_FILE_NOT_FOUND: u32 = 2;
pub const ERROR_PATH_NOT_FOUND: u32 = 3;
pub const ERROR_ACCESS_DENIED: u32 = 5;
pub const ERROR_ALREADY_EXISTS: u32 = 183;
pub const ERROR_ELEVATION_REQUIRED: u32 = 740;

// Named pipe client for `--debug-shell`
pub const SECURITY_SQOS_PRESENT: u32 = 0x0010_0000;

// Tokens (advapi32)
pub const TOKEN_QUERY: u32 = 0x0008;
pub const TOKEN_USER_CLASS: u32 = 1;
pub const TOKEN_ELEVATION_CLASS: u32 = 20;

// Process creation (Windows interop from inside WSL 2)
pub const HANDLE_FLAG_INHERIT: u32 = 0x1;
pub const STARTF_USESTDHANDLES: u32 = 0x100;
pub const CREATE_UNICODE_ENVIRONMENT: u32 = 0x0000_0400;
pub const CREATE_NO_WINDOW: u32 = 0x0800_0000;
pub const EXTENDED_STARTUPINFO_PRESENT: u32 = 0x0008_0000;

// Pseudo console (ConPTY) — Windows 10 1809+
/// `PROC_THREAD_ATTRIBUTE_PSEUDOCONSOLE` = `ProcThreadAttributeValue(22, FALSE, TRUE, FALSE)`
pub const PROC_THREAD_ATTRIBUTE_PSEUDOCONSOLE: usize = 0x0002_0016;
pub const ERROR_INSUFFICIENT_BUFFER: u32 = 122;

// AF_HYPERV / Hyper-V sockets (hvsocket.h)
pub const AF_HYPERV: i32 = 34;
pub const SOCK_STREAM: i32 = 1;
pub const HV_PROTOCOL_RAW: i32 = 1;
pub const WSA_FLAG_OVERLAPPED: u32 = 0x01;
pub const SD_SEND: i32 = 1;
pub const WSAECONNRESET: i32 = 10054;
pub const WSAESHUTDOWN: i32 = 10058;

// Console modes
pub const ENABLE_PROCESSED_INPUT: u32 = 0x0001;
pub const ENABLE_LINE_INPUT: u32 = 0x0002;
pub const ENABLE_ECHO_INPUT: u32 = 0x0004;
pub const ENABLE_WINDOW_INPUT: u32 = 0x0008;
pub const ENABLE_PROCESSED_OUTPUT: u32 = 0x0001;
pub const ENABLE_VIRTUAL_TERMINAL_PROCESSING: u32 = 0x0004;
pub const DISABLE_NEWLINE_AUTO_RETURN: u32 = 0x0008;
pub const ENABLE_VIRTUAL_TERMINAL_INPUT: u32 = 0x0200;
pub const ENABLE_INSERT_MODE: u32 = 0x0020;

pub const WAIT_OBJECT_0: u32 = 0;
pub const WAIT_TIMEOUT: u32 = 0x102;
pub const INFINITE: u32 = 0xFFFF_FFFF;

// Registry
pub const HKEY_CURRENT_USER: HKEY = 0x8000_0001usize as HKEY;
pub const HKEY_LOCAL_MACHINE: HKEY = 0x8000_0002usize as HKEY;
pub const KEY_READ: u32 = 0x20019;
pub const KEY_QUERY_VALUE: u32 = 0x0001;
pub const KEY_SET_VALUE: u32 = 0x0002;
pub const KEY_WOW64_64KEY: u32 = 0x0100;
pub const REG_SZ: u32 = 1;
pub const REG_BINARY: u32 = 3;
pub const REG_DWORD: u32 = 4;
pub const REG_MULTI_SZ: u32 = 7;
pub const ERROR_SUCCESS: i32 = 0;
pub const ERROR_MORE_DATA: i32 = 234;
pub const ERROR_NO_MORE_ITEMS: i32 = 259;

// ---------------------------------------------------------------------------
// structures
// ---------------------------------------------------------------------------

#[repr(C)]
#[derive(Debug, Default, Clone, Copy)]
pub struct COORD {
    pub X: i16,
    pub Y: i16,
}

#[repr(C)]
#[derive(Debug, Default, Clone, Copy)]
pub struct SMALL_RECT {
    pub Left: i16,
    pub Top: i16,
    pub Right: i16,
    pub Bottom: i16,
}

#[repr(C)]
#[derive(Debug, Default, Clone, Copy)]
pub struct CONSOLE_SCREEN_BUFFER_INFO {
    pub dwSize: COORD,
    pub dwCursorPosition: COORD,
    pub wAttributes: u16,
    pub srWindow: SMALL_RECT,
    pub dwMaximumWindowSize: COORD,
}

/// `SID_AND_ATTRIBUTES` from `winnt.h`.
#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct SID_AND_ATTRIBUTES {
    pub Sid: *mut c_void,
    pub Attributes: u32,
}

/// `TOKEN_USER` from `winnt.h`.
#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct TOKEN_USER {
    pub User: SID_AND_ATTRIBUTES,
}

/// `TOKEN_ELEVATION` from `winnt.h`.
#[repr(C)]
#[derive(Debug, Default, Clone, Copy)]
pub struct TOKEN_ELEVATION {
    pub TokenIsElevated: u32,
}

/// `SOCKADDR_HV` from `hvsocket.h`.
#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct SOCKADDR_HV {
    pub Family: u16,
    pub Reserved: u16,
    pub VmId: Guid,
    pub ServiceId: Guid,
}

/// `STARTUPINFOW` from `processthreadsapi.h`.
#[repr(C)]
#[derive(Debug)]
pub struct STARTUPINFOW {
    pub cb: u32,
    pub lpReserved: LPWSTR,
    pub lpDesktop: LPWSTR,
    pub lpTitle: LPWSTR,
    pub dwX: u32,
    pub dwY: u32,
    pub dwXSize: u32,
    pub dwYSize: u32,
    pub dwXCountChars: u32,
    pub dwYCountChars: u32,
    pub dwFillAttribute: u32,
    pub dwFlags: u32,
    pub wShowWindow: u16,
    pub cbReserved2: u16,
    pub lpReserved2: *mut u8,
    pub hStdInput: HANDLE,
    pub hStdOutput: HANDLE,
    pub hStdError: HANDLE,
}

/// `STARTUPINFOEXW` from `processthreadsapi.h`.
#[repr(C)]
#[derive(Debug)]
pub struct STARTUPINFOEXW {
    pub StartupInfo: STARTUPINFOW,
    pub lpAttributeList: *mut c_void,
}

/// `PROCESS_INFORMATION` from `processthreadsapi.h`.
#[repr(C)]
#[derive(Debug, Default)]
pub struct PROCESS_INFORMATION {
    pub hProcess: HANDLE,
    pub hThread: HANDLE,
    pub dwProcessId: u32,
    pub dwThreadId: u32,
}

// ---------------------------------------------------------------------------
// ole32 — COM
// ---------------------------------------------------------------------------

#[link(name = "ole32")]
extern "system" {
    pub fn CoInitializeEx(pvReserved: *mut c_void, dwCoInit: u32) -> HRESULT;
    pub fn CoUninitialize();
    pub fn CoCreateInstance(
        rclsid: *const Guid,
        pUnkOuter: *mut c_void,
        dwClsContext: u32,
        riid: *const Guid,
        ppv: *mut *mut c_void,
    ) -> HRESULT;
    pub fn CoInitializeSecurity(
        pSecDesc: *mut c_void,
        cAuthSvc: i32,
        asAuthSvc: *mut c_void,
        pReserved1: *mut c_void,
        dwAuthnLevel: u32,
        dwImpLevel: u32,
        pAuthList: *mut c_void,
        dwCapabilities: u32,
        pReserved3: *mut c_void,
    ) -> HRESULT;
    pub fn CoTaskMemFree(pv: *mut c_void);
}

// ---------------------------------------------------------------------------
// kernel32
// ---------------------------------------------------------------------------

#[link(name = "kernel32")]
extern "system" {
    pub fn GetStdHandle(nStdHandle: u32) -> HANDLE;
    pub fn ReadFile(
        hFile: HANDLE,
        lpBuffer: *mut c_void,
        nNumberOfBytesToRead: DWORD,
        lpNumberOfBytesRead: *mut DWORD,
        lpOverlapped: *mut c_void,
    ) -> BOOL;
    pub fn WriteFile(
        hFile: HANDLE,
        lpBuffer: *const c_void,
        nNumberOfBytesToWrite: DWORD,
        lpNumberOfBytesWritten: *mut DWORD,
        lpOverlapped: *mut c_void,
    ) -> BOOL;
    pub fn GetConsoleMode(hConsoleHandle: HANDLE, lpMode: *mut DWORD) -> BOOL;
    pub fn SetConsoleMode(hConsoleHandle: HANDLE, dwMode: DWORD) -> BOOL;
    pub fn GetConsoleScreenBufferInfo(
        hConsoleOutput: HANDLE,
        lpConsoleScreenBufferInfo: *mut CONSOLE_SCREEN_BUFFER_INFO,
    ) -> BOOL;
    pub fn GetConsoleCP() -> u32;
    pub fn GetConsoleOutputCP() -> u32;
    pub fn SetConsoleCP(wCodePageID: u32) -> BOOL;
    pub fn SetConsoleOutputCP(wCodePageID: u32) -> BOOL;
    pub fn FreeConsole() -> BOOL;
    pub fn AttachConsole(dwProcessId: u32) -> BOOL;
    pub fn GetLastError() -> u32;
    pub fn CloseHandle(hObject: HANDLE) -> BOOL;
    pub fn LocalFree(hMem: *mut c_void) -> *mut c_void;
    pub fn WaitForSingleObject(hHandle: HANDLE, dwMilliseconds: DWORD) -> DWORD;
    pub fn CreateEventW(
        lpEventAttributes: *mut c_void,
        bManualReset: BOOL,
        bInitialState: BOOL,
        lpName: LPCWSTR,
    ) -> HANDLE;
    pub fn SetEvent(hEvent: HANDLE) -> BOOL;
    pub fn GetCurrentProcess() -> HANDLE;
    pub fn GetCurrentProcessId() -> DWORD;
    pub fn GetExitCodeProcess(hProcess: HANDLE, lpExitCode: *mut DWORD) -> BOOL;
    pub fn GetCurrentDirectoryW(nBufferLength: DWORD, lpBuffer: LPWSTR) -> DWORD;
    pub fn GetEnvironmentStringsW() -> *mut u16;
    pub fn FreeEnvironmentStringsW(penv: *mut u16) -> BOOL;
    pub fn ExpandEnvironmentStringsW(lpSrc: LPCWSTR, lpDst: LPWSTR, nSize: DWORD) -> DWORD;
    pub fn MultiByteToWideChar(
        CodePage: u32,
        dwFlags: u32,
        lpMultiByteStr: *const i8,
        cbMultiByte: i32,
        lpWideCharStr: *mut u16,
        cchWideChar: i32,
    ) -> i32;
    pub fn WideCharToMultiByte(
        CodePage: u32,
        dwFlags: u32,
        lpWideCharStr: *const u16,
        cchWideChar: i32,
        lpMultiByteStr: *mut i8,
        cbMultiByte: i32,
        lpDefaultChar: *const i8,
        lpUsedDefaultChar: *mut BOOL,
    ) -> i32;
    pub fn CreateFileW(
        lpFileName: LPCWSTR,
        dwDesiredAccess: u32,
        dwShareMode: u32,
        lpSecurityAttributes: *mut c_void,
        dwCreationDisposition: u32,
        dwFlagsAndAttributes: u32,
        hTemplateFile: HANDLE,
    ) -> HANDLE;
    pub fn GetUserDefaultUILanguage() -> u16;
    pub fn TerminateProcess(hProcess: HANDLE, uExitCode: u32) -> BOOL;
    pub fn GetFileType(hFile: HANDLE) -> u32;
    pub fn CreatePipe(
        hReadPipe: *mut HANDLE,
        hWritePipe: *mut HANDLE,
        lpPipeAttributes: *mut c_void,
        nSize: u32,
    ) -> BOOL;
    pub fn DeleteFileW(lpFileName: LPCWSTR) -> BOOL;
    pub fn CreateDirectoryW(lpPathName: LPCWSTR, lpSecurityAttributes: *mut c_void) -> BOOL;
    pub fn RemoveDirectoryW(lpPathName: LPCWSTR) -> BOOL;
    pub fn GetFullPathNameW(
        lpFileName: LPCWSTR,
        nBufferLength: u32,
        lpBuffer: LPWSTR,
        lpFilePart: *mut *mut u16,
    ) -> u32;
    pub fn DeviceIoControl(
        hDevice: HANDLE,
        dwIoControlCode: u32,
        lpInBuffer: *const c_void,
        nInBufferSize: u32,
        lpOutBuffer: *mut c_void,
        nOutBufferSize: u32,
        lpBytesReturned: *mut u32,
        lpOverlapped: *mut c_void,
    ) -> BOOL;
    pub fn SetHandleInformation(hObject: HANDLE, dwMask: u32, dwFlags: u32) -> BOOL;
    pub fn CreateProcessW(
        lpApplicationName: LPCWSTR,
        lpCommandLine: LPWSTR,
        lpProcessAttributes: *mut c_void,
        lpThreadAttributes: *mut c_void,
        bInheritHandles: BOOL,
        dwCreationFlags: u32,
        lpEnvironment: *mut c_void,
        lpCurrentDirectory: LPCWSTR,
        lpStartupInfo: *mut STARTUPINFOW,
        lpProcessInformation: *mut PROCESS_INFORMATION,
    ) -> BOOL;
    pub fn InitializeProcThreadAttributeList(
        lpAttributeList: *mut c_void,
        dwAttributeCount: DWORD,
        dwFlags: DWORD,
        lpSize: *mut usize,
    ) -> BOOL;
    pub fn UpdateProcThreadAttribute(
        lpAttributeList: *mut c_void,
        dwFlags: DWORD,
        Attribute: usize,
        lpValue: *mut c_void,
        cbSize: usize,
        lpPreviousValue: *mut c_void,
        lpReturnSize: *mut usize,
    ) -> BOOL;
    pub fn DeleteProcThreadAttributeList(lpAttributeList: *mut c_void);
    pub fn CreatePseudoConsole(
        size: COORD,
        hInput: HANDLE,
        hOutput: HANDLE,
        dwFlags: DWORD,
        phPC: *mut HPCON,
    ) -> HRESULT;
    pub fn ResizePseudoConsole(hPC: HPCON, size: COORD) -> HRESULT;
    pub fn ClosePseudoConsole(hPC: HPCON);
}

// ---------------------------------------------------------------------------
// advapi32 — registry
// ---------------------------------------------------------------------------

#[link(name = "advapi32")]
extern "system" {
    pub fn RegOpenKeyExW(
        hKey: HKEY,
        lpSubKey: LPCWSTR,
        ulOptions: u32,
        samDesired: u32,
        phkResult: *mut HKEY,
    ) -> i32;
    pub fn RegEnumKeyExW(
        hKey: HKEY,
        dwIndex: u32,
        lpName: LPWSTR,
        lpcchName: *mut u32,
        lpReserved: *mut u32,
        lpClass: LPWSTR,
        lpcchClass: *mut u32,
        lpftLastWriteTime: *mut c_void,
    ) -> i32;
    pub fn RegQueryValueExW(
        hKey: HKEY,
        lpValueName: LPCWSTR,
        lpReserved: *mut u32,
        lpType: *mut u32,
        lpData: *mut u8,
        lpcbData: *mut u32,
    ) -> i32;
    pub fn RegSetValueExW(
        hKey: HKEY,
        lpValueName: LPCWSTR,
        Reserved: u32,
        dwType: u32,
        lpData: *const u8,
        cbData: u32,
    ) -> i32;
    pub fn RegCloseKey(hKey: HKEY) -> i32;
    pub fn OpenProcessToken(
        ProcessHandle: HANDLE,
        DesiredAccess: u32,
        TokenHandle: *mut HANDLE,
    ) -> BOOL;
    pub fn GetTokenInformation(
        TokenHandle: HANDLE,
        TokenInformationClass: u32,
        TokenInformation: *mut c_void,
        TokenInformationLength: u32,
        ReturnLength: *mut u32,
    ) -> BOOL;
    pub fn ConvertSidToStringSidW(Sid: *mut c_void, StringSid: *mut LPWSTR) -> BOOL;
}

// ---------------------------------------------------------------------------
// version — reading the file version of WSL's kernel image
// ---------------------------------------------------------------------------

#[link(name = "version")]
extern "system" {
    pub fn GetFileVersionInfoSizeW(lptstrFilename: LPCWSTR, lpdwHandle: *mut u32) -> u32;
    pub fn GetFileVersionInfoW(
        lptstrFilename: LPCWSTR,
        dwHandle: u32,
        dwLen: u32,
        lpData: *mut c_void,
    ) -> BOOL;
    pub fn VerQueryValueW(
        pBlock: *const c_void,
        lpSubBlock: LPCWSTR,
        lplpBuffer: *mut *mut c_void,
        puLen: *mut u32,
    ) -> BOOL;
}

/// `VS_FIXEDFILEINFO` from `verrsrc.h`.
#[repr(C)]
#[derive(Debug, Default, Clone, Copy)]
pub struct VS_FIXEDFILEINFO {
    pub dwSignature: u32,
    pub dwStrucVersion: u32,
    pub dwFileVersionMS: u32,
    pub dwFileVersionLS: u32,
    pub dwProductVersionMS: u32,
    pub dwProductVersionLS: u32,
    pub dwFileFlagsMask: u32,
    pub dwFileFlags: u32,
    pub dwFileOS: u32,
    pub dwFileType: u32,
    pub dwFileSubtype: u32,
    pub dwFileDateMS: u32,
    pub dwFileDateLS: u32,
}

// ---------------------------------------------------------------------------
// ws2_32 ? Winsock. WSL hands its std handles (stdin/stdout/stderr/control/
// interop) back as `system_handle(sh_socket)` outputs; the RPC runtime
// marshals those with Winsock, which must be initialised in this process
// first, exactly like wsl.exe does with `WSAStartup(MAKEWORD(2, 2))`.
// ---------------------------------------------------------------------------

#[link(name = "ws2_32")]
extern "system" {
    pub fn WSAStartup(wVersionRequested: u16, lpWSAData: *mut c_void) -> i32;
    pub fn WSACleanup() -> i32;
    pub fn WSASocketW(
        af: i32,
        s_type: i32,
        protocol: i32,
        lpProtocolInfo: *mut c_void,
        g: u32,
        dwFlags: u32,
    ) -> SOCKET;
    pub fn bind(s: SOCKET, name: *const c_void, namelen: i32) -> i32;
    pub fn connect(s: SOCKET, name: *const c_void, namelen: i32) -> i32;
    pub fn send(s: SOCKET, buf: *const i8, len: i32, flags: i32) -> i32;
    pub fn recv(s: SOCKET, buf: *mut i8, len: i32, flags: i32) -> i32;
    pub fn closesocket(s: SOCKET) -> i32;
    pub fn shutdown(s: SOCKET, how: i32) -> i32;
    pub fn WSAGetLastError() -> i32;
}

// ---------------------------------------------------------------------------
// wininet — HTTPS download of the distribution manifest (`--list --online`).
// WSL itself also uses WinINet/WinHTTP, so this picks up the system proxy
// configuration (INTERNET_OPEN_TYPE_PRECONFIG) just like wsl.exe.
// ---------------------------------------------------------------------------

pub type HINTERNET = *mut c_void;

pub const INTERNET_OPEN_TYPE_PRECONFIG: u32 = 0;
pub const INTERNET_FLAG_RELOAD: u32 = 0x8000_0000;
pub const INTERNET_FLAG_NO_UI: u32 = 0x0000_0200;
pub const INTERNET_FLAG_NO_CACHE_WRITE: u32 = 0x0400_0000;
pub const INTERNET_OPTION_CONNECT_TIMEOUT: u32 = 2;
pub const INTERNET_OPTION_SEND_TIMEOUT: u32 = 4;
pub const INTERNET_OPTION_RECEIVE_TIMEOUT: u32 = 5;

#[link(name = "wininet")]
extern "system" {
    pub fn InternetOpenW(
        lpszAgent: LPCWSTR,
        dwAccessType: u32,
        lpszProxy: LPCWSTR,
        lpszProxyBypass: LPCWSTR,
        dwFlags: u32,
    ) -> HINTERNET;
    pub fn InternetOpenUrlW(
        hInternet: HINTERNET,
        lpszUrl: LPCWSTR,
        lpszHeaders: LPCWSTR,
        dwHeadersLength: u32,
        dwFlags: u32,
        dwContext: usize,
    ) -> HINTERNET;
    pub fn InternetReadFile(
        hFile: HINTERNET,
        lpBuffer: *mut u8,
        dwNumberOfBytesToRead: u32,
        lpdwNumberOfBytesRead: *mut u32,
    ) -> BOOL;
    pub fn InternetCloseHandle(hInternet: HINTERNET) -> BOOL;
    pub fn InternetSetOptionW(
        hInternet: HINTERNET,
        dwOption: u32,
        lpBuffer: *mut c_void,
        dwBufferLength: u32,
    ) -> BOOL;
}
