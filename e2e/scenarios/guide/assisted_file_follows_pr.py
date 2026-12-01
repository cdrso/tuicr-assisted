#!/usr/bin/env python3
# In PR mode tuicr finds the assisted-review file at <git dir>/tuicr-assisted/pr/<host>/<owner>/<repo>/<number>.json,
# and a PR reload that changes the diff re-anchors it: a chunk whose line text changed becomes unanchored instead of
# staying on the wrong line.
import json

from e2e import Scenario, repos, scenario

README = {
    "id": "C1",
    "title": "Readme line",
    "ranges": [{"file": "README.md", "side": "new", "start": 2, "end": 2, "anchor_text": "new line"}],
}


@scenario
def main(s: Scenario) -> None:
    repo = repos.pr_repo(s.dir / "repo")
    path = repo / ".git" / "tuicr-assisted" / "pr" / "github.com" / "octo" / "demo" / "1.json"
    path.parent.mkdir(parents=True)
    path.write_text(json.dumps({"assisted_version": 1, "chunks": [README]}))
    variant = s.dir / "variant"
    variant.write_text("threads_and_commits\n")
    tui = s.start("pr", "1", cwd=repo, env={"E2E_VARIANT_FILE": str(variant)})
    tui.wait_for("assisted · not in a chunk · 0/2 approved", 20)  # C1 and the implicit chunk (greet.rs)
    tui.reject("unanchored")
    variant.write_text("cumulative_refresh\n")  # same head; README.md line 2 now reads "newer line"
    tui.cmd("e")
    tui.wait_for("1 unanchored", 15)  # else: the old anchoring is drawn on the changed diff
    tui.quit()
