#!/usr/bin/env python3
# The Guide panel opens on the first successful guide load; `j` moves to a chunk and Enter closes the panel and
# lands on that chunk's first stop. Esc and `;g` close it, `;g` opens it again.
import json
import os
from pathlib import Path

from e2e import Scenario, scenario


def write_guide(path: Path, chunks: list[dict]) -> None:
    tmp = path.with_name(path.name + ".tmp")
    tmp.write_text(
        json.dumps(
            {
                "guide_version": 1,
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
    path = s.dir / "guide.json"
    write_guide(path, [MAIN, README])
    tui = s.open("-r", "HEAD~2..HEAD", "--guide", str(path))
    tui.wait_for("model opinions, not verdicts")
    tui.wait_for("AI review by test-model")
    tui.wait_for("C2 +Docs")
    tui.keys("j", "Enter")
    tui.wait_gone("model opinions")
    tui.wait_for("guide C2 1/")
    # `;g` opens the panel again, `Esc` closes it.
    tui.keys(";g").wait_for("model opinions, not verdicts")
    tui.keys("Escape").wait_gone("model opinions")
    tui.quit()
