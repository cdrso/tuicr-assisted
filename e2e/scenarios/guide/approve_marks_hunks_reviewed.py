#!/usr/bin/env python3
# `a` approves the current guide chunk: every anchored hunk of C1 (two files) is marked reviewed, the cursor stays,
# and the message names the next chunk. The reviewed hunks reach the saved session.
import json
import os
from pathlib import Path

from e2e import Scenario, scenario


def write_guide(path: Path, chunks: list[dict]) -> None:
    tmp = path.with_name(path.name + ".tmp")
    tmp.write_text(json.dumps({"guide_version": 1, "chunks": chunks}))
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
    path = s.dir / "guide.json"
    write_guide(path, [C1, C2])
    tui = s.open("-r", "HEAD~2..HEAD", "--guide", str(path))
    tui.wait_for("guide · not in a chunk")
    tui.keys("Escape").wait_gone("model opinions")  # the Guide panel opens on load (T7)
    tui.keys(">").wait_for("guide C1 1/2")
    tui.keys("a")
    tui.wait_for("approved C1 · > for C2")
    tui.wait_for("Files · 2/8")
    tui.wait_for("guide C1 1/2")  # the cursor did not move
    tui.type(":w").keys("Enter").wait_for("Session saved|Saved")
    files = s.session().get("files") or {}
    for name in ("src/main.rs", "README.md"):
        if not files.get(name, {}).get("reviewed_hunks"):
            raise AssertionError(f"{name} has no reviewed hunk in the saved session: {list(files)}")
    tui.quit()
