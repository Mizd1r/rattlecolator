#!/usr/bin/env bash
# Ties prover/annotated to the published source and to mainnet:
#   1. annotated/ is programs/ of this repository plus contracts (tools/annotate.py gives the same files);
#   2. rattlec @109dccc builds it to the executable hashes of ins, core and rc in deployments/mainnet.json.
# ONCHAIN=1 reads the hashes from mainnet (tools/onchain-hash.sh, needs the solana CLI) and compares those as well.
# Executable hash = sha256 without trailing zero bytes, as `solana-verify get-executable-hash` prints.
# scripts/verify-onchain.sh compares the same hashes with the chain.
set -euo pipefail
here=$(cd "$(dirname "$0")/.." && pwd)
root=$(cd "$here/.." && pwd)
RATTLEC=${RATTLEC:-$root/.rattlec/target/release/rattlec}
[ -x "$RATTLEC" ] || { echo "no rattlec at $RATTLEC: run scripts/build.sh or set RATTLEC"; exit 2; }
RATTLEC=$(cd "$(dirname "$RATTLEC")" && pwd)/$(basename "$RATTLEC")
out=$here/out
mkdir -p "$out"

python3 "$here/tools/annotate.py" "$root" "$out/annotated"
for f in common/layout.rt ins/ins.rt core/kern.rt core/core.rt rc/rc.rt; do
  cmp "$out/annotated/programs/$f" "$here/annotated/programs/$f"
done
cmp "$root/programs/common/accounts.rt" "$here/annotated/programs/common/accounts.rt"
diff -r "$root/vendor/rattlec-109dccc" "$here/annotated/vendor/rattlec-109dccc"
echo "annotated/ = programs/ + contracts"

check() { # NAME
  # rattlec writes source paths into the program, so the build runs from annotated/ with relative paths
  (cd "$here/annotated" && "$RATTLEC" build "programs/$1/$1.rt" -o "../out/$1.so")
  read -r id want < <(python3 -c 'import json, sys
p = json.load(open(sys.argv[1]))["programs"][sys.argv[2]]
print(p["programId"], p["executableHash"])' "$root/deployments/mainnet.json" "$1")
  got=$(python3 -c 'import hashlib, sys
print(hashlib.sha256(open(sys.argv[1], "rb").read().rstrip(b"\0")).hexdigest())' "$out/$1.so")
  if [ -n "${ONCHAIN:-}" ]; then
    live=$(bash "$here/tools/onchain-hash.sh" "$id")
    [ "$live" = "$want" ] || { echo "$1: mainnet has $live, deployments/mainnet.json has $want"; exit 1; }
  fi
  printf '%-5s %s\n  built:       %s\n  on mainnet:  %s\n' "$1" "$id" "$got" "$want"
  [ "$got" = "$want" ] && echo "  MATCH" || { echo "  MISMATCH"; exit 1; }
}
check ins
check core
check rc
