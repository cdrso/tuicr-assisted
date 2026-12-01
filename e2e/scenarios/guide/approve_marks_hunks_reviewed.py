#!/usr/bin/env python3
# `a` approves the current chunk: every anchored hunk of C1 (two files) is marked reviewed, the cursor moves to
# the next open chunk (T16) and the message names it. The reviewed hunks reach the saved session.
import json
import os
from pathlib import Path

from e2e import Scenario, scenario


def write_assisted(path: Path, chunks: list[dict]) -> None:
    tmp = path.with_name(path.name + ".tmp")
    tmp.write_text(json.dumps({"assisted_version": 1, "chunks": chunks}))
    os.replace(tmp, path)


C1 = {
    "id": "C1",
    "title": "Greeting and docs",
    "ranges": [
        {"file": "src/main.rs", "side": "new", "start": 2, "end": 2, "anchor_text": 'println!("hello");'},
        {"file": "README.md", "side": "new", "start": 4, "end": 4, "anchor_text": "second line"},
    ],
}
C2 = {
    "id": "C2",
    "title": "Second chunk",
    "ranges": [{"file": "src/lib.rs"}],
}


@scenario
def main(s: Scenario) -> None:
    s.dir.mkdir(parents=True, exist_ok=True)
    path = s.dir / "assisted.json"
    write_assisted(path, [C1, C2])
    tui = s.open("-r", "HEAD~2..HEAD", "--assisted", str(path))
    tui.wait_for("assisted · not in a chunk")
    tui.wait_for("pointers, not verdicts").keys("Escape").wait_gone("pointers, not verdicts")  # the Overview panel opens on load (T7)
    tui.keys(">").wait_for("assisted C1 1/2")
    tui.keys("a")
    tui.wait_for("approved C1 · now at C2")
    tui.wait_for("Files · 2/8")
    tui.wait_for("assisted C2 1/1")  # the cursor moved on to C2
    tui.type(":w").keys("Enter").wait_for("Session saved|Saved")
    files = s.session().get("files") or {}
    for name in ("src/main.rs", "README.md"):
        if not files.get(name, {}).get("reviewed_hunks"):
            raise AssertionError(f"{name} has no reviewed hunk in the saved session: {list(files)}")
    tui.quit()
