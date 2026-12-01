#!/usr/bin/env python3
# In an assisted review, an approved hunk collapses under its `┄ ✓ C2 …` chunk row. `Enter` on that chunk row opens the
# hunk (body and its `↓` row back, still approved); the chunk row is the first row of the stop, so it is where readers
# press it. Found by the user on a real review. Since T17 the key opens the whole chunk (here a chunk of one hunk) and
# the message names the chunk (`C2 expanded`); chunk_row_toggles_whole_chunk.py pins the several-hunk case.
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
        {"id": "C1", "title": "Hundred", "ranges": [{"file": "many.txt", "side": "new", "start": 100, "end": 100}]},
        {"id": "C2", "title": "Ten", "ranges": [{"file": "many.txt", "side": "new", "start": 10, "end": 10}]},
    ]}))

    tui = s.start("-w", "--assisted", str(assisted), cwd=repo)
    tui.wait_for("pointers, not verdicts").keys("Escape").wait_gone("pointers, not verdicts")
    # `a` moves on to the next open chunk, so the chunk approved here is the last of the tour (C2, the earlier hunk
    # in the file) while C1 stays open: the cursor stays on C2's collapsed hunk and the file stays open.
    tui.keys(">").wait_for("assisted C1 1/1").keys(">").wait_for("assisted C2 1/1")
    tui.keys("a").wait_for("approved C2 · C1 still open").wait_gone("row ten CHANGED")
    tui.wait_for(r"▶ +✓ @@ -7,7 \+7,7 @@").reject(r"↓ expand")  # its own `↓` row is gone
    tui.keys("k").wait_for(r"▶ +┄ ✓ C2 · Ten")  # the cursor on the chunk row
    tui.keys("Enter").wait_for("row ten CHANGED").expect(r"↓ expand").expect("C2 expanded")
    tui.expect(r"✓ @@ -7,7 \+7,7 @@").expect("1/2 approved")  # still approved
    tui.quit()
