#!/usr/bin/env python3
# The fork installs as `tuicr-assisted` next to upstream tuicr, so its help, version and usage lines name that binary,
# not `tuicr` (clap's command name was the hard-coded "tuicr", which `--version` and error messages print). `install-skill` is listed among the subcommands.
from e2e import Scenario, scenario


@scenario
def main(s: Scenario) -> None:
    r = s.cli_result("--version")
    assert r.rc == 0 and r.out.startswith("tuicr-assisted "), f"--version output: {r.out!r}"
    assert "-assisted." in r.out, f"--version is not the fork's version: {r.out!r}"
    print("ok: --version names tuicr-assisted")

    r = s.cli_result("--help")
    assert r.rc == 0, f"--help exited {r.rc}. Output: {r.out}"
    assert "Usage: tuicr-assisted" in r.out, f"usage line does not name tuicr-assisted. Output: {r.out}"
    assert "install-skill" in r.out, f"install-skill is not listed. Output: {r.out}"
    print("ok: --help names tuicr-assisted")

    r = s.cli_result("pr", "--help")
    assert "Usage: tuicr-assisted pr" in r.out, f"pr usage line does not name tuicr-assisted. Output: {r.out}"

    r = s.cli_result("--theme", "dark", "update")
    assert r.rc == 2 and "`tuicr-assisted update`" in r.out, f"TUI-option conflict names the wrong binary. Output: {r.out}"
