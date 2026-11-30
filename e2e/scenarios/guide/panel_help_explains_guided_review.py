#!/usr/bin/env python3
# The Guide panel has a "How this works" section that explains the approach: `?` in the panel expands it, Esc
# closes the panel, and `:guide help` opens the panel with the section expanded again.
import json
import os
from pathlib import Path

from e2e import Scenario, scenario


@scenario
def main(s: Scenario) -> None:
    s.dir.mkdir(parents=True, exist_ok=True)
    path = s.dir / "guide.json"
    tmp = path.with_name(path.name + ".tmp")
    chunk = {
        "id": "C1",
        "title": "Greeting",
        "ranges": [
            {"file": "src/main.rs", "side": "new", "start": 2, "end": 2, "anchor_text": 'println!("hello");'},
        ],
    }
    tmp.write_text(json.dumps({"guide_version": 1, "task": "Greet the world", "chunks": [chunk]}))
    os.replace(tmp, path)
    tui = s.open("-r", "HEAD~2..HEAD", "--guide", str(path))
    tui.wait_for("model opinions, not verdicts")  # the panel opens on load
    tui.keys("?")
    tui.wait_for("Trust-Calibrated Code Review")
    tui.keys("Escape").wait_gone("model opinions")
    tui.type(":guide help").keys("Enter")
    tui.wait_for("Trust-Calibrated Code Review")
    tui.keys("Escape").wait_gone("Trust-Calibrated Code Review")
    tui.quit()
