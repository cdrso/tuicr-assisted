#!/usr/bin/env python3
# `>` walks the tour: the stops of C1 in two files, then the implicit "Not in any chunk" chunk.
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


@scenario
def main(s: Scenario) -> None:
    s.dir.mkdir(parents=True, exist_ok=True)
    path = s.dir / "assisted.json"
    write_assisted(path, [C1])
    tui = s.open("-r", "HEAD~2..HEAD", "--assisted", str(path))
    tui.wait_for("assisted · not in a chunk")
    tui.wait_for("pointers, not verdicts").keys("Escape").wait_gone("pointers, not verdicts")  # the Overview panel opens on load (T7)
    tui.keys(">").wait_for("assisted C1 1/2")
    tui.keys(">").wait_for("assisted C1 2/2")
    tui.keys(">").wait_for("assisted — 1/")
    tui.quit()
