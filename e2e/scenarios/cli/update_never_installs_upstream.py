#!/usr/bin/env python3
# `tuicr-assisted update` of a Cargo install installs this fork from its git repository and never `cargo install tuicr`;
# an install made another way (here: a Homebrew-style Cellar path) prints the fork's cargo command and runs no manager.
# Baseline ran `cargo install tuicr --force`, `brew upgrade` or downloaded upstream releases.
import shutil
import subprocess
from pathlib import Path

from e2e import TUICR_BIN, Scenario, repos, scenario

FORK_INSTALL = "cargo install --git https://github.com/cdrso/tuicr-assisted --locked --force"


def run_update(d: Path, exe: Path) -> tuple[int, str, str]:
    log = repos.write(d / "managers.log", "")
    p = subprocess.run(
        [str(exe), "update"],
        stdin=subprocess.DEVNULL,
        stdout=subprocess.PIPE,
        stderr=subprocess.STDOUT,
        text=True,
        env={
            "HOME": str(d / "home"),
            "PATH": f"{d}/fake:/usr/bin:/bin",
            "https_proxy": "http://127.0.0.1:9",
            "HTTPS_PROXY": "http://127.0.0.1:9",
        },
    )
    print(f"rc={p.returncode}\n{p.stdout.rstrip()}")
    return p.returncode, p.stdout, log.read_text()


@scenario
def main(s: Scenario) -> None:
    d = repos.fresh(s.dir)
    (d / "fake").mkdir()
    (d / "home/.cargo/bin").mkdir(parents=True)
    for manager in ("cargo", "brew", "mise", "nix"):
        fake = d / "fake" / manager
        fake.write_text(f'#!/bin/sh\necho "{manager} $*" >> {d}/managers.log\nexit 0\n')
        fake.chmod(0o755)

    cargo_exe = d / "home/.cargo/bin/tuicr-assisted"
    shutil.copy(TUICR_BIN, cargo_exe)
    rc, out, log = run_update(d, cargo_exe)
    assert log.strip() == FORK_INSTALL, f"cargo install update ran the wrong commands: {log!r}"
    assert rc == 0, f"update through cargo exited {rc}: {out}"

    keg = d / "Cellar/tuicr-assisted/1.0.0/bin"
    keg.mkdir(parents=True)
    shutil.copy(TUICR_BIN, keg / "tuicr-assisted")
    rc, out, log = run_update(d, keg / "tuicr-assisted")
    assert log == "", f"a non-cargo install must run no manager, ran: {log!r}"
    assert rc != 0 and FORK_INSTALL in out, f"no pointer to the fork's cargo command: {out}"
