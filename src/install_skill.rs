//! `tuicr-assisted install-skill`: writes the producer skill that ships in this
//! repository (`skills/tuicr-assisted-trust-calibration/`) into each coding
//! agent's global skills directory.
//!
//! The runtime files are embedded in the binary, so the skill matches the
//! binary that wrote it. A target that is a symlink is left alone (the
//! maintainer links the repository folder while developing); a real directory
//! is updated in place. `tuicr-assisted update` re-runs this for every target
//! that is already a real directory.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use clap::ValueEnum;

/// Directory name of the skill inside an agent's skills directory.
pub const SKILL_NAME: &str = "tuicr-assisted-trust-calibration";

/// The skill's runtime files (not its tests or examples), by file name.
pub const SKILL_FILES: [(&str, &str); 5] = [
    (
        "SKILL.md",
        include_str!("../skills/tuicr-assisted-trust-calibration/SKILL.md"),
    ),
    (
        "judge.md",
        include_str!("../skills/tuicr-assisted-trust-calibration/judge.md"),
    ),
    (
        "judge-round.md",
        include_str!("../skills/tuicr-assisted-trust-calibration/judge-round.md"),
    ),
    (
        "assisted.py",
        include_str!("../skills/tuicr-assisted-trust-calibration/assisted.py"),
    ),
    (
        "schema.json",
        include_str!("../skills/tuicr-assisted-trust-calibration/schema.json"),
    ),
];

/// A coding agent with a global skills directory.
#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum SkillAgent {
    /// Claude Code: `~/.claude/skills/`
    Claude,
    /// Codex: `~/.codex/skills/`
    Codex,
    /// OpenCode: `~/.config/opencode/skills/` (https://opencode.ai/docs/skills/)
    Opencode,
}

impl SkillAgent {
    pub const ALL: [SkillAgent; 3] = [Self::Claude, Self::Codex, Self::Opencode];

    /// The value of `--agent` for this agent.
    pub fn name(self) -> &'static str {
        match self {
            Self::Claude => "claude",
            Self::Codex => "codex",
            Self::Opencode => "opencode",
        }
    }

    /// The agent's own directory; the agent counts as present when it exists.
    pub fn home_dir(self, home: &Path) -> PathBuf {
        match self {
            Self::Claude => home.join(".claude"),
            Self::Codex => home.join(".codex"),
            Self::Opencode => home.join(".config").join("opencode"),
        }
    }

    /// Where this agent keeps the skill.
    pub fn target(self, home: &Path) -> PathBuf {
        self.home_dir(home).join("skills").join(SKILL_NAME)
    }
}

/// What `install` did, or would do, for one file or agent.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    Wrote(PathBuf),
    WouldWrite(PathBuf),
    /// The target is a symlink, so it is left alone.
    SkippedSymlink(PathBuf),
    /// The agent was asked for with `--agent` but its home directory is missing.
    SkippedNoHome(SkillAgent, PathBuf),
}

impl Outcome {
    pub fn message(&self) -> String {
        match self {
            Self::Wrote(path) => format!("wrote {}", path.display()),
            Self::WouldWrite(path) => format!("would write {}", path.display()),
            Self::SkippedSymlink(path) => {
                format!("skipped {}: it is a symlink, left alone", path.display())
            }
            Self::SkippedNoHome(agent, dir) => {
                format!("skipped {}: {} does not exist", agent.name(), dir.display())
            }
        }
    }
}

/// Installs the skill under `home` for each of `agents` (every agent when
/// empty) whose home directory exists. With `dry_run` nothing is written.
pub fn install(home: &Path, agents: &[SkillAgent], dry_run: bool) -> io::Result<Vec<Outcome>> {
    let explicit = !agents.is_empty();
    let agents = if explicit { agents } else { &SkillAgent::ALL };
    let mut outcomes = Vec::new();
    for &agent in agents {
        let agent_home = agent.home_dir(home);
        if !agent_home.is_dir() {
            if explicit {
                outcomes.push(Outcome::SkippedNoHome(agent, agent_home));
            }
            continue;
        }
        let target = agent.target(home);
        if fs::symlink_metadata(&target).is_ok_and(|meta| meta.file_type().is_symlink()) {
            outcomes.push(Outcome::SkippedSymlink(target));
            continue;
        }
        if !dry_run {
            fs::create_dir_all(&target)?;
        }
        for (name, contents) in SKILL_FILES {
            let path = target.join(name);
            if dry_run {
                outcomes.push(Outcome::WouldWrite(path));
            } else {
                fs::write(&path, contents)?;
                outcomes.push(Outcome::Wrote(path));
            }
        }
    }
    Ok(outcomes)
}

/// The agents whose skill target is already a real directory, which is what an
/// earlier `install` leaves behind. `update` refreshes exactly these.
pub fn installed_agents(home: &Path) -> Vec<SkillAgent> {
    SkillAgent::ALL
        .into_iter()
        .filter(|agent| {
            fs::symlink_metadata(agent.target(home)).is_ok_and(|meta| meta.file_type().is_dir())
        })
        .collect()
}

