#!/usr/bin/env python3
# `Enter` on a `┄ C1 …` chunk row closes every hunk of that chunk at once (here one hunk in each of two files), and
# `Enter` again opens them all. Before, it only opened the single hunk below the row. Nothing is approved or
# un-approved by it. Asked for by the user on 12-01.
import json

from e2e import Scenario, repos, scenario


@scenario
def main(s: Scenario) -> None:
    repo = repos.fresh(s.dir / "repo")
    repos.run(repo, "git", "init", "-q", "-b", "main", str(repo))
    for name in ("one.txt", "two.txt"):
        repos.write(repo / name, "".join(f"{name} row {i}\n" for i in range(1, 31)))
    repos.git(repo, "add", "-A")
    repos.git(repo, "commit", "-qm", "base")
    for name, word in (("one.txt", "alpha"), ("two.txt", "beta")):
        path = repo / name
        lines = path.read_bytes().decode().split("\n")
        lines[14] = f"{word} CHANGED"
        repos.write(path, "\n".join(lines))
    assisted = s.dir / "assisted.json"
    assisted.write_text(json.dumps({"assisted_version": 1, "chunks": [
        {"id": "C1", "title": "Both files", "ranges": [
            {"file": "one.txt", "side": "new", "start": 15, "end": 15},
            {"file": "two.txt", "side": "new", "start": 15, "end": 15},
        ]},
    ]}))

    tui = s.start("-w", "--assisted", str(assisted), cwd=repo)
    tui.wait_for("pointers, not verdicts").keys("Escape").wait_gone("pointers, not verdicts")
    tui.keys(">").wait_for("assisted C1 1/2")
    tui.expect("alpha CHANGED").expect("beta CHANGED")
    tui.keys("k").wait_for(r"▶ +┄ C1 · Both files")  # the cursor on the chunk row
    tui.expect("0/1 approved")

    tui.keys("Enter").wait_gone("alpha CHANGED").wait_gone("beta CHANGED")
    tui.expect("C1 collapsed").expect("0/1 approved").reject(r"✓ @@")  # nothing got approved
    tui.expect(r"▶ +┄ C1 · Both files")  # the cursor stayed on the chunk row

    tui.keys("Enter").wait_for("alpha CHANGED").expect("beta CHANGED")
    tui.expect("C1 expanded").expect("0/1 approved")
    tui.quit()
