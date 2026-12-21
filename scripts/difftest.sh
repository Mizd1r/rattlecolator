#!/usr/bin/env bash
# Differential test of the insurance module and the withdrawal queue.
#
#   A = build/ins.so (this repo, rattlec)    B = toly's insurance ELF (insFull.so, built from his AnTT model)
#   M = toly's Lean-derived model perc.Ins.Module / perc.Vault.Module, executed with `antt nf`
#
#   1. N random single-instruction vectors: A vs B and A vs M (state bytes, return code, logs)
#   2. FLOWS multi-step scenarios with a real Core stub and SPL Token: A vs B after every step
#   3. N random vectors for build/vault.so vs perc.Vault.Module
#
# Needs local clones (set the paths):
#   ANTT        antt binary from https://github.com/anthropics/rattle (antt/, cargo build --release)
#   RATTLE_SRC  clone of https://github.com/anthropics/rattle            (antt std lib)
#   SVM_ANTT    clone of https://github.com/aeyakovenko/svm-antt
#   PERC        clone of https://github.com/aeyakovenko/percolator-rattle
#   TOLY_ELF    toly's insFull.so (antt nf ... insFullElf from PERC), sha256 92e2b3f8... in our run
#
#   N=20000 FLOWS=1000 ANTT=... RATTLE_SRC=... SVM_ANTT=... PERC=... TOLY_ELF=... scripts/difftest.sh
# Log: results/logs/difftest.log
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
: "${ANTT:?set ANTT}" "${RATTLE_SRC:?set RATTLE_SRC}" "${SVM_ANTT:?set SVM_ANTT}" "${PERC:?set PERC}" "${TOLY_ELF:?set TOLY_ELF}"
N="${N:-5000}"; SEED="${SEED:-20261220}"; FLOWS="${FLOWS:-300}"; STEPS="${STEPS:-40}"; JOBS="${JOBS:-8}"
B="$ROOT/build"
[ -f "$B/ins.so" ] || bash "$ROOT/scripts/build.sh"
MODEL="$ROOT/tests/difftest/model"
cat > "$MODEL/antt-project.json" <<EOF
{"name": "dt", "mounts": {"std": "$RATTLE_SRC/rattle/antt/lib", "native": "$RATTLE_SRC/rattle/antt/lib/native", "svm": "$SVM_ANTT", "perc": "$PERC"}, "native-extensions": ["nat"]}
EOF
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$ROOT/target}"
(cd "$ROOT/tests/harness" && cargo build --release -q --bin difftest --bin difftest_flow)
BIN="$CARGO_TARGET_DIR/release"
(cd "$MODEL" && "$ANTT" check src >/dev/null)
mkdir -p "$ROOT/results/logs"
LOG="${LOG:-$ROOT/results/logs/difftest.log}"
{
  echo "# difftest $(date -u +%FT%TZ)"
  echo "# A ins.so     $(sha256sum "$B/ins.so" | cut -d' ' -f1)"
  echo "# B insFull.so $(sha256sum "$TOLY_ELF" | cut -d' ' -f1) (toly's ELF)"
  echo "# vault.so     $(sha256sum "$B/vault.so" | cut -d' ' -f1)"
  echo "# toly percolator-rattle $(git -C "$PERC" rev-parse HEAD), svm-antt $(git -C "$SVM_ANTT" rev-parse HEAD), rattle $(git -C "$RATTLE_SRC" rev-parse HEAD)"
  echo
  echo "## 1. random single vectors: A vs B and A vs model"
  set +e
  "$BIN/difftest" --n "$N" --seed "$SEED" --ins "$B/ins.so" --elf "$TOLY_ELF" --echo "$B/core_echo.so" --model "$MODEL" --antt "$ANTT" --jobs "$JOBS" --chunk 25; r1=$?
  echo
  echo "## 2. scenarios with the Core stub and SPL Token: A vs B after every step"
  "$BIN/difftest_flow" --flows "$FLOWS" --steps "$STEPS" --seed "$SEED" --ins "$B/ins.so" --elf "$TOLY_ELF" --core "$B/core_stub.so"; r2=$?
  echo
  echo "## 3. vault.so vs perc.Vault.Module"
  "$BIN/difftest" --vault --n "$N" --seed "$SEED" --ins "$B/vault.so" --echo "$B/core_echo.so" --model "$MODEL" --antt "$ANTT" --jobs "$JOBS" --chunk 25; r3=$?
  set -e
  echo
  echo "# exit: vectors $r1, scenarios $r2, vault $r3"
} 2>&1 | tee "$LOG"
grep -q "^# exit: vectors 0, scenarios 0, vault 0" "$LOG"
