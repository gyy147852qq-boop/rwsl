//! Distribution model returned by the WSL service (`LXSS_ENUMERATE_INFO`).

use crate::guid::Guid;

/// The distribution is the default one (`LXSS_ENUMERATE_FLAGS_DEFAULT`).
pub const ENUMERATE_FLAG_DEFAULT: u32 = 0x1;

/// `LXSS_DISTRO_FLAGS_*` — persistent per-distribution flags stored by the service.
pub const DISTRO_FLAG_ENABLE_INTEROP: u32 = 0x1;
pub const DISTRO_FLAG_APPEND_NT_PATH: u32 = 0x2;
pub const DISTRO_FLAG_ENABLE_DRIVE_MOUNTING: u32 = 0x4;
pub const DISTRO_FLAG_VM_MODE: u32 = 0x8;

/// `LxssDistributionState` from `wslservice.idl`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DistroState {
    Invalid,
    Installed,
    Running,
    Installing,
    Uninstalling,
    Converting,
    Exporting,
    Compacting,
    Unknown(u32),
}

impl DistroState {
    pub fn from_raw(raw: u32) -> Self {
        match raw {
            0 => DistroState::Invalid,
            1 => DistroState::Installed,
            2 => DistroState::Running,
            3 => DistroState::Installing,
            4 => DistroState::Uninstalling,
            5 => DistroState::Converting,
            6 => DistroState::Exporting,
            7 => DistroState::Compacting,
            other => DistroState::Unknown(other),
        }
    }

    /// The label `wsl.exe --list --verbose` prints for this state.
    pub fn label(&self) -> &'static str {
        match self {
            DistroState::Running => "Running",
            DistroState::Installing => "Installing",
            DistroState::Uninstalling => "Uninstalling",
            DistroState::Converting => "Converting",
            DistroState::Exporting => "Exporting",
            DistroState::Compacting => "Compacting",
            _ => "Stopped",
        }
    }
}

/// One entry of `ILxssUserSession::EnumerateDistributions`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DistroInfo {
    pub guid: Guid,
    pub name: String,
    pub state: DistroState,
    /// WSL version: 1 or 2.
    pub version: u32,
    /// `LXSS_ENUMERATE_FLAGS_*` (bit 0 = this is the default distribution).
    pub flags: u32,
}

impl DistroInfo {
    pub fn is_default(&self) -> bool {
        self.flags & ENUMERATE_FLAG_DEFAULT != 0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn state_labels_match_wsl() {
        assert_eq!(DistroState::from_raw(1).label(), "Stopped");
        assert_eq!(DistroState::from_raw(2).label(), "Running");
        assert_eq!(DistroState::from_raw(3).label(), "Installing");
        assert_eq!(DistroState::from_raw(5).label(), "Converting");
        assert_eq!(DistroState::from_raw(99).label(), "Stopped");
        assert_eq!(DistroState::from_raw(99), DistroState::Unknown(99));
    }

    #[test]
    fn default_flag() {
        let info = DistroInfo {
            guid: Guid::ZERO,
            name: "Ubuntu".into(),
            state: DistroState::Running,
            version: 2,
            flags: ENUMERATE_FLAG_DEFAULT,
        };
        assert!(info.is_default());
    }
}
