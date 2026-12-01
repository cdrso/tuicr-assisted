#!/usr/bin/env python3
# `p` copies the assistant finding at the cursor into the reviewer's own comment: the normal comment editor opens
# pre-filled with the finding, saving makes an ordinary user comment, and only that comment reaches the saved
# session and the export (findings never do on their own).
import json
import os
from pathlib import Path

from e2e import Scenario, grep, scenario

TITLE = "Greeting drops the name"
SCENARIO = "A caller passing a name still sees the fixed greeting."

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
    "title": TITLE,
    "failure_scenario": SCENARIO,
    "file": "src/main.rs",
    "side": "new",
    "line": 2,
    "anchor_text": 'println!("hello");',
    "source": "judge",
}


@scenario
def main(s: Scenario) -> None:
    clipboard = s.fake_clipboard()
    s.dir.mkdir(parents=True, exist_ok=True)
    path = s.dir / "assisted.json"
    tmp = path.with_name(path.name + ".tmp")
    tmp.write_text(json.dumps({"assisted_version": 1, "chunks": [C1], "findings": [F1]}))
    os.replace(tmp, path)
    tui = s.open("-r", "HEAD~2..HEAD", "--assisted", str(path))
    tui.wait_for("assisted · not in a chunk")
    tui.wait_for("pointers, not verdicts").keys("Escape").wait_gone("pointers, not verdicts")
    tui.keys("f").wait_for(r"▶ +2 .*println!")
    tui.keys("p").wait_for("^ COMMENT ")
    tui.wait_for(f"{TITLE} — {SCENARIO}")  # the editor is pre-filled with the finding
    tui.keys("Enter")
    tui.save()
    comments = s.session_comments()
    assert comments == [f"{TITLE} — {SCENARIO}"], f"the saved session lacks the promoted comment: {comments}"
    tui.cmd("clip")
    clip = clipboard.text()
    assert grep(rf"^1\. `src/main\.rs:2` - {TITLE} — {SCENARIO}$", clip), f"the export lacks the comment:\n{clip}"
    tui.quit()
