#!/usr/bin/env python3
# `tuicr-assisted install-skill` writes the producer skill's five runtime files for each agent whose home exists
# (Claude Code ~/.claude, Codex ~/.codex, OpenCode ~/.config/opencode), leaves a symlinked target alone, updates an
# existing directory in place, prints each path, and `--dry-run` / `--agent` limit it.
import os

from e2e import Scenario, repos, scenario

SKILL = "tuicr-assisted-trust-calibration"
FILES = ["SKILL.md", "judge.md", "judge-round.md", "assisted.py", "schema.json"]


@scenario
def main(s: Scenario) -> None:
    home = repos.fresh(s.dir / "agents-home")
    for sub in (".claude", ".codex"):
        (home / sub).mkdir()
    env = {"HOME": str(home)}
    claude = home / ".claude/skills" / SKILL
    codex = home / ".codex/skills" / SKILL

    r = s.cli_result("install-skill", "--dry-run", env=env)
    assert r.rc == 0, f"--dry-run exited {r.rc}. Output: {r.out}"
    assert str(claude / "SKILL.md") in r.out and str(codex / "SKILL.md") in r.out, f"dry run lists no paths: {r.out}"
    assert not claude.exists() and not codex.exists(), "--dry-run wrote files"
    print("ok: --dry-run prints and writes nothing")

    r = s.cli_result("install-skill", env=env)
    assert r.rc == 0, f"install-skill exited {r.rc}. Output: {r.out}"
    for target in (claude, codex):
        for name in FILES:
            assert (target / name).is_file(), f"{target / name} was not written. Output: {r.out}"
            assert str(target / name) in r.out, f"{target / name} not printed. Output: {r.out}"
        assert not (target / "test_assisted.py").exists(), "tests must not be installed"
    assert not (home / ".config").exists(), "OpenCode has no home here but a directory was created"
    print("ok: five files for each agent whose home exists")

    (claude / "SKILL.md").write_text("stale")
    s.cli_result("install-skill", "--agent", "claude", env=env)
    assert (claude / "SKILL.md").read_text() != "stale", "an existing directory was not updated in place"
    (codex / "SKILL.md").write_text("stale")
    s.cli_result("install-skill", "--agent", "claude", env=env)
    assert (codex / "SKILL.md").read_text() == "stale", "--agent claude touched the Codex copy"
    print("ok: --agent limits, existing directories are updated")

    (codex / "SKILL.md").unlink()
    for f in codex.iterdir():
        f.unlink()
    codex.rmdir()
    dev = home / "repo-skill"
    dev.mkdir()
    os.symlink(dev, codex)
    r = s.cli_result("install-skill", env=env)
    assert r.rc == 0, r.out
    assert not any(dev.iterdir()), "a symlinked target was written through"
    assert "symlink" in r.out, f"no message about the symlink. Output: {r.out}"
    print("ok: a symlinked target is left alone")
