//! RAII wrapper around a Win32 `HANDLE` plus blocking read/write helpers that
//! work for pipes, files, console handles and the sockets handed out by the
//! WSL service.

use std::io;

use crate::win32::*;

fn read_raw(h: HANDLE, buf: &mut [u8]) -> io::Result<usize> {
    let mut n: DWORD = 0;
    let ok = unsafe { ReadFile(h, buf.as_mut_ptr() as *mut _, buf.len() as DWORD, &mut n, std::ptr::null_mut()) };
    if ok == 0 {
        let e = unsafe { GetLastError() };
        // ERROR_BROKEN_PIPE (109) / ERROR_HANDLE_EOF (38) → clean EOF
        if e == 109 || e == 38 {
            return Ok(0);
        }
        return Err(io::Error::from_raw_os_error(e as i32));
    }
    Ok(n as usize)
}

fn write_raw(h: HANDLE, mut buf: &[u8]) -> io::Result<()> {
    while !buf.is_empty() {
        let mut n: DWORD = 0;
        let ok = unsafe { WriteFile(h, buf.as_ptr() as *const _, buf.len() as DWORD, &mut n, std::ptr::null_mut()) };
        if ok == 0 {
            let e = unsafe { GetLastError() };
            return Err(io::Error::from_raw_os_error(e as i32));
        }
        if n == 0 {
            return Err(io::Error::new(io::ErrorKind::WriteZero, "WriteFile wrote 0 bytes"));
        }
        buf = &buf[n as usize..];
    }
    Ok(())
}

/// A borrowed (non-owning) handle that can be copied into relay threads.
#[derive(Clone, Copy)]
pub struct RawHandle(HANDLE);

// A handle value is just a kernel object reference; it is safe to share.
unsafe impl Send for RawHandle {}
unsafe impl Sync for RawHandle {}

impl RawHandle {
    pub fn new(raw: HANDLE) -> Option<Self> {
        if raw.is_null() || raw == INVALID_HANDLE_VALUE {
            None
        } else {
            Some(RawHandle(raw))
        }
    }

    pub fn raw(&self) -> HANDLE {
        self.0
    }

    /// Blocking `ReadFile`. Returns `Ok(0)` on EOF / broken pipe.
    pub fn read(&self, buf: &mut [u8]) -> io::Result<usize> {
        read_raw(self.0, buf)
    }

    /// Blocking `WriteFile` of the whole buffer.
    pub fn write_all(&self, buf: &[u8]) -> io::Result<()> {
        write_raw(self.0, buf)
    }
}

/// An owned Win32 handle; `CloseHandle` runs on drop.
pub struct OwnedHandle(HANDLE);

// Handles are kernel object references; moving them across threads is sound.
unsafe impl Send for OwnedHandle {}
unsafe impl Sync for OwnedHandle {}

impl OwnedHandle {
    /// Wraps a raw handle; `None` for NULL / `INVALID_HANDLE_VALUE`.
    pub fn new(raw: HANDLE) -> Option<Self> {
        if raw.is_null() || raw == INVALID_HANDLE_VALUE {
            None
        } else {
            Some(OwnedHandle(raw))
        }
    }

    pub fn raw(&self) -> HANDLE {
        self.0
    }

    /// Borrow as a copyable handle for relay threads.
    pub fn borrow(&self) -> RawHandle {
        RawHandle(self.0)
    }

    /// Relinquishes ownership; the caller becomes responsible for closing.
    pub fn into_raw(self) -> HANDLE {
        let h = self.0;
        std::mem::forget(self);
        h
    }

    /// Blocking `ReadFile`. Returns `Ok(0)` on EOF / broken pipe.
    pub fn read(&self, buf: &mut [u8]) -> io::Result<usize> {
        read_raw(self.0, buf)
    }

    /// Blocking `WriteFile` of the whole buffer.
    pub fn write_all(&self, buf: &[u8]) -> io::Result<()> {
        write_raw(self.0, buf)
    }
}

impl Drop for OwnedHandle {
    fn drop(&mut self) {
        unsafe {
            CloseHandle(self.0);
        }
    }
}

/// Opens `CONIN$` or `CONOUT$` for read/write (as WSL's `ConsoleState` does).
pub fn open_console(name: &str) -> Option<OwnedHandle> {
    let wide: Vec<u16> = name.encode_utf16().chain(std::iter::once(0)).collect();
    let h = unsafe {
        CreateFileW(
            wide.as_ptr(),
            GENERIC_READ | GENERIC_WRITE,
            FILE_SHARE_READ | FILE_SHARE_WRITE,
            std::ptr::null_mut(),
            OPEN_EXISTING,
            0,
            std::ptr::null_mut(),
        )
    };
    OwnedHandle::new(h)
}

/// True when `h` is an interactive console handle (not a pipe or file).
pub fn is_console_handle(h: &RawHandle) -> bool {
    let h = h.raw();
    if h.is_null() || h == INVALID_HANDLE_VALUE {
        return false;
    }
    let mut mode: DWORD = 0;
    unsafe { GetConsoleMode(h, &mut mode) != 0 }
}

/// Returns a non-owning view of one of the process standard handles.
pub fn std_handle(which: u32) -> Option<RawHandle> {
    RawHandle::new(unsafe { GetStdHandle(which) })
}
