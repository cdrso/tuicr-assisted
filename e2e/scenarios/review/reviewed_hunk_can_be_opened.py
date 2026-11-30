#!/usr/bin/env python3
# `R` collapses a hunk to its "✓ @@" row and hides the expand rows on both sides of it, which left no way to read the
# surrounding code without un-reviewing the hunk. `Enter` on the header of a reviewed hunk now opens it (body and
# expand rows back, `✓` and progress unchanged) and `Enter` again closes it; the reviewed mark never changes.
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
    tui.wait_for(r"@@ -97,4 \+97,4 @@").expect("lines hidden")
    tui.keys("]").wait_for(r"▶ +@@ -7,7 \+7,7 @@")  # the first hunk
    tui.keys("R").wait_gone("row ten CHANGED").wait_for(r"✓ @@ -7,7 \+7,7 @@")
    tui.wait_gone("lines hidden").reject(r"expand \(")  # reviewed hunks hide the rows next to them
    tui.expect("row hundred CHANGED")

    tui.keys("Enter").wait_for("row ten CHANGED").expect("lines hidden").expect(r"expand \(")
    tui.expect(r"✓ @@ -7,7 \+7,7 @@").expect("Files · 0/1")  # still reviewed, progress untouched
    tui.expect("Hunk expanded")

    tui.keys("Enter").wait_gone("row ten CHANGED").wait_gone("lines hidden")
    tui.expect(r"✓ @@ -7,7 \+7,7 @@").expect("Hunk collapsed")
    tui.quit()
