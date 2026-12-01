#!/usr/bin/env python3
# A round-2 assisted-review file (the agent fixed something after the first review) shows what changed: the Overview
# header reads `round 2 · 1 changed · 1 unchanged`, the changed chunk's tour row carries a `changed` marker, its chunk
# header row ends in `changed since round 1`, and a finding the fix resolved shows as `resolved since round 1`.
# `>` with no tour bookmark (the file just loaded) goes to the first stop the reviewer has not reviewed, here the
# changed chunk, not to C1 which was approved in round 1 and carried over unchanged. Before, round 2 files were
# displayed like round 1, and a resolved finding without `line` failed the whole load with `missing field line`.
import json
import os
from pathlib import Path

from e2e import Scenario, repos, scenario


def replace(path: Path, data: dict) -> None:
    tmp = path.with_name(path.name + ".tmp")
    tmp.write_text(json.dumps(data))
    os.replace(tmp, path)


def chunk(cid: str, title: str, line: int, **extra: object) -> dict:
    return {"id": cid, "title": title, "ranges": [{"file": "many.txt", "side": "new", "start": line, "end": line}], **extra}


@scenario
def main(s: Scenario) -> None:
    repo = repos.fresh(s.dir / "repo")
    repos.run(repo, "git", "init", "-q", "-b", "main", str(repo))
    many = repo / "many.txt"
    repos.write(many, "".join(f"row {i}\n" for i in range(1, 101)))
    repos.git(repo, "add", "-A")
    repos.git(repo, "commit", "-qm", "base")
    lines = many.read_bytes().decode().split("\n")
    for i, w in ((10, "ten"), (100, "hundred")):
        lines[i - 1] = f"row {w} CHANGED"
    repos.write(many, "\n".join(lines))
    assisted = s.dir / "assisted.json"
    replace(assisted, {"assisted_version": 1, "chunks": [chunk("C1", "Ten", 10), chunk("C2", "Hundred", 100)]})

    tui = s.start("-w", "--assisted", str(assisted), cwd=repo)
    tui.wait_for("pointers, not verdicts").keys("Escape").wait_gone("pointers, not verdicts")
    tui.keys(">").wait_for("assisted C1 1/1").keys("a").wait_for("approved C1")  # round 1: C1 approved

    # Round 2: C1 carried over unchanged, C2 changed by the fix. F1 (a finding on C2) is resolved; F2 is resolved
    # and its code is gone, so it has no line.
    replace(assisted, {
        "assisted_version": 1,
        "round": 2,
        "chunks": [chunk("C1", "Ten", 10, delta="unchanged"), chunk("C2", "Hundred", 100, delta="changed")],
        "findings": [
            {"id": "F1", "level": "review", "title": "Fixed the off-by-one", "file": "many.txt", "line": 100,
             "status": "resolved"},
            {"id": "F2", "level": "attention", "title": "Removed dead branch", "file": "gone.txt", "status": "resolved"},
        ],
    })
    tui.cmd("assisted reload")  # re-read now rather than wait for the watcher
    tui.cmd("assisted")  # bare `:assisted` opens the Overview
    tui.wait_for("round 2 · 1 changed · 1 unchanged", 15)
    tui.expect(r"C2 +changed +Hundred").expect(r"C1 +Ten")
    tui.reject("unanchored")  # F2 is history, not a problem
    tui.keys("Escape").wait_gone("pointers, not verdicts")
    tui.keys("g", "g")  # the top of the diff: not on a stop, and the reload cleared the tour bookmark
    tui.keys(">").wait_for("assisted C2 1/1")
    tui.expect("┄ C2 · Hundred.*changed since round 1")
    tui.expect("✓ resolved since round 1 · Fixed the off-by-one")
    tui.quit()
