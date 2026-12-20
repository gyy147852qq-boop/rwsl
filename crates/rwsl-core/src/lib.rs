//! Platform-independent building blocks of `rwsl` — a Rust rewrite of the
//! WSL user-space stack.
//!
//! Everything in this crate is pure Rust with no Windows dependency so it can
//! be unit-tested on any host:
//!
//! * [`guid`]     — the Win32 `GUID` layout plus the COM identifiers used to
//!   talk to the WSL service (`wslservice.exe`).
//! * [`distro`]   — the distribution model returned by the service.
//! * [`config`]   — parser for `.wslconfig` / `wsl.conf` (INI) files.
//! * [`size`]     — parsing of the human readable sizes used in `.wslconfig`.
//! * [`wslpath`]  — a native reimplementation of `wslpath` (Windows ⇄ WSL path
//!   translation), matching the behaviour of the real tool.
//! * [`manifest`] — parser for WSL's distribution manifest
//!   (`DistributionInfo.json`), used by `--list --online`.
//! * [`versions`] — locator for the compile-time version strings embedded in
//!   WSL's binaries (`--version`).

pub mod config;
pub mod distro;
pub mod guid;
pub mod manifest;
pub mod size;
pub mod versions;
pub mod wslpath;
