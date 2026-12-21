#!/usr/bin/env bash
# Verify that the programs deployed on Solana are exactly the code in this repository.
#
#   scripts/verify-onchain.sh [mainnet|devnet]        (default: mainnet)
#   RPC_URL=https://... scripts/verify-onchain.sh     (any mainnet RPC)
#
# 1. scripts/build.sh: build core, rc, ins with the pinned rattlec (109dccc) from this source tree.
# 2. scripts/onchain_hash.py: read each deployed program's bytes over RPC and hash them.
# 3. Compare: executable sha256 of the local build == executable sha256 on-chain == deployments/<net>.json.
# Needs: git, cargo (to build rattlec once), python3. No Solana CLI, no keys, no SOL.
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
NET="${1:-mainnet}"
DEP="$ROOT/deployments/$NET.json"
[ -f "$DEP" ] || { echo "no $DEP"; exit 2; }
case "$NET" in
  mainnet) RPC="${RPC_URL:-https://api.mainnet-beta.solana.com}" ;;
  devnet)  RPC="${RPC_URL:-https://api.devnet.solana.com}" ;;
  *) echo "mainnet|devnet"; exit 2 ;;
esac

[ "${SKIP_BUILD:-0}" = 1 ] || echo "building rattlec @109dccc and the programs (the first run compiles rattlec, about a minute)..." >&2
[ "${SKIP_BUILD:-0}" = 1 ] || bash "$ROOT/scripts/build.sh" >/dev/null 2>&1 || { echo "build failed, run scripts/build.sh to see why"; exit 1; }
echo "# verify-onchain $NET $(date -u +%FT%TZ), rattlec $(grep rattlec_commit "$ROOT/build/BUILD-INFO" | cut -d= -f2)"
fail=0
while read -r name pid want; do
  built=$(grep " $name.so\$" "$ROOT/build/EXECUTABLE_HASHES" | cut -d' ' -f1)
  line=$(python3 "$ROOT/scripts/onchain_hash.py" --rpc "$RPC" "$pid")
  got=${line%% *}
  echo "$name  $pid"
  echo "   local build : $built"
  echo "   on-chain    : $got"
  echo "   published   : $want   (${line##* })"
  if [ "$built" = "$got" ] && [ "$got" = "$want" ]; then echo "   MATCH"; else echo "   MISMATCH"; fail=1; fi
done < <(python3 -c 'import json,sys;j=json.load(open(sys.argv[1]))
for k,v in j["programs"].items(): print(k, v["programId"], v["executableHash"])' "$DEP")
if [ "$fail" = 0 ]; then echo "RESULT: on-chain programs == this source, built with rattlec @109dccc"; else echo "RESULT: MISMATCH"; exit 1; fi
