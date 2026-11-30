#!/usr/bin/env python3
# `>` walks the guide tour: the stops of C1 in two files, then the implicit "Not in any chunk" chunk.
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


@scenario
def main(s: Scenario) -> None:
    s.dir.mkdir(parents=True, exist_ok=True)
    path = s.dir / "guide.json"
    write_guide(path, [C1])
    tui = s.open("-r", "HEAD~2..HEAD", "--guide", str(path))
    tui.wait_for("guide · not in a chunk")
    tui.keys("Escape").wait_gone("model opinions")  # the Guide panel opens on load (T7)
    tui.keys(">").wait_for("guide C1 1/2")
    tui.keys(">").wait_for("guide C1 2/2")
    tui.keys(">").wait_for("guide — 1/")
    tui.quit()
