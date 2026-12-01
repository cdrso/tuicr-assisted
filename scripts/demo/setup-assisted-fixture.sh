#!/usr/bin/env bash
set -euo pipefail

usage() {
  cat <<'USAGE' >&2
Usage: scripts/demo/setup-assisted-fixture.sh [OUTPUT_DIR]

Creates the "minibank" git repository for the assisted-review demo: one base
commit (fixed identity and date, so the SHA is stable), then the agent's change
from scripts/demo/assisted-fixture/repo-change applied as uncommitted changes
(untracked files included). The pending assisted-review file for round 1 is
written to the location tuicr watches. The repository path is printed on stdout.
USAGE
}

if [[ "${1:-}" == "-h" || "${1:-}" == "--help" ]]; then
  usage
  exit 0
fi

if [[ $# -gt 1 ]]; then
  usage
  exit 2
fi

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
SRC="${ROOT_DIR}/scripts/demo/assisted-fixture"

if [[ $# -eq 1 ]]; then
  repo_dir="$1"
  if [[ -e "$repo_dir" ]]; then
    echo "error: output directory already exists: $repo_dir" >&2
    exit 1
  fi
  mkdir -p "$repo_dir"
else
  repo_dir="$(mktemp -d "${TMPDIR:-/tmp}/tuicr-assisted-fixture.XXXXXX")"
fi

for cmd in git python3; do
  if ! command -v "$cmd" >/dev/null 2>&1; then
    echo "error: missing required command: $cmd" >&2
    exit 1
  fi
done

# Copy a fixture tree over the repository, removing files the tree does not have.
sync_tree() {
  find . -path ./.git -prune -o -type f -print0 | xargs -0 -r rm -f
  cp -a "$1"/. .
}

cd "$repo_dir"
git init -q
git symbolic-ref HEAD refs/heads/main

sync_tree "${SRC}/repo-base"
export GIT_AUTHOR_NAME="tuicr demo" GIT_AUTHOR_EMAIL="demo@tuicr.dev"
export GIT_COMMITTER_NAME="tuicr demo" GIT_COMMITTER_EMAIL="demo@tuicr.dev"
export GIT_AUTHOR_DATE="2026-05-01T09:00:00Z" GIT_COMMITTER_DATE="2026-05-01T09:00:00Z"
git add -A
git commit -q -m "Add minibank ledger"
unset GIT_AUTHOR_DATE GIT_COMMITTER_DATE

# The agent's change stays uncommitted: `tuicr -w` reviews it.
sync_tree "${SRC}/repo-change"

# Round 1 starts as a pending file: the agent's own task, summary and claims,
# written before the assistant has produced chunks and findings.
location="$(python3 -I "${ROOT_DIR}/skills/tuicr-assisted-trust-calibration/assisted.py" \
  location --repo "$repo_dir" -w)"
mkdir -p "$(dirname "$location")"
python3 -I - "${SRC}/round1.json" "$location" <<'PY'
import datetime
import json
import os
import sys

src, dest = sys.argv[1:3]
full = json.load(open(src))
pending = {"assisted_version": 1, "status": "pending"}
for key in ("task", "summary", "claims", "walkthrough", "walkthrough_source", "touches"):
    if key in full:
        pending[key] = full[key]
pending["chunks"] = []
now = datetime.datetime.now(datetime.timezone.utc).strftime("%Y-%m-%dT%H:%M:%SZ")
pending["producer"] = {"name": "tuicr-assisted-trust-calibration", "created_at": now}
tmp = dest + ".tmp"
with open(tmp, "w") as f:
    json.dump(pending, f, indent=2)
os.rename(tmp, dest)
PY

printf '%s\n' "$repo_dir"
