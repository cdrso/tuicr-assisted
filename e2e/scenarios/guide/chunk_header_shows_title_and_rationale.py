#!/usr/bin/env python3
# A guide stop gets a chunk header row above its hunk header: title, risk letter with its source, stop index, and
# (on the chunk's first stop) the rationale prefixed with its source. `:guide off` removes every header row.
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
    "rationale": "Changes the greeting printed at startup.",
    "rationale_source": "author",
    "risk": {"level": "high", "source": "judge", "reasons": ["touches the entry point"]},
    "ranges": [
        {"file": "src/main.rs", "side": "new", "start": 2, "end": 2, "anchor_text": 'println!("hello");'},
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
    tui.keys(">").wait_for("guide C1 1/1")
    tui.wait_for("┄ C1 · ")
    tui.wait_for(r"risk H \(AI review\)")
    tui.wait_for("author: ")
    tui.type(":guide off").keys("Enter")
    tui.wait_gone("┄ C1")
    tui.quit()
