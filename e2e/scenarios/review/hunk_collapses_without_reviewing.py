#!/usr/bin/env python3
# `Enter` on the `@@` row of any hunk, reviewed or not, closes or opens it without touching its reviewed mark: before,
# it only worked on reviewed hunks, so there was no way to fold a hunk away while reading without marking it done.
# A collapsed unreviewed hunk keeps its plain `@@` row (no `✓`) and the progress counter stays put. Asked for by the
# user on 12-01.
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

    tui = s.start(cwd=repo)
    tui.wait_for("Unstaged changes").keys("Enter").wait_for(r"many\.txt")
    tui.wait_for(r"@@ -97,4 \+97,4 @@").expect("row ten CHANGED")
    tui.keys("]").wait_for(r"▶ +@@ -7,7 \+7,7 @@")  # the first hunk, not reviewed

    tui.keys("Enter").wait_gone("row ten CHANGED").expect("Hunk collapsed")
    tui.expect(r"@@ -7,7 \+7,7 @@").reject(r"✓ @@ -7,7").expect("Files · 0/1")  # no `✓`, progress untouched
    tui.expect("row hundred CHANGED")  # the other hunk stays open

    tui.keys("Enter").wait_for("row ten CHANGED").expect("Hunk expanded")
    tui.reject(r"✓ @@").expect("Files · 0/1")
    tui.quit()
