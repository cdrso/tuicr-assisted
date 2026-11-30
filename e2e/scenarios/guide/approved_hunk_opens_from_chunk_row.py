#!/usr/bin/env python3
# In a guided review, an approved hunk collapses under its `┄ ✓ C1 …` chunk row. `Enter` on that chunk row opens the
# hunk (body and expand rows back, still approved), as `Enter` on its `✓ @@` row does; the chunk row is the first row
# of the stop, so it is where readers press it. Found by the user on a real review.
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
    guide = s.dir / "guide.json"
    guide.write_text(json.dumps({"guide_version": 1, "chunks": [
        {"id": "C1", "title": "Ten", "ranges": [{"file": "many.txt", "side": "new", "start": 10, "end": 10}]},
        {"id": "C2", "title": "Hundred", "ranges": [{"file": "many.txt", "side": "new", "start": 100, "end": 100}]},
    ]}))

    tui = s.start("-w", "--guide", str(guide), cwd=repo)
    tui.wait_for("model opinions").keys("Escape").wait_gone("model opinions")
    tui.keys(">").wait_for("guide C1 1/1")
    tui.keys("a").wait_for("approved C1").wait_gone("row ten CHANGED")
    tui.wait_for(r"▶ +✓ @@ -7,7 \+7,7 @@").reject(r"expand \(")  # collapsed, no expand rows around it
    tui.keys("k").wait_for(r"▶ +┄ ✓ C1 · Ten")  # the cursor on the chunk row
    tui.keys("Enter").wait_for("row ten CHANGED").expect(r"expand \(").expect("Hunk expanded")
    tui.expect(r"✓ @@ -7,7 \+7,7 @@").expect("1/2 approved")  # still approved
    tui.quit()
