#!/usr/bin/env bash
# Reruns the whole check. From the repository root:
#
#   RATTLE=/path/to/rattle-repo bash prover/prove.sh
#
# RATTLE    checkout of github.com/anthropics/rattle @ 3237c1496bb7566637d2bacf51c67d8c984d4e56 with a built compiler
#           in rattle/build/rattle (cd rattle && ./bootstrap.sh).
# RATTLEC   rattlec @ 109dccc, used to compare bytes with mainnet. Default: .rattlec/target/release/rattlec,
#           which scripts/build.sh clones and builds.
# Bazel (bazelisk) and python3 must be in PATH. Optional: BAZEL_ROOT (cache directory), BAZEL_FLAGS.
# Output goes to prover/out/. The logs of the published run are in prover/logs/.
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd)
: "${RATTLE:?set RATTLE=/path/to/checkout of github.com/anthropics/rattle}"
RATTLE=$(cd "$RATTLE" && pwd)
[ -x "$RATTLE/rattle/build/rattle" ] || { echo "no $RATTLE/rattle/build/rattle: run rattle/bootstrap.sh first"; exit 2; }
command -v bazel >/dev/null || { echo "bazel (bazelisk) is not in PATH"; exit 2; }
mkdir -p "$here/out"
{
  date -u +%FT%TZ
  echo "rattle sha256: $(sha256sum "$RATTLE/rattle/build/rattle" | cut -d' ' -f1)"
  bash "$here/tools/check-hash.sh"
  bash "$here/tools/make-crate.sh"
  if grep -rnE 'proved *= *False|unproved|axioms' "$here"/crate/*/BUILD.bazel; then echo "the rules skip proofs"; exit 1; fi
  cd "$here/crate"
  bazel --output_user_root="${BAZEL_ROOT:-$HOME/.cache/bazel}" build --symlink_prefix=/ \
    --override_module=rattle="$RATTLE/rattle" ${BAZEL_FLAGS:-} "${@:-//...}"
  echo "THE PROVER ACCEPTED EVERY TARGET"
} 2>&1 | tee "$here/out/prove.log"
