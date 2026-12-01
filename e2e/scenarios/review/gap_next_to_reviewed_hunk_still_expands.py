#!/usr/bin/env python3
# A reviewed hunk collapses only its own side of a context gap. Marking the first hunk reviewed used to hide the whole
# gap before the second one, taking the `↑ expand` of the hunk being read with it, so the code above it could not be
# revealed. The open hunk now keeps the top-of-file gap shape (`lines hidden` + `↑ expand`); the collapsed hunk's `↓`
# side stays hidden.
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
    tui.wait_for(r"83 lines hidden").expect(r"↑ expand \(20 lines\)").expect("row hundred CHANGED")
    tui.reject(r"↓ expand")  # the reviewed hunk's own side stays hidden

    tui.keys("]").wait_for(r"▶ +@@ -97,4 \+97,4 @@").keys("k").wait_for(r"▶ +\.\.\. ↑ expand")
    tui.keys("Enter").wait_for(r"63 lines hidden").expect("row 96").expect("row 77")
    tui.reject(r"row 76").reject(r"↓ expand")
    tui.quit()
