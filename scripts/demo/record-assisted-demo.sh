#!/usr/bin/env bash
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
CAST_PATH="${ROOT_DIR}/public/tuicr-assisted-demo.cast"
GIF_PATH="${ROOT_DIR}/public/tuicr-assisted-demo.gif"

COLS="${DEMO_COLS:-144}"
ROWS="${DEMO_ROWS:-38}"
FONT_SIZE="${DEMO_FONT_SIZE:-12}"
LINE_HEIGHT="${DEMO_LINE_HEIGHT:-1.35}"
SPEED="${DEMO_SPEED:-1}"
PYTHON_BIN="${DEMO_PYTHON:-}"
TUICR_BIN="${TUICR_BIN:-${ROOT_DIR}/target/release/tuicr-assisted}"

usage() {
  cat <<'USAGE' >&2
Usage: scripts/demo/record-assisted-demo.sh

Records the assisted-review README demo and overwrites:
  public/tuicr-assisted-demo.cast
  public/tuicr-assisted-demo.gif

Environment knobs:
  TUICR_BIN=target/release/tuicr-assisted   (built with the CI flags when missing)
  DEMO_COLS=144
  DEMO_ROWS=38
  DEMO_FONT_SIZE=12
  DEMO_LINE_HEIGHT=1.35
  DEMO_SPEED=1
  DEMO_PYTHON=python3
USAGE
}

if [[ "${1:-}" == "-h" || "${1:-}" == "--help" ]]; then
  usage
  exit 0
fi

if [[ $# -ne 0 ]]; then
  usage
  exit 2
fi

require() {
  if ! command -v "$1" >/dev/null 2>&1; then
    echo "error: missing required command: $1" >&2
    exit 1
  fi
}

require asciinema
require agg
require git
require python3

python_has_pexpect() {
  "$1" - <<'PY' >/dev/null 2>&1
try:
    import pexpect  # noqa: F401
except ImportError:
    raise SystemExit(1)
PY
}

if [[ -n "$PYTHON_BIN" ]]; then
  require "$PYTHON_BIN"
elif python_has_pexpect python3; then
  PYTHON_BIN="python3"
else
  echo "error: missing Python module: pexpect" >&2
  echo "install it with: python3 -m pip install pexpect" >&2
  echo "or set DEMO_PYTHON to a Python that already has pexpect" >&2
  exit 1
fi

if ! python_has_pexpect "$PYTHON_BIN"; then
  echo "error: $PYTHON_BIN cannot import pexpect" >&2
  exit 1
fi

if [[ ! -x "$TUICR_BIN" ]]; then
  echo "Building tuicr..." >&2
  (cd "$ROOT_DIR" && CARGO_PROFILE_RELEASE_LTO=off CARGO_PROFILE_RELEASE_CODEGEN_UNITS=16 \
    cargo build --locked --release >&2)
fi

run_dir="$(mktemp -d "${TMPDIR:-/tmp}/tuicr-assisted-demo-record.XXXXXX")"
cleanup() {
  rm -rf "$run_dir"
}
trap cleanup EXIT

# The directory name shows in tuicr's header.
fixture_dir="${run_dir}/minibank"
config_home="${run_dir}/config"

"${ROOT_DIR}/scripts/demo/setup-assisted-fixture.sh" "$fixture_dir" >/dev/null

mkdir -p "${config_home}/tuicr"
cat > "${config_home}/tuicr/config.toml" <<'CONF'
diff_view = "unified"
show_file_list = true
wrap = false
mouse = false
leader = ";"
transparent_background = false
backend = "libgit2"
CONF

driver_cmd="$(printf '%q ' \
  "$PYTHON_BIN" \
  "${ROOT_DIR}/scripts/demo/drive_assisted_demo.py" \
  --tuicr "$TUICR_BIN" \
  --fixture "$fixture_dir" \
  --cols "$COLS" \
  --rows "$ROWS")"

export XDG_CONFIG_HOME="$config_home"
export TERM="xterm-256color"
export COLORTERM="truecolor"
unset NO_COLOR
export CLICOLOR_FORCE=1
export FORCE_COLOR=1

echo "Recording ${CAST_PATH}..." >&2
asciinema_help="$(asciinema rec --help 2>&1 || true)"
asciinema_args=(rec --overwrite --command "$driver_cmd")

if grep -q -- "--output-format" <<<"$asciinema_help"; then
  # agg 1.x expects asciicast v2.
  asciinema_args+=(--output-format asciicast-v2)
fi

if grep -q -- "--window-size" <<<"$asciinema_help"; then
  asciinema_args+=(--window-size "${COLS}x${ROWS}")
else
  asciinema_args+=(--cols "$COLS" --rows "$ROWS")
fi

if grep -q -- "--return" <<<"$asciinema_help"; then
  asciinema_args+=(--return)
fi

asciinema_args+=("$CAST_PATH")
asciinema "${asciinema_args[@]}"

# Keep the machine's paths out of the committed cast header.
sed -i.bak '1s|"command":"[^"]*"|"command":"python3 scripts/demo/drive_assisted_demo.py"|' "$CAST_PATH"
rm -f "${CAST_PATH}.bak"

if ! grep -Eq '38;(2|5)|48;(2|5)' "$CAST_PATH"; then
  echo "error: recording did not contain ANSI color escapes" >&2
  exit 1
fi

echo "Rendering ${GIF_PATH}..." >&2
agg \
  --quiet \
  --cols "$COLS" \
  --rows "$ROWS" \
  --font-size "$FONT_SIZE" \
  --line-height "$LINE_HEIGHT" \
  --speed "$SPEED" \
  --idle-time-limit 4 \
  --last-frame-duration 2 \
  --theme asciinema \
  "$CAST_PATH" \
  "$GIF_PATH"

echo "Wrote:" >&2
echo "  $CAST_PATH" >&2
echo "  $GIF_PATH" >&2
