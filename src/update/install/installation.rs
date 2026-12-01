use std::fmt;
use std::path::{Path, PathBuf};

/// How the running executable was installed. The fork is installed with
/// Cargo, and that is the only method `tuicr-assisted update` can refresh.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InstallMethod {
    Cargo,
    /// A package manager, a downloaded binary or a build in a checkout.
    Other,
}

impl fmt::Display for InstallMethod {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Cargo => "Cargo",
            Self::Other => "a method other than Cargo",
        })
    }
}

/// A Cargo install puts the executable in `<cargo root>/bin`; the root is
/// `CARGO_HOME`, else `~/.cargo`.
pub(super) fn detect_install_method(
    executable: &Path,
    home: Option<&Path>,
    cargo_home: Option<&Path>,
) -> InstallMethod {
    let cargo_root = cargo_home
        .map(Path::to_path_buf)
        .or_else(|| home.map(|path| path.join(".cargo")));
    if cargo_root.is_some_and(|root| executable.starts_with(root.join("bin"))) {
        InstallMethod::Cargo
    } else {
        InstallMethod::Other
    }
}

/// The Cargo root, canonicalized like the executable so symlinked homes
/// (macOS `/var`, `/home` -> `/usr/home`) and Windows `\\?\` paths compare equal.
pub(super) fn canonical_cargo_root(
    home: Option<&Path>,
    cargo_home: Option<&Path>,
) -> Option<PathBuf> {
    let root = cargo_home
        .map(Path::to_path_buf)
        .or_else(|| home.map(|path| path.join(".cargo")))?;
    Some(std::fs::canonicalize(&root).unwrap_or(root))
}