/// Entry point of the subcommand: prints each outcome, one per line.
pub fn run(agents: &[SkillAgent], dry_run: bool) -> anyhow::Result<()> {
    let home = directories::BaseDirs::new()
        .map(|dirs| dirs.home_dir().to_path_buf())
        .ok_or_else(|| anyhow::anyhow!("could not determine the home directory"))?;
    let outcomes = install(&home, agents, dry_run)?;
    if outcomes.is_empty() {
        println!(
            "no agent found: none of ~/.claude, ~/.codex or ~/.config/opencode exists, nothing installed"
        );
    }
    for outcome in outcomes {
        println!("{}", outcome.message());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::TempDir;

    fn home_with(agents: &[&str]) -> TempDir {
        let home = TempDir::new().unwrap();
        for dir in agents {
            fs::create_dir_all(home.path().join(dir)).unwrap();
        }
        home
    }

    fn names(dir: &Path) -> Vec<String> {
        let mut names: Vec<String> = fs::read_dir(dir)
            .unwrap()
            .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        names.sort();
        names
    }

    const EXPECTED: [&str; 5] = [
        "SKILL.md",
        "assisted.py",
        "judge-round.md",
        "judge.md",
        "schema.json",
    ];

    #[test]
    fn writes_the_five_runtime_files_for_each_agent_home_present() {
        let home = home_with(&[".claude", ".codex"]);
        let outcomes = install(home.path(), &[], false).unwrap();
        for agent in [SkillAgent::Claude, SkillAgent::Codex] {
            let target = agent.target(home.path());
            assert_eq!(names(&target), EXPECTED, "{}", agent.name());
            for (name, contents) in SKILL_FILES {
                assert_eq!(fs::read_to_string(target.join(name)).unwrap(), contents);
                assert!(outcomes.contains(&Outcome::Wrote(target.join(name))));
            }
        }
        assert_eq!(outcomes.len(), 10);
        assert!(
            !home.path().join(".config").exists(),
            "OpenCode has no home here, so nothing is created for it"
        );
    }

    #[test]
    fn opencode_target_is_its_global_skills_directory() {
        let home = home_with(&[".config/opencode"]);
        install(home.path(), &[], false).unwrap();
        let target = home.path().join(".config/opencode/skills").join(SKILL_NAME);
        assert_eq!(names(&target), EXPECTED);
    }

    #[test]
    fn does_not_install_tests_or_examples() {
        let names: Vec<&str> = SKILL_FILES.iter().map(|(name, _)| *name).collect();
        assert!(!names.contains(&"test_assisted.py"));
        assert!(!names.iter().any(|name| name.contains("example")));
    }

    #[test]
    #[cfg(unix)]
    fn leaves_a_symlinked_target_alone() {
        let home = home_with(&[".claude", ".codex"]);
        let dev = TempDir::new().unwrap();
        let target = SkillAgent::Claude.target(home.path());
        fs::create_dir_all(target.parent().unwrap()).unwrap();
        std::os::unix::fs::symlink(dev.path(), &target).unwrap();

        let outcomes = install(home.path(), &[], false).unwrap();

        assert!(outcomes.contains(&Outcome::SkippedSymlink(target)));
        assert!(names(dev.path()).is_empty(), "wrote through the symlink");
        assert_eq!(
            names(&SkillAgent::Codex.target(home.path())),
            EXPECTED,
            "other agents are still installed"
        );
    }

    #[test]
    fn updates_an_existing_directory_in_place() {
        let home = home_with(&[".claude"]);
        let target = SkillAgent::Claude.target(home.path());
        fs::create_dir_all(&target).unwrap();
        fs::write(target.join("SKILL.md"), "stale").unwrap();
        fs::write(target.join("local-note.txt"), "mine").unwrap();

        install(home.path(), &[], false).unwrap();

        assert_eq!(
            fs::read_to_string(target.join("SKILL.md")).unwrap(),
            SKILL_FILES[0].1
        );
        assert_eq!(
            fs::read_to_string(target.join("local-note.txt")).unwrap(),
            "mine"
        );
    }

    #[test]
    fn dry_run_lists_paths_and_writes_nothing() {
        let home = home_with(&[".claude", ".codex"]);
        let outcomes = install(home.path(), &[], true).unwrap();
        assert_eq!(outcomes.len(), 10);
        assert!(
            outcomes
                .iter()
                .all(|outcome| matches!(outcome, Outcome::WouldWrite(_)))
        );
        assert!(!home.path().join(".claude/skills").exists());
        assert!(!home.path().join(".codex/skills").exists());
    }

    #[test]
    fn agent_filter_limits_the_install() {
        let home = home_with(&[".claude", ".codex"]);
        install(home.path(), &[SkillAgent::Codex], false).unwrap();
        assert!(!home.path().join(".claude/skills").exists());
        assert_eq!(names(&SkillAgent::Codex.target(home.path())), EXPECTED);
    }

    #[test]
    fn a_requested_agent_without_a_home_is_reported_not_created() {
        let home = home_with(&[".claude"]);
        let outcomes = install(home.path(), &[SkillAgent::Codex], false).unwrap();
        assert_eq!(
            outcomes,
            vec![Outcome::SkippedNoHome(
                SkillAgent::Codex,
                home.path().join(".codex")
            )]
        );
        assert!(!home.path().join(".codex").exists());
    }

    #[test]
    #[cfg(unix)]
    fn installed_agents_are_the_real_directories_only() {
        let home = home_with(&[".claude", ".codex", ".config/opencode"]);
        assert!(installed_agents(home.path()).is_empty());

        install(home.path(), &[SkillAgent::Claude], false).unwrap();
        let dev = TempDir::new().unwrap();
        let codex = SkillAgent::Codex.target(home.path());
        fs::create_dir_all(codex.parent().unwrap()).unwrap();
        std::os::unix::fs::symlink(dev.path(), codex).unwrap();

        assert_eq!(installed_agents(home.path()), vec![SkillAgent::Claude]);
    }
}
