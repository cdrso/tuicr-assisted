#!/usr/bin/env python3
# An assisted-review file that is not valid JSON never stops tuicr: the error is a message and the plain diff is
# still reviewable.
from e2e import Scenario, scenario


@scenario
def main(s: Scenario) -> None:
    s.dir.mkdir(parents=True, exist_ok=True)
    path = s.dir / "assisted.json"
    path.write_text("{ this is not json")
    tui = s.open("-r", "HEAD~2..HEAD", "--assisted", str(path))
    tui.wait_for("assisted review: ")
    tui.wait_for("Files · 0/8")
    assert tui.alive(), "tuicr exited because of a bad assisted-review file"
    tui.quit()
