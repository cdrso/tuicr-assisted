#!/usr/bin/env python3
# The Overview panel opens on the first successful load; `j` moves to a chunk and Enter closes the panel and
# lands on that chunk's first stop. Esc and `;o` close it, `;o` opens it again.
import json
import os
from pathlib import Path

from e2e import Scenario, scenario


def write_assisted(path: Path, chunks: list[dict]) -> None:
    tmp = path.with_name(path.name + ".tmp")
    tmp.write_text(
        json.dumps(
            {
                "assisted_version": 1,
                "task": "Greet the world",
                "producer": {"model": "test-model", "created_at": "2026-01-02T13:40:00Z", "duration_s": 74},
                "chunks": chunks,
            }
        )
    )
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
    path = s.dir / "assisted.json"
    write_assisted(path, [MAIN, README])
    tui = s.open("-r", "HEAD~2..HEAD", "--assisted", str(path))
    tui.wait_for("pointers, not verdicts")
    tui.wait_for("prepared by test-model")
    tui.wait_for("C2 +Docs")
    tui.wait_for("priority +hunks +findings")  # the Tour column header
    tui.keys("j", "Enter")
    tui.wait_gone("pointers, not verdicts")
    tui.wait_for("assisted C2 1/")
    # `;o` opens the panel again, `Esc` closes it.
    tui.keys(";o").wait_for("pointers, not verdicts")
    tui.keys("Escape").wait_gone("pointers, not verdicts")
    tui.quit()
