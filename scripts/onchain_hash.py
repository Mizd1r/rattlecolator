#!/usr/bin/env python3
"""Print the executable hash of deployed Solana programs (stdlib only, no Solana CLI needed).

    python3 scripts/onchain_hash.py [--rpc URL] PROGRAM_ID [PROGRAM_ID ...]

For each upgradeable program: read the program account, take its ProgramData address, read
ProgramData, drop the 45-byte header, strip the trailing zero padding and sha256 the rest.
This is the same value `solana-verify get-program-hash` prints and the same value
scripts/build.sh writes to build/EXECUTABLE_HASHES for a local build.
Output: "<executable_sha256>  <program_id>  <bytes>  upgrade_authority=<pubkey|none>" per program.
"""
import base64, hashlib, json, sys, urllib.request

B58 = "123456789ABCDEFGHJKLMNPQRSTUVWXYZabcdefghijkmnopqrstuvwxyz"
UPGRADEABLE_LOADER = "BPFLoaderUpgradeab1e11111111111111111111111"


def b58encode(b: bytes) -> str:
    n = int.from_bytes(b, "big")
    out = ""
    while n:
        n, r = divmod(n, 58)
        out = B58[r] + out
    pad = len(b) - len(b.lstrip(b"\0"))
    return "1" * pad + out


def rpc(url, method, params):
    req = urllib.request.Request(url, data=json.dumps({"jsonrpc": "2.0", "id": 1, "method": method, "params": params}).encode(),
                                 headers={"Content-Type": "application/json", "User-Agent": "rattlecolator-verify"})
    with urllib.request.urlopen(req, timeout=60) as r:
        j = json.load(r)
    if "error" in j:
        raise SystemExit(f"RPC error {method}: {j['error']}")
    return j["result"]


def account(url, addr):
    v = rpc(url, "getAccountInfo", [addr, {"encoding": "base64", "commitment": "confirmed"}])["value"]
    if v is None:
        raise SystemExit(f"account {addr} not found")
    return v["owner"], base64.b64decode(v["data"][0])


def main():
    args = sys.argv[1:]
    url = "https://api.mainnet-beta.solana.com"
    if args[:1] == ["--rpc"]:
        url, args = args[1], args[2:]
    if not args:
        raise SystemExit(__doc__)
    for pid in args:
        owner, data = account(url, pid)
        if owner != UPGRADEABLE_LOADER or int.from_bytes(data[:4], "little") != 2:
            raise SystemExit(f"{pid} is not an upgradeable program")
        pd_addr = b58encode(data[4:36])
        _, pd = account(url, pd_addr)
        # ProgramData: u32 tag(3) | u64 slot | Option<Pubkey> authority (1 + 32) | ELF
        auth = b58encode(pd[13:45]) if pd[12] == 1 else "none"
        elf = pd[45:].rstrip(b"\0")
        print(f"{hashlib.sha256(elf).hexdigest()}  {pid}  {len(elf)}  upgrade_authority={auth}")


if __name__ == "__main__":
    main()
