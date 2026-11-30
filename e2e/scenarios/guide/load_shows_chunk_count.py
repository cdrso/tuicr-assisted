#!/usr/bin/env python3
# `--guide <path>` loads a review guide at startup and the header shows how many chunks it has.
import json
import os
from pathlib import Path

from e2e import Scenario, scenario


def write_guide(path: Path, chunks: list[dict]) -> None:
    tmp = path.with_name(path.name + ".tmp")
    tmp.write_text(json.dumps({"guide_version": 1, "chunks": chunks}))
    os.replace(tmp, path)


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


@scenario
def main(s: Scenario) -> None:
    s.dir.mkdir(parents=True, exist_ok=True)
    path = s.dir / "guide.json"
    write_guide(path, [MAIN, README])
    tui = s.open("-r", "HEAD~2..HEAD", "--guide", str(path))
    tui.wait_for("guide · not in a chunk · 0/3 approved")  # C1, C2 and the implicit chunk
    tui.wait_for("Files · 0/8")
    tui.keys("Escape").wait_gone("model opinions")  # the Guide panel opens on load (T7)
    tui.quit()
