use std::cell::RefCell;

use tempfile::TempDir;

use super::*;

const FORK_INSTALL: &str =
    "cargo install --git https://github.com/cdrso/tuicr-assisted --locked --force";

/// Records every command instead of running it; fails the nth (1-based) when asked.
#[derive(Default)]
struct MockRuntime {
    commands: RefCell<Vec<String>>,
    fail_at: Option<usize>,
}

impl UpdateRuntime for MockRuntime {
    fn run_command(&self, program: &str, args: &[&str]) -> Result<(), UpdateError> {
        let rendered = display_command(program, args);
        self.commands.borrow_mut().push(rendered.clone());
        if self.fail_at == Some(self.commands.borrow().len()) {
            return Err(UpdateError::Command {
                detail: format!("`{rendered}` exited with 1"),
            });
        }
        Ok(())
    }
}

fn context(executable: &str, home: &str, agents: &[SkillAgent]) -> UpdateContext {
    let executable = PathBuf::from(executable);
    UpdateContext {
        method: detect_install_method(&executable, Some(Path::new(home)), None),
        executable,
        refresh_agents: agents.to_vec(),
    }
}

#[test]
fn the_fork_install_command_is_a_git_install_of_the_fork() {
    assert_eq!(fork_install_command(), FORK_INSTALL);
    assert_eq!(FORK_REPOSITORY, "https://github.com/cdrso/tuicr-assisted");
}

#[test]
fn a_cargo_install_updates_from_the_fork_repository_and_nothing_else() {
    let runtime = MockRuntime::default();
    let outcome = update_with_runtime(
        &runtime,
        context("/home/alice/.cargo/bin/tuicr-assisted", "/home/alice", &[]),
    )
    .unwrap();
    assert_eq!(*runtime.commands.borrow(), [FORK_INSTALL]);
    assert_eq!(
        outcome,
        UpdateOutcome::Updated {
            method: InstallMethod::Cargo,
            refreshed: vec![],
        }
    );
}

#[test]
fn update_then_refreshes_each_installed_skill_with_the_new_binary() {
    let runtime = MockRuntime::default();
    let outcome = update_with_runtime(
        &runtime,
        context(
            "/home/alice/.cargo/bin/tuicr-assisted",
            "/home/alice",
            &[SkillAgent::Claude, SkillAgent::Codex],
        ),
    )
    .unwrap();
    assert_eq!(
        *runtime.commands.borrow(),
        [
            FORK_INSTALL,
            "/home/alice/.cargo/bin/tuicr-assisted install-skill --agent claude",
            "/home/alice/.cargo/bin/tuicr-assisted install-skill --agent codex",
        ]
    );
    assert_eq!(
        outcome.to_string(),
        "Updated tuicr-assisted through Cargo. Refreshed the skill for claude, codex."
    );
}

#[test]
fn a_failed_install_does_not_refresh_the_skill() {
    let runtime = MockRuntime {
        fail_at: Some(1),
        ..MockRuntime::default()
    };
    let error = update_with_runtime(
        &runtime,
        context(
            "/home/alice/.cargo/bin/tuicr-assisted",
            "/home/alice",
            &[SkillAgent::Claude],
        ),
    )
    .unwrap_err();
    assert!(matches!(error, UpdateError::Command { .. }), "{error}");
    assert_eq!(runtime.commands.borrow().len(), 1);
}

#[test]
fn other_install_methods_run_nothing_and_print_the_cargo_command() {
    for executable in [
        "/opt/homebrew/Cellar/tuicr/0.30.0/bin/tuicr-assisted",
        "/home/alice/.local/share/mise/installs/github-agavra-tuicr/0.30.0/tuicr",
        "/nix/store/hash-tuicr-0.30.0/bin/tuicr",
        "/usr/bin/tuicr-assisted",
        "/home/alice/Dev/tuicr-assisted/target/release/tuicr-assisted",
        "C:/Users/alice/bin/tuicr-assisted.exe",
    ] {
        let runtime = MockRuntime::default();
        let error = update_with_runtime(
            &runtime,
            context(executable, "/home/alice", &[SkillAgent::Claude]),
        )
        .unwrap_err();
        assert!(
            runtime.commands.borrow().is_empty(),
            "{executable} ran {:?}",
            runtime.commands.borrow()
        );
        let message = error.to_string();
        assert!(message.contains("installed with Cargo"), "{message}");
        assert!(message.contains(FORK_INSTALL), "{message}");
    }
}

#[test]
fn no_update_path_names_upstream() {
    let executables = [
        "/home/alice/.cargo/bin/tuicr-assisted",
        "/opt/homebrew/Cellar/tuicr/0.30.0/bin/tuicr",
        "/nix/store/hash-tuicr-0.30.0/bin/tuicr",
        "/usr/bin/tuicr",
    ];
    for executable in executables {
        let runtime = MockRuntime::default();
        let _ = update_with_runtime(
            &runtime,
            context(executable, "/home/alice", &[SkillAgent::Opencode]),
        );
        for command in runtime.commands.borrow().iter() {
            assert!(!command.contains("agavra"), "{command}");
            assert!(
                !command.split_whitespace().any(|word| word == "tuicr"),
                "{command}"
            );
            for manager in ["brew", "mise", "nix", "pacman"] {
                assert!(!command.starts_with(manager), "{executable} ran {command}");
            }
        }
    }
}

#[test]
fn detects_cargo_installs_by_the_cargo_root() {
    let alice = Some(Path::new("/home/alice"));
    let exe = Path::new("/home/alice/.cargo/bin/tuicr-assisted");
    assert_eq!(
        detect_install_method(exe, alice, None),
        InstallMethod::Cargo
    );
    assert_eq!(
        detect_install_method(
            Path::new("/tools/cargo/bin/tuicr-assisted"),
            alice,
            Some(Path::new("/tools/cargo"))
        ),
        InstallMethod::Cargo
    );
    assert_eq!(
        detect_install_method(
            Path::new("/home/alice/.local/bin/tuicr-assisted"),
            alice,
            None
        ),
        InstallMethod::Other
    );
    assert_eq!(detect_install_method(exe, None, None), InstallMethod::Other);
}

#[cfg(unix)]
#[test]
fn a_cargo_install_behind_a_symlinked_home_is_detected() {
    let temp = TempDir::new().unwrap();
    let real = temp.path().join("real");
    std::fs::create_dir_all(real.join(".cargo/bin")).unwrap();
    std::fs::write(real.join(".cargo/bin/tuicr-assisted"), "").unwrap();
    let link = temp.path().join("linkhome");
    std::os::unix::fs::symlink(&real, &link).unwrap();

    let context =
        UpdateContext::resolve(&link.join(".cargo/bin/tuicr-assisted"), Some(&link), None).unwrap();
    assert_eq!(context.method, InstallMethod::Cargo);
}

#[test]
fn refreshes_only_agents_whose_skill_is_a_real_directory() {
    let temp = TempDir::new().unwrap();
    let home = temp.path().join("home");
    std::fs::create_dir_all(home.join(".cargo/bin")).unwrap();
    std::fs::write(home.join(".cargo/bin/tuicr-assisted"), "").unwrap();
    std::fs::create_dir_all(SkillAgent::Codex.target(&home)).unwrap();
    std::fs::create_dir_all(SkillAgent::Claude.home_dir(&home)).unwrap();

    let context =
        UpdateContext::resolve(&home.join(".cargo/bin/tuicr-assisted"), Some(&home), None).unwrap();
    assert_eq!(context.refresh_agents, vec![SkillAgent::Codex]);
}
