<p align="center">
  <a href="https://rattlecolator.xyz"><img src="docs/assets/banner@2x.png" alt="Rattlecolator: toly's Percolator, written in Anthropic's Rattle, running on Solana" width="100%"></a>
</p>

<p align="center">
  <a href="https://rattlecolator.xyz"><img alt="Solana mainnet" src="https://img.shields.io/badge/Solana-mainnet-F65A27?style=flat-square&labelColor=1A1311"></a>
  <a href="https://github.com/anthropics/rattle"><img alt="Written in Rattle" src="https://img.shields.io/badge/written%20in-Rattle-F65A27?style=flat-square&labelColor=1A1311"></a>
  <a href="https://github.com/RattleSolana/rattlec/tree/109dccc01e11351735b1d96b33fba8f4c6960118"><img alt="rattlec 109dccc" src="https://img.shields.io/badge/rattlec-109dccc-B4502C?style=flat-square&labelColor=1A1311"></a>
  <a href="results/README.md"><img alt="toly fixtures 19/19" src="https://img.shields.io/badge/toly%20fixtures-19%2F19-F65A27?style=flat-square&labelColor=1A1311"></a>
  <a href="results/README.md#diff-test"><img alt="diff-test 0 mismatches" src="https://img.shields.io/badge/diff--test-0%20mismatches-F65A27?style=flat-square&labelColor=1A1311"></a>
  <a href="docs/VERIFY.md"><img alt="on-chain = source" src="https://img.shields.io/badge/on--chain-%3D%20source-B4502C?style=flat-square&labelColor=1A1311"></a>
  <a href="https://github.com/Mizd1r/rattlecolator/actions/workflows/ci.yml"><img alt="CI" src="https://github.com/Mizd1r/rattlecolator/actions/workflows/ci.yml/badge.svg"></a>
  <a href="LICENSE"><img alt="Apache-2.0" src="https://img.shields.io/badge/license-Apache--2.0-B4502C?style=flat-square&labelColor=1A1311"></a>
</p>

<h3 align="center">toly’s Percolator, written in Anthropic’s Rattle, running on Solana.</h3>
<p align="center">Perps on any Solana token. Every market has its own isolated insurance fund.</p>

<p align="center">
  <a href="https://rattlecolator.xyz">Website</a> ·
  <a href="https://rattlecolator.xyz/app">App</a> ·
  <a href="docs/VERIFY.md">Verify</a> ·
  <a href="results/README.md">Test results</a> ·
  <a href="https://x.com/rattlecolator">X</a>
</p>

---

## What it is

