#!/usr/bin/env bash
# Reproducible build of the Rattlecolator programs with the pinned rattlec compiler.
#
#   scripts/build.sh
#
# 1. Clones RattleSolana/rattlec into .rattlec/ (or uses $RATTLEC_SRC) and checks out the pinned commit.
#    Refuses to build if the clone is on another commit or has local changes.
# 2. Checks that vendor/rattlec-109dccc/lib/*.rt are byte-identical to lib/ of that commit.
# 3. Builds core, rc, ins, vault (+ core_stub, core_nop, core_fail used only by the tests) into build/.
# 4. Writes build/SHA256SUMS (file hash) and build/EXECUTABLE_HASHES (hash without trailing zero
#    padding, the same value `solana-verify get-executable-hash` prints).
#
# Paths are relative to the repo root on purpose: rattlec embeds the source path in panic messages,
# so building from the repo root gives the same bytes on any machine and in any clone location.
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
PIN=109dccc01e11351735b1d96b33fba8f4c6960118
RATTLEC_SRC="${RATTLEC_SRC:-$ROOT/.rattlec}"
RATTLEC="$RATTLEC_SRC/target/release/rattlec"

if [ ! -d "$RATTLEC_SRC/.git" ]; then
  git clone --quiet https://github.com/RattleSolana/rattlec "$RATTLEC_SRC"
fi
if [ "$(git -C "$RATTLEC_SRC" rev-parse HEAD)" != "$PIN" ]; then
  git -C "$RATTLEC_SRC" fetch --quiet origin "$PIN" 2>/dev/null || git -C "$RATTLEC_SRC" fetch --quiet origin
  git -C "$RATTLEC_SRC" -c advice.detachedHead=false checkout --quiet "$PIN"
fi
HEAD="$(git -C "$RATTLEC_SRC" rev-parse HEAD)"
[ "$HEAD" = "$PIN" ] || { echo "rattlec is at $HEAD, expected pin $PIN"; exit 2; }
git -C "$RATTLEC_SRC" diff --quiet HEAD -- || { echo "rattlec clone has local changes, refusing to build"; exit 2; }
if [ ! -x "$RATTLEC" ]; then
  (cd "$RATTLEC_SRC" && cargo build --release -p rattlec)
fi

(cd "$ROOT/vendor/rattlec-109dccc/lib" && sha256sum -c --quiet ../SHA256SUMS) || { echo "vendor/rattlec-109dccc/lib was modified"; exit 2; }
for f in cpi system token; do
  cmp -s "$ROOT/vendor/rattlec-109dccc/lib/$f.rt" "$RATTLEC_SRC/lib/$f.rt" || { echo "vendor lib/$f.rt differs from rattlec@$PIN"; exit 2; }
done

mkdir -p "$ROOT/build"
cd "$ROOT"
"$RATTLEC" build programs/core/core.rt -o build/core.so
"$RATTLEC" build programs/rc/rc.rt -o build/rc.so
"$RATTLEC" build programs/ins/ins.rt -o build/ins.so
"$RATTLEC" build programs/vault/vault.rt -o build/vault.so
"$RATTLEC" build programs/core_stub/core_stub.rt -o build/core_stub.so
"$RATTLEC" build tests/fixtures/core_nop.rt -o build/core_nop.so
"$RATTLEC" build tests/fixtures/core_fail.rt -o build/core_fail.so
"$RATTLEC" build tests/difftest/core_echo.rt -o build/core_echo.so

cd "$ROOT/build"
sha256sum core.so rc.so ins.so vault.so core_stub.so core_nop.so core_fail.so > SHA256SUMS
# executable hash = sha256 of the file with trailing zero bytes stripped (solana-verify convention)
exe_hash() { python3 - "$1" <<'PY'
import hashlib, sys
b = open(sys.argv[1], 'rb').read().rstrip(b'\0')
print(hashlib.sha256(b).hexdigest())
PY
}
for p in core rc ins vault; do echo "$(exe_hash $p.so)  $p.so"; done > EXECUTABLE_HASHES
{
  echo "rattlec_commit=$PIN"
  echo "vendor_lib_sha256=$(sha256sum "$ROOT/vendor/rattlec-109dccc/SHA256SUMS" | cut -d' ' -f1)"
  for p in core rc ins vault; do echo "${p}_so_bytes=$(stat -c %s "$p.so")"; done
} > BUILD-INFO
echo "== build/SHA256SUMS"; cat SHA256SUMS
echo "== build/EXECUTABLE_HASHES"; cat EXECUTABLE_HASHES
