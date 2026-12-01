//! `tuicr-assisted update`.
//!
//! This fork is not on crates.io and has no release binaries, so the only
//! update it knows is a Cargo install from its own git repository. No code
//! path runs `cargo install tuicr`, a package manager's upgrade, or downloads
//! upstream's releases.

mod installation;

use std::fmt;
use std::path::{Path, PathBuf};
use std::process::Command;

pub use self::installation::InstallMethod;
use self::installation::{canonical_cargo_root, detect_install_method};
use crate::install_skill::{self, SkillAgent};

/// Repository the fork is installed from.
pub const FORK_REPOSITORY: &str = env!("CARGO_PKG_REPOSITORY");

/// Arguments of the `cargo` command that installs the fork.
pub const FORK_INSTALL_ARGS: [&str; 5] =
    ["install", "--git", FORK_REPOSITORY, "--locked", "--force"];

/// The command a person runs to install or update the fork by hand.
pub fn fork_install_command() -> String {
    display_command("cargo", &FORK_INSTALL_ARGS)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UpdateOutcome {
    /// The fork was installed from git and the installed skill copies refreshed.
    Updated {
        method: InstallMethod,
        refreshed: Vec<SkillAgent>,
    },
}

impl fmt::Display for UpdateOutcome {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Self::Updated { method, refreshed } = self;
        write!(f, "Updated {} through {method}.", env!("CARGO_PKG_NAME"))?;
        if !refreshed.is_empty() {
            let names: Vec<&str> = refreshed.iter().map(|agent| agent.name()).collect();
            write!(f, " Refreshed the skill for {}.", names.join(", "))?;
        }
        Ok(())
    }
}

#[derive(Debug, thiserror::Error)]
pub enum UpdateError {
    #[error("could not locate the running {name} executable: {0}", name = env!("CARGO_PKG_NAME"))]
    CurrentExecutable(#[source] std::io::Error),
    #[error(
        "this fork is installed with Cargo, not {method}; to update it run: {command}",
        command = fork_install_command()
    )]
    NotCargoInstall { method: InstallMethod },
    #[error("{detail}")]
    Command { detail: String },
}

pub fn update_installed() -> Result<UpdateOutcome, UpdateError> {
    update_with_runtime(&SystemRuntime, UpdateContext::current()?)
}

#[derive(Debug)]
struct UpdateContext {
    executable: PathBuf,
    method: InstallMethod,
    /// Agents whose skill target is a real directory: refreshed after the install.
    refresh_agents: Vec<SkillAgent>,
}

impl UpdateContext {
    fn current() -> Result<Self, UpdateError> {
        let executable = std::env::current_exe().map_err(UpdateError::CurrentExecutable)?;
        let home = directories::BaseDirs::new().map(|dirs| dirs.home_dir().to_path_buf());
        let cargo_home = std::env::var_os("CARGO_HOME").map(PathBuf::from);
        Self::resolve(&executable, home.as_deref(), cargo_home.as_deref())
    }

    /// Canonicalizes the executable and Cargo root alike, then detects the install method.
    fn resolve(
        executable: &Path,
        home: Option<&Path>,
        cargo_home: Option<&Path>,
    ) -> Result<Self, UpdateError> {
        let executable =
            std::fs::canonicalize(executable).map_err(UpdateError::CurrentExecutable)?;
        let cargo_root = canonical_cargo_root(home, cargo_home);
        let method = detect_install_method(&executable, None, cargo_root.as_deref());
        let refresh_agents = home
            .map(install_skill::installed_agents)
            .unwrap_or_default();
        Ok(Self {
            executable,
            method,
            refresh_agents,
        })
    }
}

trait UpdateRuntime {
    fn run_command(&self, program: &str, args: &[&str]) -> Result<(), UpdateError>;
}

struct SystemRuntime;

impl UpdateRuntime for SystemRuntime {
    fn run_command(&self, program: &str, args: &[&str]) -> Result<(), UpdateError> {
        let rendered = display_command(program, args);
        let status =
            Command::new(program)
                .args(args)
                .status()
                .map_err(|error| UpdateError::Command {
                    detail: format!("failed to run `{rendered}`: {error}"),
                })?;
        status.success().then_some(()).ok_or(UpdateError::Command {
            detail: format!("`{rendered}` exited with {status}"),
        })
    }
}

fn update_with_runtime(
    runtime: &impl UpdateRuntime,
    context: UpdateContext,
) -> Result<UpdateOutcome, UpdateError> {
    let method = context.method;
    if method != InstallMethod::Cargo {
        return Err(UpdateError::NotCargoInstall { method });
    }
    runtime.run_command("cargo", &FORK_INSTALL_ARGS)?;
    // The running binary is the old one: ask the freshly installed one to
    // write its own copy of the skill.
    let installed = context.executable.to_string_lossy();
    for agent in &context.refresh_agents {
        runtime.run_command(&installed, &["install-skill", "--agent", agent.name()])?;
    }
    Ok(UpdateOutcome::Updated {
        method,
        refreshed: context.refresh_agents,
    })
}

fn display_command(program: &str, args: &[&str]) -> String {
    std::iter::once(program)
        .chain(args.iter().copied())
        .collect::<Vec<_>>()
        .join(" ")
}

#[cfg(test)]
mod tests;
