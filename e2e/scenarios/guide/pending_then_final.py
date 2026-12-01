#!/usr/bin/env python3
# A producer writes a file with "status": "pending" first: the header says the assistant is preparing (with its age), the
# Overview shows the author's notes and a "started HH:MM" row (local time). When the final file replaces it, tuicr
# says it is ready.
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
    tui.wait_for("assisted · preparing \\(3 min\\)")
    tui.wait_for("Tweak the readme")  # what the file has: the author's task
    # Times are shown in the system time zone, not UTC.
    tui.expect(f"preparing · started {started.astimezone().strftime('%H:%M')}")
    tui.expect("Overview · preparing · pointers, not verdicts")  # the pending file names no model
    replace(path, {"assisted_version": 1, "producer": {"name": "test"}, "task": "Tweak the readme", "chunks": [README]})
    tui.wait_for("assisted review: ready · 1 chunk", 15)
    tui.wait_gone("preparing")
    tui.keys("Escape").wait_gone("pointers, not verdicts")  # close the Overview that opened on the first load
    tui.quit()
