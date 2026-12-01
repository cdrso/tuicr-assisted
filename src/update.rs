//! Version checks and installed-binary updates.

mod check;
mod install;

pub use check::{
    STARTUP_UPDATE_CHECK, UpdateCheckResult, UpdateInfo, check_for_updates, startup_check_enabled,
};
pub use install::{
    FORK_INSTALL_ARGS, FORK_REPOSITORY, InstallMethod, UpdateError, UpdateOutcome,
    fork_install_command, update_installed,
};
