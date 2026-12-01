#!/usr/bin/env python3
# `a` on a chunk approves it and moves the cursor to the next unapproved chunk of the tour (its first unreviewed
# stop, as `Enter` on it in the Overview panel does), and the message says so. Before, the cursor stayed on the
# approved stop, its hunks collapsed around it and the view jumped somewhere the reader had to search from.
# User report 12-01: "when i press a on a hunk, it should take me to the next one on the tour".
import json

from e2e import Scenario, repos, scenario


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
    assisted.write_text(json.dumps({"assisted_version": 1, "chunks": [
        {"id": "C1", "title": "Ten", "ranges": [{"file": "many.txt", "side": "new", "start": 10, "end": 10}]},
        {"id": "C2", "title": "Hundred", "ranges": [{"file": "many.txt", "side": "new", "start": 100, "end": 100}]},
    ]}))

    tui = s.start("-w", "--assisted", str(assisted), cwd=repo)
    tui.wait_for("pointers, not verdicts").keys("Escape").wait_gone("pointers, not verdicts")
    tui.keys(">").wait_for("assisted C1 1/1")
    tui.keys("a").wait_for("approved C1 · now at C2")
    # The cursor row (`▶`) is C2's hunk header or its chunk row, and C2's code is on screen.
    tui.wait_for(r"▶ +(┄ C2 · Hundred|@@ -97,4 \+97,4 @@)").expect("row hundred CHANGED")
    tui.expect("assisted C2 1/1")
    tui.quit()
