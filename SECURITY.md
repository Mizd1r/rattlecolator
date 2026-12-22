# Security

## Reporting a vulnerability

Please do not open a public issue for a vulnerability that could put user funds at risk.

- Use GitHub’s private reporting: **Security > Report a vulnerability** on this repository, or
- send a direct message to [@rattlecolator](https://x.com/rattlecolator) on X and we will move to a private channel.

Include the program (core, rc, ins), the instruction, the accounts involved and, if you can, a LiteSVM reproduction on
top of `tests/harness`. We aim to acknowledge reports within 48 hours. If a report is valid, the affected market or the
platform can be paused on-chain while a fix is prepared; closing positions and withdrawals keep working during a pause.

## Deployed code

| Program | Address | Executable sha256 |
|---|---|---|
| Core | `8HB9vGNy1Fe24CVDQvD8uxwGz2doPdEypVAfDcGzK8tN` | `a494e5e8604dff71b9c7c5a23579242c20c96534572ac4557659c24954d1a6e0` |
| rc | `3hAhBKY6UxcdJTJ6Gs9u76A9WnYzAqys2V5ag2r52DQL` | `8f80f013d4654a4cef689fb4b611fa670d3c9e369807ae66463407cec59eb86e` |
| ins | `2FwTHJz15NrNL5nWzK5m8YoUtpTyxqJyMDWV4wiEdhyh` | `44a8775c9b5f31bb0d73967039845dd6b03511c30c67b66aa220cf611c1dbfc7` |

Upgrade authority: `8BkFSY6eAz5F2RNFn59FWzQU3Bb9qj4eRkd7FUMvGqVG`. Check the live bytes against this source at any time
with `bash scripts/verify-onchain.sh` ([docs/VERIFY.md](docs/VERIFY.md)).

## Security model

**Custody.** All collateral and insurance are SPL tokens held by Core’s vault PDAs (one Dex per collateral mint). They
leave the vault only through Core instructions and Core’s checks: margin after the move, oracle and leg freshness,
insurance draw windows and the LP withdrawal queue, as specified in toly’s `percolator-lean`.

**rc holds no money.** The platform program owns no token balances. Its PDA is the portfolio owner, oracle authority
and buffer authority in Core, so Core accepts rc’s CPI only after rc has checked its own rules: user signature and the
trader PDA `["tp", dex, user]`, oracle reads and price limits, leverage caps, pause flags.

**Isolation.** Each market is its own Core market with its own insurance pool and house portfolio. A loss
bigger than the trader’s margin is not paid by the fund automatically: the liquidation waits until the missing amount is
added, or the market winds down and profits are paid from what the losing side paid, possibly only in part. The fund can
lose money on profits it paid early. One market cannot spend another market’s insurance.

**Roles.**

| Role | Can | Cannot |
|---|---|---|
| Trader | open, reduce, close, withdraw free collateral | touch other portfolios |
| Market creator | seed and withdraw the house book (within margin), claim the creator fee share, close an empty market | take traders’ collateral or the insurance pool |
| LP | deposit into a market’s pool, request, cancel and settle withdrawals after the cooldown | skip the withdrawal queue |
| Keeper (anyone) | crank oracle and funding, liquidate unhealthy portfolios, distribute fees | anything that needs a user signature |
| Admin | pause the platform or a market, set the fee split (shares must sum to 100%), oracle staleness limits, market leverage (never above the original margin requirement), sweep rc’s own transit token account | move trader collateral or LP funds out of Core |
| Upgrade authority | upgrade the programs | do so silently: any upgrade changes the on-chain hash |

**Oracles.** Pyth (SOL, BTC, ETH) with age and confidence limits; DEX pool prices for other tokens (PumpSwap, Raydium
CPMM, Raydium AMM v4, Meteora DAMM v2) read from the pool’s vault balances, with a lower leverage cap on thin pools.
Pool-priced markets on low-liquidity tokens are exposed to pool manipulation within the leverage cap; the cap and the
market’s own insurance fund bound that exposure to the market itself.

## Scope of the evidence

What is checked:

- the deployed bytes equal a reproducible rattlec build of this source;
- toly’s fixtures pass byte for byte (19/19, 12/12), and toly’s test runner passes on our Core (43/43);
- the insurance module matches toly’s own ELF and his model on 20,000 random vectors and 1,000 scenarios with 0
  mismatches; the withdrawal queue (not deployed) matches his model on 20,000 vectors except one check-order case that
  follows the newer Lean revision (details in [results/](results/README.md#diff-test));
- line-by-line checks of every error path (`ins_checks` 96/96, `vault_checks` 71/71) and the platform end to end
  (`rc_e2e` 104/104);
- 34 arithmetic functions in `ins`, `core` and `rc` pass the Rattle prover, plus 72 checks inside 31 functions. The
  prover read the source with small mechanical edits, not the mainnet source byte for byte. In `rc`, 11 values read
  from accounts were given names; the order of reads and calculations is the same
  (details in [prover/](prover/README.md)).

What is not claimed:

- no program as a whole is formally verified, and none of this is an audit;
- the prover run does not cover `vault`, accounts, CPI and token transfers, or properties across several instructions;
  Rattle itself is a research preview;
- in `rc` it does not cover the link between `set_config` and `claim_fees` through account memory, the price median and
  the table of powers, pool binding and PDA checks, parsing of accounts of other programs, `init_dex`, the fields of
  `set_market` and the minimum liquidity in `clmm_open`. Some claims hold only if a value fits in 64 bits; the tables in
  [prover/](prover/README.md) say which;
- rattlec’s generated bytecode is not formally verified against the Rattle semantics;
- known, documented differences from Lean: inner bucket overflow aborts the transaction instead of returning Lean’s
  error code, and an instruction takes at most 32 accounts (see the header of `programs/core/core.rt`).
