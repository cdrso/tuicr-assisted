#!/usr/bin/env python3
# An AI review finding shows as read-only rows directly under the diff line it points at; `:assisted findings`
# hides and shows them, and `f` moves the cursor to the finding's line.
import json
import os
from pathlib import Path

from e2e import Scenario, scenario


def write_assisted(path: Path, chunks: list[dict], findings: list[dict]) -> None:
    tmp = path.with_name(path.name + ".tmp")
    tmp.write_text(json.dumps({"assisted_version": 1, "chunks": chunks, "findings": findings}))
    os.replace(tmp, path)


C1 = {
    "id": "C1",
    "title": "Greeting",
    "ranges": [
        {"file": "src/main.rs", "side": "new", "start": 2, "end": 2, "anchor_text": 'println!("hello");'},
    ],
}
F1 = {
    "id": "F1",
    "level": "attention",
    "category": "bug",
    "title": "Greeting drops the name",
    "failure_scenario": "A caller passing a name still sees the fixed greeting.",
    "file": "src/main.rs",
    "side": "new",
    "line": 2,
    "anchor_text": 'println!("hello");',
    "source": "judge",
}


@scenario
def main(s: Scenario) -> None:
    s.dir.mkdir(parents=True, exist_ok=True)
    path = s.dir / "assisted.json"
    write_assisted(path, [C1], [F1])
    tui = s.open("-r", "HEAD~2..HEAD", "--assisted", str(path))
    tui.wait_for("assisted · not in a chunk")
    tui.keys("Escape").wait_gone("model opinions")
    tui.keys(">").wait_for("assisted C1 1/1")  # src/main.rs is below the fold until the tour reaches it
    tui.wait_for("▲ AI review flagged")
    tui.wait_for("bug · Greeting drops the name")
    tui.type(":assisted findings").keys("Enter")
    tui.wait_gone("AI review flagged")
    tui.type(":assisted findings").keys("Enter")
    tui.wait_for("▲ AI review flagged")
    tui.keys("f")
    tui.wait_for(r"▶ +2 .*println!")
    tui.quit()
