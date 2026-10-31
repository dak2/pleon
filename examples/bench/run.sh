#!/usr/bin/env bash
# Builds each benchmark with `pleon build --release`, checks its output
# against `ruby`, and prints wall times for pleon, ruby and ruby --yjit.
# Usage: examples/bench/run.sh [path/to/pleon]
set -euo pipefail
cd "$(dirname "$0")"
pleon=${1:-pleon}
out=$(mktemp -d)
trap 'rm -rf "$out"' EXIT
TIMEFORMAT=%R
seconds() { { time "$@" >/dev/null 2>&1; } 2>&1; }
yjit() {
  if ruby --yjit -e 'exit RubyVM::YJIT.enabled?' 2>/dev/null; then
    seconds ruby --yjit "$1"
  else
    echo -
  fi
}
printf '%-10s %8s %8s %8s\n' bench pleon ruby yjit
for rb in *.rb; do
  name=${rb%.rb}
  "$pleon" build --release "$rb" -o "$out/$name"
  if [[ "$("$out/$name")" != "$(ruby "$rb")" ]]; then
    echo "$name: output differs from ruby" >&2
    exit 1
  fi
  printf '%-10s %8s %8s %8s\n' "$name" \
    "$(seconds "$out/$name")" "$(seconds ruby "$rb")" "$(yjit "$rb")"
done
