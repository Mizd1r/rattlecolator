#!/usr/bin/env bash
# Runs tools/mutate.py on a copy of crate/ in out/mutants:
#   RATTLE=/path/to/rattle-repo bash prover/tools/mutants.sh
# Same variables as prove.sh. Run prove.sh first. Output: out/mutants.log
set -euo pipefail
here=$(cd "$(dirname "$0")/.." && pwd)
: "${RATTLE:?set RATTLE=/path/to/checkout of github.com/anthropics/rattle}"
RATTLE=$(cd "$RATTLE" && pwd)
mkdir -p "$here/out/mutants"
cp -r "$here/crate/." "$here/out/mutants/"
# shellcheck disable=SC2086
python3 "$here/tools/mutate.py" "$here/crate" "$here/out/mutants" \
  bazel --output_user_root="${BAZEL_ROOT:-$HOME/.cache/bazel}" build --symlink_prefix=/ \
  --override_module=rattle="$RATTLE/rattle" ${BAZEL_FLAGS:-} 2>&1 | tee "$here/out/mutants.log"
