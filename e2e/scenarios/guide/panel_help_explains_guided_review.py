#!/usr/bin/env python3
# The Overview panel has a "How does this work?" section that explains the approach: `?` in the panel expands it, Esc
# closes the panel, and `:assisted help` opens the panel with the section expanded again. The section starts with
# "Trust calibration" and "The approach" and has a "Terms" part that defines hunk, chunk and the other words the
# panel uses. "Reading it" lists "Not looked at" with a gap before its text (the label used to fill its column).
import json
import os
from pathlib import Path

from e2e import Scenario, scenario


@scenario
def main(s: Scenario) -> None:
    s.dir.mkdir(parents=True, exist_ok=True)
    path = s.dir / "assisted.json"
    tmp = path.with_name(path.name + ".tmp")
    chunk = {
        "id": "C1",
        "title": "Greeting",
        "ranges": [
            {"file": "src/main.rs", "side": "new", "start": 2, "end": 2, "anchor_text": 'println!("hello");'},
        ],
    }
    tmp.write_text(json.dumps({"assisted_version": 1, "task": "Greet the world", "chunks": [chunk]}))
    os.replace(tmp, path)
    tui = s.open("-r", "HEAD~2..HEAD", "--assisted", str(path))
    tui.wait_for("pointers, not verdicts")  # the panel opens on load
    tui.wait_for(r"How does this work\?")
    tui.keys("?")
    tui.wait_for("Trust-Calibrated Code Review")
    tui.keys("Escape").wait_gone("pointers, not verdicts")
    tui.type(":assisted help").keys("Enter")
    tui.wait_for("Trust-Calibrated Code Review")
    tui.wait_for("Trust calibration")
    tui.wait_for("The approach")
    tui.wait_for("Terms")
    tui.wait_for("Hunk")
    tui.wait_for("a block of changed lines")
    tui.wait_for("Chunk")
    tui.wait_for("one logical part of the change")
    # A label as wide as its column still has a gap before its text ("Not looked at files ...", user report 12-02).
    tui.keys("PageDown")
    tui.wait_for(r"Not looked at +files the assistant did not examine").reject(r"Not looked atfiles")
    tui.keys("Escape").wait_gone("Trust-Calibrated Code Review")
    tui.quit()
