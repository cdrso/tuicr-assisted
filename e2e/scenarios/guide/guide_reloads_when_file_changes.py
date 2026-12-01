#!/usr/bin/env python3
# The assisted-review file is re-read when it changes; a half-written file keeps the previous one and says so.
import json
import os
from pathlib import Path

from e2e import Scenario, scenario

MAIN = {
    "id": "C1",
    "title": "Greeting",
    "ranges": [{"file": "src/main.rs", "side": "new", "start": 2, "end": 2, "anchor_text": 'println!("hello");'}],
}
README = {
    "id": "C2",
    "title": "Docs",
    "ranges": [{"file": "README.md", "side": "new", "start": 4, "end": 4, "anchor_text": "second line"}],
}


def replace(path: Path, text: str) -> None:
    tmp = path.with_name(path.name + ".tmp")
    tmp.write_text(text)
    os.replace(tmp, path)


def assisted(chunks: list[dict]) -> str:
    return json.dumps({"assisted_version": 1, "chunks": chunks})


@scenario
def main(s: Scenario) -> None:
    s.dir.mkdir(parents=True, exist_ok=True)
    path = s.dir / "assisted.json"
    replace(path, assisted([MAIN]))
    tui = s.open("-r", "HEAD~2..HEAD", "--assisted", str(path))
    tui.wait_for("not in a chunk · 0/2 approved")
    replace(path, assisted([MAIN, README]))
    tui.wait_for("not in a chunk · 0/3 approved", 15)
    replace(path, assisted([MAIN, README])[:30])
    tui.wait_for("reload failed", 15)
    tui.expect("not in a chunk · 0/3 approved")
    replace(path, assisted([README]))
    tui.wait_for("not in a chunk · 0/2 approved", 15)
    tui.wait_for("pointers, not verdicts").keys("Escape").wait_gone("pointers, not verdicts")  # the Overview panel opens on load (T7)
    tui.quit()
