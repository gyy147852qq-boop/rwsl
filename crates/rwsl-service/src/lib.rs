//! Windows-side implementation of `rwsl`: a native Rust client for the WSL
//! service (`wslservice.exe`).
//!
//! Instead of spawning `wsl.exe`, this crate talks to the service directly
//! through its COM interface `ILxssUserSession` (see `com.rs`), exactly the
//! way `wsl.exe` does:
//!
//! ```text
//!   CoCreateInstance(CLSID_LxssUserSession, ILxssUserSession)
//!        │
//!        ├─ EnumerateDistributions / GetDistributionConfiguration / …
//!        ├─ TerminateDistribution / Shutdown / SetDefaultDistribution
//!        └─ CreateLxProcess ──►  process in the distro (WSL2: inside the VM)
//!                                   │  stdio via socket handles
//!                                   │  exit code via interop channel messages
//! ```
//!
//! The crate is Windows-only; on other platforms it compiles to an empty
//! crate so that `cargo test -p rwsl-core` keeps working everywhere.

#![cfg(windows)]
#![allow(clippy::missing_safety_doc)]

pub mod com;
pub mod console;
pub mod debug_shell;
pub mod error;
pub mod handle;
pub mod interop;
pub mod launch;
pub mod online;
pub mod registry;
pub mod strings;
pub mod transfer;
pub mod version;
pub mod win32;

pub use com::{CreateLxProcessRequest, DistroConfig, LxProcessHandles, UserSession};
pub use launch::{launch, LaunchRequest};
