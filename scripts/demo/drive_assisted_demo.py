#!/usr/bin/env python3
"""Drive the tuicr assisted-review README demo inside a pseudo-terminal.

Intended to run under asciinema (see record-assisted-demo.sh). The fixture repository
comes from setup-assisted-fixture.sh: the agent's change is uncommitted and a pending
assisted-review file is in place. The story, with no model calls:

  1. tuicr-assisted -w opens on the pending file (task, summary, claims, "AI review running").
  2. The finished round 1 file is swapped in (atomic rename); the tour appears.
  3. Enter on the high-risk chunk, p copies a finding into a comment, a approves.
  4. :q!, then the agent's fix is applied, round 2 is written, tuicr-assisted -w again:
     the round 2 markers, the regression finding (F8) and the false reply (F9).

The pacing helpers (OutputCapture, sleep_and_drain, send_keys, send_text, expect) come
from drive_demo.py, the upstream demo driver, so the cast has the same timing behaviour.
"""

from __future__ import annotations

import argparse
import contextlib
import os
import shutil
import subprocess
import sys
import time
from pathlib import Path

try:
    import pexpect  # ty: ignore[unresolved-import] - only needed to record the demo, not installed in CI
except ImportError as exc:  # pragma: no cover
    raise SystemExit("error: missing Python module 'pexpect'. Install it with: python3 -m pip install pexpect") from exc

sys.path.insert(0, str(Path(__file__).resolve().parent))
from drive_demo import OutputCapture, expect, send_keys, send_text, sleep_and_drain  # noqa: E402

ROOT = Path(__file__).resolve().parents[2]
ASSISTED_PY = ROOT / "skills" / "tuicr-assisted-trust-calibration" / "assisted.py"

SHELL_PROMPT = "\x1b[1;36m~/code/minibank\x1b[0m \x1b[2mon\x1b[0m \x1b[1;35mmain\x1b[0m \x1b[1;32m❯\x1b[0m "
COMMENT_1 = "# after your agent's change: ask it for an assisted review"
COMMENT_2 = '# the agent fixes it and replies "#1: balance now checked first", "#2: added a test for the daily limit"'


def parse_args() -> argparse.Namespace:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--tuicr", required=True, help="Path to the tuicr binary")
    parser.add_argument("--fixture", required=True, help="Path to the repository from setup-assisted-fixture.sh")
    parser.add_argument(
        "--assisted-fixture",
        default=str(ROOT / "scripts" / "demo" / "assisted-fixture"),
        help="Directory with repo-fix/, round1.json and round2.json",
    )
    parser.add_argument("--cols", type=int, default=144, help="PTY columns")
    parser.add_argument("--rows", type=int, default=38, help="PTY rows")
    parser.add_argument("--typing-delay", type=float, default=0.018)
    parser.add_argument("--step-delay", type=float, default=0.6)
    return parser.parse_args()


def shell_line(capture: OutputCapture, text: str, delay: float, first: bool = False) -> None:
    """Print a fake prompt and visibly type TEXT. A comment line is typed but not run."""
    capture.write(("" if first else "\r\n") + SHELL_PROMPT)
    capture.flush()
    time.sleep(0.45)
    for ch in text:
        capture.write(ch)
        capture.flush()
        time.sleep(delay)
    capture.write("\r\n")
    capture.flush()
    time.sleep(0.25)


def watched_path(fixture: Path) -> Path:
    out = subprocess.run(
        ["python3", "-I", str(ASSISTED_PY), "location", "--repo", str(fixture), "-w"],
        check=True,
        text=True,
        capture_output=True,
    )
    return Path(out.stdout.strip())


def replace_atomically(src: Path, dest: Path) -> None:
    tmp = dest.with_name(dest.name + ".tmp")
    shutil.copyfile(src, tmp)
    os.rename(tmp, dest)


def apply_tree(tree: Path, repo: Path) -> None:
    """Make the working tree equal to TREE (the agent's fix), leaving .git alone."""
    for path in sorted(repo.rglob("*"), reverse=True):
        if ".git" in path.relative_to(repo).parts:
            continue
        if path.is_file():
            path.unlink()
        elif path.is_dir() and not any(path.iterdir()):
            path.rmdir()
    shutil.copytree(tree, repo, dirs_exist_ok=True)


