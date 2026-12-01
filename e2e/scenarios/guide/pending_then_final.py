#!/usr/bin/env python3
# A producer writes a file with "status": "pending" first: the header says the AI review is running (with its age), the
# Overview shows the author's notes and a "started HH:MM" row (local time). When the final file replaces it, tuicr
# says the AI review finished.
import json
import os
from datetime import datetime, timedelta, timezone
from pathlib import Path

from e2e import Scenario, repos, scenario

README = {
    "id": "C1",
    "title": "Readme tweak",
    "ranges": [{"file": "README.md", "side": "new", "start": 5, "end": 5, "anchor_text": "unstaged line"}],
}


def replace(path: Path, data: dict) -> None:
    tmp = path.with_name(path.name + ".tmp")
    tmp.write_text(json.dumps(data))
    os.replace(tmp, path)


@scenario
def main(s: Scenario) -> None:
    repo = repos.git_repo(s.dir / "repo")
    head = repos.git(repo, "rev-parse", "HEAD")
    path = repo / ".git" / "tuicr-assisted" / "since" / f"{head}.json"
    path.parent.mkdir(parents=True)
    started = datetime.now(timezone.utc) - timedelta(minutes=3, seconds=30)
    replace(
        path,
        {
            "assisted_version": 1,
            "status": "pending",
            "producer": {"name": "test", "created_at": started.strftime("%Y-%m-%dT%H:%M:%SZ")},
            "task": "Tweak the readme",
            "chunks": [],
        },
    )
    tui = s.start("-w", cwd=repo)
    tui.wait_for("assisted · AI review running \\(3 min\\)")
    tui.wait_for("Tweak the readme")  # what the file has: the author's task
    # Times are shown in the system time zone, not UTC.
    tui.expect(f"AI review running · started {started.astimezone().strftime('%H:%M')}")
    tui.expect("Overview · AI review running · model opinions, not verdicts")  # the pending file names no model
    replace(path, {"assisted_version": 1, "producer": {"name": "test"}, "task": "Tweak the readme", "chunks": [README]})
    tui.wait_for("AI review finished · 1 chunk", 15)
    tui.wait_gone("AI review running")
    tui.keys("Escape").wait_gone("model opinions")  # close the Overview that opened on the first load
    tui.quit()
