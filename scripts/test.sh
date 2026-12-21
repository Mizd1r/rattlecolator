#!/usr/bin/env bash
# Run every offline check against the programs in build/ (LiteSVM, no network, no SOL).
#
#   scripts/test.sh            (runs scripts/build.sh first if build/ is empty)
#
#   1. toly's fixtures, byte for byte: tests/fixtures/fixtures.json (12) and fixtures-full.json (19)
#      replayed against ins.so + vault.so (+ core_stub.so for the Core-linked cases)
#   2. ins_checks / vault_checks: line-by-line checks of every error path of the Lean spec
#   3. rc_e2e: the platform program (rc) end to end on top of the real Core and ins
#   4. toly's Percolator test runner (tests/toly-runner, from percolator-rattle/svm-runner) in
#      core-only mode: every test that needs only Core + InsuranceModule, against our core.so
# Logs: results/logs/*.log, summary: results/SUMMARY.txt
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
B="$ROOT/build"
OUT="$ROOT/results/logs"
mkdir -p "$OUT"
[ -f "$B/core.so" ] || bash "$ROOT/scripts/build.sh"
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$ROOT/target}"
(cd "$ROOT/tests/harness" && cargo build --release -q)
(cd "$ROOT/tests/toly-runner" && cargo build --release -q)
BIN="$CARGO_TARGET_DIR/release"
stamp() { echo "# $(date -u +%FT%TZ) rattlec 109dccc; $(cd "$B" && sha256sum "$@" | awk '{printf "%s %s; ", $2, substr($1,1,16)}')"; }
FX=("$B/ins.so" "$B/vault.so" "$B/core_nop.so" "$B/core_fail.so" "$B/core_stub.so")
fail=0
run() { local name=$1; shift; echo "== $name"; if "$@" > "$OUT/$name.log.tmp" 2>&1; then :; else fail=1; fi
  { stamp ins.so vault.so core.so rc.so core_stub.so; cat "$OUT/$name.log.tmp"; } > "$OUT/$name.log"; rm -f "$OUT/$name.log.tmp"; tail -2 "$OUT/$name.log"; }
run fixtures-12 "$BIN/fixture_replay" "$ROOT/tests/fixtures/fixtures.json" "${FX[@]}"
run fixtures-19 "$BIN/fixture_replay" "$ROOT/tests/fixtures/fixtures-full.json" "${FX[@]}"
run ins_checks "$BIN/ins_checks" "$B/ins.so" "$B/core_stub.so"
run vault_checks "$BIN/vault_checks" "$B/vault.so" "$B/core_stub.so"
run rc_e2e "$BIN/rc_e2e" "$B/core.so" "$B/ins.so" "$B/rc.so"
run toly-core-tests env RC_MODE=core-only CORE_SO="$B/core.so" INS_SO="$B/ins.so" "$BIN/svm-runner"
{
  echo "Rattlecolator offline test summary ($(date -u +%F), rattlec 109dccc)"
  cat "$B/SHA256SUMS"
  echo
  for f in fixtures-12 fixtures-19 ins_checks vault_checks rc_e2e toly-core-tests; do
    printf '%-16s %s\n' "$f" "$(grep -E '^(ИТОГ|RESULT TOTAL|TOTAL|ИТОГ rc_e2e)' "$OUT/$f.log" | tail -1)"
  done
} > "$ROOT/results/SUMMARY.txt"
cat "$ROOT/results/SUMMARY.txt"
exit $fail