[Percolator](https://github.com/aeyakovenko/percolator-lean) is toly’s perpetuals risk engine: shared cross-margin
portfolios, per-market insurance, liquidation, ADL and wind-down, specified in Lean. Rattlecolator ports it to
[Rattle](https://github.com/anthropics/rattle), Anthropic’s language for verifiable programs, compiles it with
[rattlec](https://github.com/RattleSolana/rattlec) straight to sBPF v3, and runs it on Solana mainnet as a
permissionless perps platform:

- **Any Solana token.** Paste a token address and a market is created on top of its PumpSwap, Raydium or Meteora
  pool; SOL, BTC and ETH use Pyth. Collateral is USDC or the token itself.
- **Isolated insurance funds.** Each market gets its own Core market, its own insurance pool and its own house book.
  A loss in one market can never draw on another market’s fund.
- **Leverage that grows with the fund.** A market starts at a low leverage cap that rises as LPs deposit into its
  insurance fund, up to the preset maximum. Thin pools get a lower cap.
- **Fees to creators and LPs.** Trading fees are split between the market creator, the insurance fund and the platform
  (40 / 40 / 20 by default).
- **Same bytes as the source.** Anyone can rebuild the three programs from this repository with the pinned compiler
  and get exactly the bytes deployed on mainnet. See [Verify](#verify).

## How it works

<p align="center"><img src="assets/how-it-works.png" alt="How Rattlecolator works: traders, creators and LPs talk to rc and ins; rc and ins call Core, toly's Percolator engine, which holds all funds in per-market isolated pools" width="100%"></p>

| Program | What it does | Source |
|---|---|---|
| **Core** | toly’s Percolator engine, ported line by line from `percolator-lean` Core @ `2899161`: 21 operations with the same ABI, account layout and error codes (InitDex, CreateMarket, UpdateOracle, portfolios, deposits and withdrawals, insurance, RefreshLeg, Trade, Liquidate, ClearDeadLeg, wind-down, ResolveMarket, ClaimResolved, CloseAccount, matcher trades, buffers). Holds every token in its vault PDAs. | [`programs/core`](programs/core) |
| **rc** | The Rattlecolator platform: market creation by token address, oracle adapters (Pyth, PumpSwap, Raydium CPMM, Raydium AMM v4, Meteora DAMM v2), vAMM quotes against the market’s house book, leverage caps, funding from skew, fee split, liquidations, pause and close. It never holds funds: it signs into Core with its PDA and checks the platform rules before and after each CPI. | [`programs/rc`](programs/rc) |
| **ins** | toly’s InsuranceModule: LP pools per market, shares, deposits, withdrawals and the withdrawal request queue with cooldown. Ported from `percolator-lean` `InsuranceModule.lean` with the same ABI and events. | [`programs/ins`](programs/ins) |
| vault | toly’s PercolatorVault withdrawal queue (ops 5, 6, 9, with the `loadFreshPvNav` valuation). Published and tested against toly’s fixtures; not deployed by the platform today. | [`programs/vault`](programs/vault) |

Shared code: [`programs/common`](programs/common) (account layouts, input parsing) and the rattlec standard library
pinned in [`vendor/rattlec-109dccc`](vendor/rattlec-109dccc) (byte-identical to `lib/` at that commit, checked on every build).

## Program IDs (Solana mainnet)

| Program | Address | Executable sha256 |
|---|---|---|
| **Core** (Percolator) | [`8HB9vGNy1Fe24CVDQvD8uxwGz2doPdEypVAfDcGzK8tN`](https://solscan.io/account/8HB9vGNy1Fe24CVDQvD8uxwGz2doPdEypVAfDcGzK8tN) | `a494e5e8604dff71b9c7c5a23579242c20c96534572ac4557659c24954d1a6e0` |
| **rc** (platform) | [`3hAhBKY6UxcdJTJ6Gs9u76A9WnYzAqys2V5ag2r52DQL`](https://solscan.io/account/3hAhBKY6UxcdJTJ6Gs9u76A9WnYzAqys2V5ag2r52DQL) | `8f80f013d4654a4cef689fb4b611fa670d3c9e369807ae66463407cec59eb86e` |
| **ins** (insurance) | [`2FwTHJz15NrNL5nWzK5m8YoUtpTyxqJyMDWV4wiEdhyh`](https://solscan.io/account/2FwTHJz15NrNL5nWzK5m8YoUtpTyxqJyMDWV4wiEdhyh) | `44a8775c9b5f31bb0d73967039845dd6b03511c30c67b66aa220cf611c1dbfc7` |

Machine-readable: [`deployments/mainnet.json`](deployments/mainnet.json). The executable sha256 is the hash of the
program bytes without the trailing zero padding, the same value `solana-verify get-program-hash` prints.

## Verify

Three commands, no keys, no SOL, no Solana CLI:

```bash
git clone https://github.com/Mizd1r/rattlecolator && cd rattlecolator
bash scripts/build.sh            # clones rattlec @109dccc, builds it, builds core/rc/ins/vault
bash scripts/verify-onchain.sh   # reads the deployed programs over RPC and compares sha256
```

Expected output:

```text
core  8HB9vGNy1Fe24CVDQvD8uxwGz2doPdEypVAfDcGzK8tN
   local build : a494e5e8604dff71b9c7c5a23579242c20c96534572ac4557659c24954d1a6e0
   on-chain    : a494e5e8604dff71b9c7c5a23579242c20c96534572ac4557659c24954d1a6e0
   MATCH
...
RESULT: on-chain programs == this source, built with rattlec @109dccc
```

The build is reproducible on any machine and in any directory: `scripts/build.sh` refuses to run if the rattlec clone
is on another commit or has local changes, and compiles with paths relative to the repo root (rattlec embeds the source
path in panic messages). CI rebuilds from scratch and compares with mainnet on every push. Full walkthrough, including a
manual check with `solana program dump`: [docs/VERIFY.md](docs/VERIFY.md).

## Tests and results

```bash
bash scripts/test.sh     # LiteSVM, offline, about a minute after the first cargo build
```

| Check | Result |
|---|---|
| toly’s fixtures, byte for byte (`ins` + `vault` + Core-linked cases, `fixtures-full.json`) | **19 / 19** |
| toly’s fixtures from percolator-rattle PR #1 (`fixtures.json`) | **12 / 12** |
| toly’s Percolator test runner, every test that needs only Core + InsuranceModule, against our `core.so` | **43 / 43** |
| `ins_checks`: every error path of `InsuranceModule.lean`, in order | **96 / 96** |
| `vault_checks`: every error path of the withdrawal queue | **71 / 71** |
| `rc_e2e`: the platform end to end on the real Core and ins | **104 / 104** |
| Diff-test: `ins.so` against toly’s Lean model and toly’s own ELF on 20,000 random vectors + 1,000 multi-step scenarios | **0 mismatches** |

Logs and details: [results/](results/README.md).

## Security model

- **Funds live in Core.** Collateral and insurance are SPL tokens in Core’s vault PDAs and move only through Core’s
  checks (margin, freshness, insurance windows), exactly as in toly’s Lean spec. rc holds no tokens of its own; it
  signs into Core with its PDA after checking the platform rules.
- **Isolation.** Every market has its own Core market, insurance pool and house book. A loss bigger than
  the trader’s margin is not paid by the fund automatically: the liquidation waits until the missing amount is added, or
  the market winds down and profits are paid from what the losing side paid, possibly only in part.
- **Admin powers are narrow.** The admin can pause the platform or a market (closing positions and withdrawing still
  work), change the fee split (the three shares must sum to 100%), oracle staleness limits and market leverage (never
  above the market’s original margin requirement), and hide markets in the app. No instruction lets the admin move
  trader collateral or LP funds out of Core; `Sweep` only empties rc’s own transit token account.
- **Upgradeable.** The programs are upgradeable by `8BkFSY6eAz5F2RNFn59FWzQU3Bb9qj4eRkd7FUMvGqVG`. Any upgrade
  changes the on-chain hash, and `scripts/verify-onchain.sh` (and CI) will report it.
- **Scope of the evidence.** Behaviour is checked by toly’s fixtures, his test runner and the diff-test against his
  model and ELF. 34 arithmetic functions in `ins`, `core` and `rc` pass the Rattle prover, plus 72 checks inside 31
  functions. The prover read the source with small mechanical edits, and it does not cover `vault`, parts of `rc`,
  accounts, token transfers or rattlec’s output: [prover/](prover/README.md). This is not an audit. Details and
  reporting: [SECURITY.md](SECURITY.md).

## Repository layout

```text
programs/      core (Percolator), rc (platform), ins (insurance), vault, common, core_stub (test Core)
vendor/        rattlec standard library @109dccc (cpi, system, token), sha256-pinned
scripts/       build.sh, verify-onchain.sh, onchain_hash.py, test.sh, difftest.sh
tests/         fixtures (toly), harness (LiteSVM: fixture_replay, ins/vault checks, rc_e2e, diff-test), toly-runner
deployments/   mainnet.json: program ids and hashes
results/       test logs and the diff-test report
prover/        Rattle prover on ins, core and rc: contracts, proofs, logs, prove.sh
docs/          VERIFY.md
```

The web app and API at [rattlecolator.xyz/app](https://rattlecolator.xyz/app) are built on these programs; the public
API is described at [rattlecolator.xyz/api/openapi.json](https://rattlecolator.xyz/api/openapi.json).

## Credits

- **Percolator** by toly (Anatoly Yakovenko): [percolator-lean](https://github.com/aeyakovenko/percolator-lean),
  [percolator-rattle](https://github.com/aeyakovenko/percolator-rattle). Design, Lean spec, fixtures and the test runner
  in `tests/toly-runner` are his work.
- **Rattle** by Anthropic: [anthropics/rattle](https://github.com/anthropics/rattle).
- **rattlec** by RattleSolana: [RattleSolana/rattlec](https://github.com/RattleSolana/rattlec).

## Contributing

Enable the repository hooks once: `git config core.hooksPath .githooks`. `pre-commit` checks the author and committer,
`commit-msg` rejects generated-by and co-author trailers; CI runs the same check over the whole history plus a
gitleaks scan of the tree and the history.

## License

[Apache License 2.0](LICENSE), the same license as percolator-lean, percolator-rattle, Rattle and rattlec. See
[NOTICE](NOTICE) for attributions.
