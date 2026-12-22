# Verify: the code on Solana is the code in this repo

Rattlecolator’s three mainnet programs are compiled from the Rattle sources in [`programs/`](../programs) by
[rattlec](https://github.com/RattleSolana/rattlec) at the pinned commit
[`109dccc`](https://github.com/RattleSolana/rattlec/tree/109dccc01e11351735b1d96b33fba8f4c6960118). The build is
reproducible, so anyone can rebuild and compare hashes with the bytes on-chain.

| Program | Address | Executable sha256 |
|---|---|---|
| Core (Percolator) | [`8HB9vGNy1Fe24CVDQvD8uxwGz2doPdEypVAfDcGzK8tN`](https://solscan.io/account/8HB9vGNy1Fe24CVDQvD8uxwGz2doPdEypVAfDcGzK8tN) | `a494e5e8604dff71b9c7c5a23579242c20c96534572ac4557659c24954d1a6e0` |
| rc (platform) | [`3hAhBKY6UxcdJTJ6Gs9u76A9WnYzAqys2V5ag2r52DQL`](https://solscan.io/account/3hAhBKY6UxcdJTJ6Gs9u76A9WnYzAqys2V5ag2r52DQL) | `8f80f013d4654a4cef689fb4b611fa670d3c9e369807ae66463407cec59eb86e` |
| ins (insurance) | [`2FwTHJz15NrNL5nWzK5m8YoUtpTyxqJyMDWV4wiEdhyh`](https://solscan.io/account/2FwTHJz15NrNL5nWzK5m8YoUtpTyxqJyMDWV4wiEdhyh) | `44a8775c9b5f31bb0d73967039845dd6b03511c30c67b66aa220cf611c1dbfc7` |

## 1. One command

Requirements: `git`, `cargo` (any recent stable Rust, to build rattlec once), `python3`. No Solana CLI, no keys, no SOL.

```bash
git clone https://github.com/Mizd1r/rattlecolator && cd rattlecolator
bash scripts/verify-onchain.sh                     # mainnet, public RPC
RPC_URL=https://your-rpc bash scripts/verify-onchain.sh
```

What it does:

1. `scripts/build.sh` clones `RattleSolana/rattlec`, checks out `109dccc01e11351735b1d96b33fba8f4c6960118`, refuses to
   continue if the clone is on another commit or has local edits, builds the compiler, checks that
   `vendor/rattlec-109dccc/lib/*.rt` are byte-identical to `lib/` of that commit, and compiles `core`, `rc`, `ins` and
   `vault` into `build/`. It writes `build/SHA256SUMS` (file hashes) and `build/EXECUTABLE_HASHES`.
2. `scripts/onchain_hash.py` reads each program account over JSON-RPC, follows it to its ProgramData account, drops the
   45-byte header and the zero padding after the ELF, and hashes the rest.
3. The script prints the local hash, the on-chain hash and the published hash from
   [`deployments/mainnet.json`](../deployments/mainnet.json) and ends with
   `RESULT: on-chain programs == this source, built with rattlec @109dccc`.

Our run (fresh clone, fresh rattlec checkout): [`results/logs/verify-onchain-mainnet.log`](../results/logs/verify-onchain-mainnet.log).
CI repeats it from scratch on every push: [Actions](https://github.com/Mizd1r/rattlecolator/actions/workflows/ci.yml).

## 2. By hand, with the Solana CLI

```bash
bash scripts/build.sh
solana program dump -u mainnet-beta 8HB9vGNy1Fe24CVDQvD8uxwGz2doPdEypVAfDcGzK8tN core.onchain.so
head -c $(stat -c %s build/core.so) core.onchain.so | sha256sum   # = sha256 of build/core.so
sha256sum build/core.so
```

`solana program dump` writes the whole ProgramData buffer, which can be longer than the ELF and is zero-padded, so
compare the first `size of build/core.so` bytes. The file hashes are:

```text
81f6061afc9e549c891771d90f7eb55701ca52f5592b429277f390b001d465b6  core.so
69560c7d11243e8ce61955e51628af532bba4eccd17caf26303b21aee3ed8a5d  rc.so
4a80c2449250328e98c8afc2246a4c95177485d36c9a83dd10ce1842b315516a  ins.so
```

With [solana-verify](https://github.com/Ellipsis-Labs/solana-verifiable-build):
`solana-verify get-executable-hash build/core.so` and `solana-verify get-program-hash -u mainnet-beta 8HB9vGNy…`
print the executable sha256 from the table above.

## 3. Why the build is reproducible

- The compiler is pinned to one commit and has no dependencies (no LLVM, no rustc in the output path).
- rattlec embeds the source path in panic messages, so `build.sh` always compiles from the repo root with relative
  paths (`programs/core/core.rt`). Any clone location gives the same bytes.
- The rattlec standard library used by the programs is vendored and sha256-pinned (`vendor/rattlec-109dccc/SHA256SUMS`).

## 4. What a match proves, and what it does not

A match proves that the programs running on mainnet were compiled from exactly these sources by rattlec @109dccc. It
says nothing by itself about whether the sources are correct. For behaviour, see the tests against toly’s fixtures,
his test runner and his model in [results/](../results/README.md), and the scope notes in [SECURITY.md](../SECURITY.md).
