#!/usr/bin/env bash
# Reads a program straight from mainnet and prints its executable hash (sha256 without trailing zero bytes, as
# `solana-verify get-executable-hash` prints).
#   onchain-hash.sh PROGRAM_ID [SAVE_AS.so]
# Another RPC: MAINNET_RPC=... Needs the solana CLI in PATH. scripts/onchain_hash.py does the same without the CLI.
set -euo pipefail
id=$1
tmp=$(mktemp -d)
trap 'rm -r "$tmp"' EXIT
out=${2:-$tmp/program.so}
rpc=${MAINNET_RPC:-https://api.mainnet-beta.solana.com}
mkdir -p "$(dirname "$out")"
solana program show -u "$rpc" "$id" | grep -E 'Last Deployed|Data Length' | sed 's/^/  /' >&2
solana program dump -u "$rpc" "$id" "$out" >/dev/null
python3 -c 'import hashlib, sys
print(hashlib.sha256(open(sys.argv[1], "rb").read().rstrip(b"\0")).hexdigest())' "$out"
