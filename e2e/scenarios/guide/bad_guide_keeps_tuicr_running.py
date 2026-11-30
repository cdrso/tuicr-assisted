#!/usr/bin/env python3
# A guide that is not valid JSON never stops tuicr: the error is a message and the plain diff is still reviewable.
from e2e import Scenario, scenario


@scenario
def main(s: Scenario) -> None:
    s.dir.mkdir(parents=True, exist_ok=True)
    path = s.dir / "guide.json"
    path.write_text("{ this is not json")
    tui = s.open("-r", "HEAD~2..HEAD", "--guide", str(path))
    tui.wait_for("guide: ")
    tui.wait_for("Files · 0/8")
    assert tui.alive(), "tuicr exited because of a bad guide"
    tui.quit()
