//! Console handling: switch the attached console into raw-VT mode for the
//! duration of a WSL process and restore it afterwards, mirroring
//! `ConsoleState` from WSL's `ConsoleState.cpp`.

use crate::handle::{open_console, OwnedHandle, RawHandle};
use crate::win32::*;

pub struct ConsoleGuard {
    conin: Option<OwnedHandle>,
    conout: Option<OwnedHandle>,
    saved_in_mode: Option<u32>,
    saved_out_mode: Option<u32>,
    saved_in_cp: Option<u32>,
    saved_out_cp: Option<u32>,
}

impl ConsoleGuard {
    /// Opens `CONIN$` / `CONOUT$` (when a console is attached) and puts them
    /// into interactive VT mode. All failures are non-fatal: without a console
    /// the guard simply does nothing.
    pub fn enter() -> ConsoleGuard {
        let mut guard = ConsoleGuard {
            conin: open_console("CONIN$"),
            conout: open_console("CONOUT$"),
            saved_in_mode: None,
            saved_out_mode: None,
            saved_in_cp: None,
            saved_out_cp: None,
        };

        unsafe {
            if let Some(h) = &guard.conin {
                let mut mode: u32 = 0;
                if GetConsoleMode(h.raw(), &mut mode) != 0 {
                    guard.saved_in_mode = Some(mode);
                    guard.saved_in_cp = Some(GetConsoleCP());
                    SetConsoleCP(CP_UTF8);
                    let new_mode = (mode | ENABLE_WINDOW_INPUT | ENABLE_VIRTUAL_TERMINAL_INPUT)
                        & !(ENABLE_ECHO_INPUT | ENABLE_INSERT_MODE | ENABLE_LINE_INPUT | ENABLE_PROCESSED_INPUT);
                    if SetConsoleMode(h.raw(), new_mode) == 0 {
                        // Very old conhost without VT input: keep line input.
                        let _ = SetConsoleMode(h.raw(), mode & !ENABLE_ECHO_INPUT);
                    }
                }
            }
            if let Some(h) = &guard.conout {
                let mut mode: u32 = 0;
                if GetConsoleMode(h.raw(), &mut mode) != 0 {
                    guard.saved_out_mode = Some(mode);
                    guard.saved_out_cp = Some(GetConsoleOutputCP());
                    SetConsoleOutputCP(CP_UTF8);
                    let new_mode = mode | ENABLE_PROCESSED_OUTPUT | ENABLE_VIRTUAL_TERMINAL_PROCESSING | DISABLE_NEWLINE_AUTO_RETURN;
                    if SetConsoleMode(h.raw(), new_mode) == 0 {
                        // DISABLE_NEWLINE_AUTO_RETURN is not supported everywhere.
                        let _ = SetConsoleMode(h.raw(), mode | ENABLE_PROCESSED_OUTPUT | ENABLE_VIRTUAL_TERMINAL_PROCESSING);
                    }
                }
            }
        }
        guard
    }

    /// Window size as `(columns, rows)` (`COORD.X`, `COORD.Y`), 80×24 fallback.
    pub fn window_size(&self) -> (i16, i16) {
        match &self.conout {
            Some(h) => size_of(h.borrow()),
            None => (80, 24),
        }
    }

    /// A copyable handle to `CONOUT$` for the resize watcher thread.
    pub fn output_handle(&self) -> Option<RawHandle> {
        self.conout.as_ref().map(|h| h.borrow())
    }

    pub fn restore(&mut self) {
        unsafe {
            if let Some(h) = &self.conin {
                if let Some(mode) = self.saved_in_mode.take() {
                    SetConsoleMode(h.raw(), mode);
                }
                if let Some(cp) = self.saved_in_cp.take() {
                    SetConsoleCP(cp);
                }
            }
            if let Some(h) = &self.conout {
                if let Some(mode) = self.saved_out_mode.take() {
                    SetConsoleMode(h.raw(), mode);
                }
                if let Some(cp) = self.saved_out_cp.take() {
                    SetConsoleOutputCP(cp);
                }
            }
        }
    }
}

impl Drop for ConsoleGuard {
    fn drop(&mut self) {
        self.restore();
    }
}

/// Reads the visible window size of a console output handle.
pub fn size_of(conout: RawHandle) -> (i16, i16) {
    let mut info = CONSOLE_SCREEN_BUFFER_INFO::default();
    let ok = unsafe { GetConsoleScreenBufferInfo(conout.raw(), &mut info) };
    if ok == 0 {
        return (80, 24);
    }
    let cols = info.srWindow.Right - info.srWindow.Left + 1;
    let rows = info.srWindow.Bottom - info.srWindow.Top + 1;
    if cols > 0 && rows > 0 {
        (cols, rows)
    } else {
        (80, 24)
    }
}
