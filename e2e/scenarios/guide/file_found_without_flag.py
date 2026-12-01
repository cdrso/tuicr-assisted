#!/usr/bin/env python3
# Without --assisted, tuicr looks for the assisted-review file in the repository's own location
# (<git dir>/tuicr-assisted/since/<HEAD sha>.json for uncommitted changes). A missing file shows nothing; when the file
# appears later it loads and the Overview opens, as for an explicit file. `:assisted path` names the watched path.
import json
import os

from e2e import Scenario, repos, scenario

README = {
    "id": "C1",
    "title": "Readme tweak",
    "ranges": [{"file": "README.md", "side": "new", "start": 5, "end": 5, "anchor_text": "unstaged line"}],
}


@scenario
def main(s: Scenario) -> None:
    repo = repos.git_repo(s.dir / "repo")
    head = repos.git(repo, "rev-parse", "HEAD")
    tui = s.start("-w", cwd=repo)
    tui.wait_for("Files · 0/")
    tui.reject("assisted")  # no file, no segment, no message
    path = repo / ".git" / "tuicr-assisted" / "since" / f"{head}.json"
    path.parent.mkdir(parents=True)
    tmp = path.with_name(path.name + ".tmp")
    tmp.write_text(json.dumps({"assisted_version": 1, "chunks": [README]}))
    os.replace(tmp, path)
    tui.wait_for("assisted · not in a chunk · 0/2 approved", 15)  # C1 and the implicit chunk
    tui.wait_for("pointers, not verdicts")  # the Overview opens on the first load
    tui.cmd("assisted path").wait_for(f"tuicr-assisted/since/{head}.json")
    tui.quit()