def start_tuicr(args: argparse.Namespace, env: dict, capture: OutputCapture) -> pexpect.spawn:
    # stderr goes to /dev/null so the tuicr-session / tuicr-summary markers do not
    # land in the shell part of the cast.
    child = pexpect.spawn(
        "/bin/sh",
        ["-c", 'exec "$0" "$@" 2>/dev/null', str(Path(args.tuicr).resolve()),
         "-w", "--theme", "tokyo-night-storm", "--no-update-check"],
        cwd=args.fixture,
        env=env,
        dimensions=(args.rows, args.cols),
        encoding="utf-8",
        codec_errors="replace",
        timeout=30,
    )
    child.logfile_read = capture
    return child


def goto_first_chunk(child: pexpect.spawn, step: float) -> None:
    """In the Overview: move the cursor up to the first row, then down to C1, and open it."""
    for _ in range(10):
        send_keys(child, "k", 0.04)
    send_keys(child, "j", step)
    sleep_and_drain(child, step)
    send_keys(child, "\r", step)


def main() -> int:
    args = parse_args()
    fixture = Path(args.fixture).resolve()
    args.fixture = str(fixture)
    assisted = Path(args.assisted_fixture).resolve()
    target = watched_path(fixture)
    step = args.step_delay

    env = os.environ.copy()
    env.setdefault("TERM", "xterm-256color")
    env.setdefault("COLORTERM", "truecolor")
    env.pop("NO_COLOR", None)
    env.setdefault("CLICOLOR_FORCE", "1")
    env.setdefault("FORCE_COLOR", "1")

    capture = OutputCapture(sys.stdout)

    # Round 1: pending file, then the finished review.
    shell_line(capture, COMMENT_1, args.typing_delay, first=True)
    shell_line(capture, "tuicr-assisted -w", args.typing_delay)
    child = start_tuicr(args, env, capture)
    try:
        expect(child, "AI review running", capture)
        sleep_and_drain(child, 1.0)
        send_keys(child, "j", 0.5)
        send_keys(child, "\r", 0.5)  # expand the three claims
        sleep_and_drain(child, 2.2)

        replace_atomically(assisted / "round1.json", target)
        expect(child, "AI review finished", capture)
        sleep_and_drain(child, 2.8)

        goto_first_chunk(child, step)  # Enter on C1, the high-risk chunk
        sleep_and_drain(child, 2.4)

        send_keys(child, "f", 0.9)
        send_keys(child, "f", 1.6)  # F1: unknown dst loses funds
        send_keys(child, "p", 0.5)
        expect(child, "Add L29", capture)
        sleep_and_drain(child, 2.2)
        send_keys(child, "\r", step)
        expect(child, "Comment added to line", capture)
        sleep_and_drain(child, 1.2)
        send_keys(child, "a", step)
        expect(child, "approved C1", capture)
        sleep_and_drain(child, 1.8)

        send_keys(child, ":", 0.25)
        send_text(child, "q!", args.typing_delay)
        send_keys(child, "\r", step)
        child.expect(pexpect.EOF, timeout=10)
    finally:
        if child.isalive():
            child.terminate(force=True)

    # The agent fixes the change and the review is redone: round 2 replaces the file.
    shell_line(capture, COMMENT_2, args.typing_delay)
    apply_tree(assisted / "repo-fix", fixture)
    replace_atomically(assisted / "round2.json", target)
    time.sleep(0.6)

    shell_line(capture, "tuicr-assisted -w", args.typing_delay)
    child = start_tuicr(args, env, capture)
    try:
        expect(child, "round 2", capture)
        sleep_and_drain(child, 1.2)
        for _ in range(6):  # down to Claims: the agent's two replies
            send_keys(child, "j", 0.1)
        send_keys(child, "\r", 0.5)
        sleep_and_drain(child, 2.4)

        goto_first_chunk(child, step)  # C1, changed since round 1
        sleep_and_drain(child, 1.8)
        send_keys(child, "f", 0.9)
        send_keys(child, "f", 3.0)  # F8: the fix drops the positive-amount check
        for _ in range(7):  # on to the last finding in the diff order
            send_keys(child, "f", 0.6)
        sleep_and_drain(child, 3.0)  # F9: reply #2 is false
        return 0
    finally:
        if child.isalive():
            child.kill(9)
            with contextlib.suppress(pexpect.TIMEOUT, pexpect.EOF):
                child.expect(pexpect.EOF, timeout=2)


if __name__ == "__main__":
    raise SystemExit(main())
