//! `rwsl` — the WSL command line, rewritten in Rust.
//!
//! The command-line grammar follows `wsl.exe`: options come first and the
//! first non-option token starts the Linux command (`rwsl -d Ubuntu ls -la`
//! and `rwsl -d Ubuntu -- ls -la` are equivalent). Everything else lives in
//! [`app`] (Windows-only) and [`cli`] (pure parser, unit-testable anywhere).

mod cli;

#[cfg(windows)]
mod app;

#[cfg(windows)]
fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    std::process::exit(app::run(&args));
}

#[cfg(not(windows))]
fn main() {
    eprintln!("rwsl talks to the WSL service over COM and requires Windows 10 2004+ / Windows 11.");
    std::process::exit(1);
}
