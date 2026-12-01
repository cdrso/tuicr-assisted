#!/usr/bin/env python3
# Moving along the tour (`>`, `<`, `a`'s move to the next chunk, `Enter` on a chunk in the Overview) never opens a
# collapsed hunk: the cursor lands on the hunk's `@@` row and the code stays hidden. `Enter` on that row opens it.
# Before, a stop that was reviewed or folded was opened first, so a hunk the reader had just approved and closed
# came back open the next time the tour passed it.
# User report 12-02: "when i do > or < it should take me between hunks but not uncollapse collapsed ones, i find
# this confusing".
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
    tui.keys(">").wait_for("assisted C1 1/1").expect("row ten CHANGED")
    tui.keys("a").wait_for("approved C1 · now at C2").wait_gone("row ten CHANGED")
    tui.expect("row hundred CHANGED")
    # Back to C1: its hunk is approved and closed, and stays closed. The cursor is on its `✓ @@` row.
    tui.keys("<").wait_for("assisted C1 1/1")
    tui.wait_for(r"▶ +✓ @@ -7,7 \+7,7 @@").reject("row ten CHANGED")
    # `>` and `<` again, past the open hunk and back: still closed.
    tui.keys(">").wait_for("assisted C2 1/1").keys("<").wait_for("assisted C1 1/1")
    tui.wait_for(r"▶ +✓ @@ -7,7 \+7,7 @@").reject("row ten CHANGED")
    # `Enter` on the header opens it.
    tui.keys("Enter").wait_for("row ten CHANGED").expect("Hunk expanded")
    tui.quit()
