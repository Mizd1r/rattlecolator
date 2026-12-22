# Rattle prover on the insurance, core and rc programs

The [Rattle](https://github.com/anthropics/rattle) prover accepts part of the arithmetic of the three programs deployed on
mainnet: `ins` (insurance fund), `core` (Percolator) and `rc` (markets, price, fees):

- **34 functions** with contracts: 8 in `ins`, 17 in `core`, 9 in `rc`.
- **72 `prove!` checks inside 31 functions** that work with accounts: 3 functions in `ins`, 14 in `core`, 14 in `rc`.
  Two functions of `rc` have both a contract and checks inside.
- No axioms, no `proved = False`, no `unproved`.

This is not an audit, and no program as a whole is formally verified. Read [What is not covered](#what-is-not-covered)
before relying on any of it.

## What the prover read

**The prover read the source with small mechanical edits, not the mainnet source byte for byte.** The link between
them:

1. `annotated/` is `programs/` of this repository plus contracts. rattlec skips contracts, so it builds to the same
   bytes as on mainnet. `tools/check-hash.sh` checks both.
2. `tools/make-crate.sh` makes `crate/` from `annotated/`. The edits are mechanical and listed in full in
   [`logs/crate.diff`](logs/crate.diff). The prover reads `crate/`.

| Program | Address | Executable sha256, on mainnet and of the build with contracts |
|---|---|---|
| ins | `2FwTHJz15NrNL5nWzK5m8YoUtpTyxqJyMDWV4wiEdhyh` | `44a8775c9b5f31bb0d73967039845dd6b03511c30c67b66aa220cf611c1dbfc7` |
| core | `8HB9vGNy1Fe24CVDQvD8uxwGz2doPdEypVAfDcGzK8tN` | `a494e5e8604dff71b9c7c5a23579242c20c96534572ac4557659c24954d1a6e0` |
| rc | `3hAhBKY6UxcdJTJ6Gs9u76A9WnYzAqys2V5ag2r52DQL` | `8f80f013d4654a4cef689fb4b611fa670d3c9e369807ae66463407cec59eb86e` |

In the published run the hashes were read from mainnet on 2026-12-22 (`ONCHAIN=1`, see [`logs/prove.log`](logs/prove.log)).

Rattle does not accept the rattlec files as they are. With these edits it accepts all three programs in full, including
the account and CPI code. "Accepts" covers only what the contracts and checks below say:

| Edit | Reason |
|---|---|
| `#[path = ".."]` dropped | Rattle has no `#[path]` to `.rt` files, the modules sit side by side |
| `"..".as_ptr()` wrapped in `sol::address_of*` | a `u64` in rattlec, a pointer in Rattle |
| `#[entrypoint]` dropped, `entrypoint` made `pub` | the attribute exists only in rattlec, and `crate/whole` calls the function |
| `pub` on struct fields | rattlec does not check field privacy across modules |
| only `rc`: 11 values read from accounts inside an expression get names (`tools/name_reads.py`) | a check has to refer to the value by name. The order of reads and calculations is the same, but rattlec would build this variant to different bytes, so the edit is in `crate/` and not in `annotated/` |

The rattlec built-ins (`load_u64`, `slot`, `invoke_signed`, `S::at` and others) are stubs in `crate/sol` that promise
nothing. What is accepted about values inside a function holds for any result of those built-ins.

The header of `programs/ins/ins.rt` still says that contracts were not written or checked. That comment is older than
this run. It stays because this folder is compared with the published source as it is.

## Functions with contracts

| Function | What the prover accepted | File |
|---|---|---|
| `sat_add` | the sum, capped at 2^64 - 1 | `common/layout.rt` |
| `fits` | true exactly when the number fits in 64 bits | `common/layout.rt` |
| `mul_div_ok` | true exactly when d > 0 and a·b/d fits in 64 bits | `common/layout.rt` |
| `mul_div` | exact a·b/d, rounded down | `common/layout.rt` |
| `pool_cash` | pool cash is insurance or buffer, by pool kind | `ins/ins.rt` |
| `nav_of` | pool value is insurance + fronted, or buffer, capped at 2^64 - 1 | `ins/ins.rt` |
| `mint_by_halves` | true exactly when insurance + fronted does not fit in 64 bits | `ins/ins.rt` |
| `half_den` | half of the sum, rounded up, without overflow | `ins/ins.rt` |
| `min64` | the minimum | `core/kern.rt` |
| `ck_add` | exact sum when there is no error; an error only on overflow | `core/kern.rt` |
| `mul_div` | exact a·b/d, rounded down | `core/kern.rt` |
| `mul_div_ceil` | a·b/d rounded up, by less than one unit | `core/kern.rt` |
| `mul_hi` | the high 64 bits of the product | `core/kern.rt` |
| `mul_div_sat` | a·b/d, capped at 2^64 - 1 | `core/kern.rt` |
| `mul_div_ceil_sat` | rounded up with a cap: at least the exact value, or 2^64 - 1 | `core/kern.rt` |
| `eff_qty_ceil` | effective size is at most the raw size and at least the exact share | `core/kern.rt` |
| `leg_close_cap` | closable size is at most the raw size and at most the exact share | `core/kern.rt` |
| `margin_req` | margin is at least the exact requirement | `core/kern.rt` |
| `margin_adl_floor` | the same, and at least the minimum when the size is not zero | `core/kern.rt` |
| `derive_adl` | the ADL factor is at most one (10^9) | `core/kern.rt` |
| `proportional_raw_red` | the reduction is at most the position | `core/kern.rt` |
| `post_adl_raw_add` | the added raw size is at least the size; after ADL it equals the exact share | `core/kern.rt` |
| `proportional_oi_for_raw` | at most the open interest of that side | `core/kern.rt` |
| `side_cap_and_red` | the reduction is above zero and at most the position and that side of the market | `core/kern.rt` |
| `winner_gain_k` | the gain is at most the price shift and at most the exact share | `core/core.rt` |

### rc: markets, price, fees

File `rc/rc.rt`.

| Function | What the prover accepted |
|---|---|
| `min64`, `max64` | the minimum and the maximum |
| `mdiv` | a·b/d rounded down, modulo 2^64: at most the exact value, and equal to it when it fits in 64 bits |
| `pow10` | 10 to the power e |
| `pool_price` | when there is no error, the price is above zero and at most 10^12, and liquidity is above zero |
| `clmm_tick_px` | the price is at most 10^12; at a tick of zero or above, a non-zero price is at least the tick-zero price; at a negative tick it is at most that price |
| `clmm_price` | when there is no error, the price is above zero and at most 10^12 |
| `clmm_gap` | the gap between spot and mark in bps is rounded up, by at most one bps (prices up to 10^12, mark above zero) |
| `risk_params` | initial margin is 10000 / leverage, maintenance is half of it, the penalty is a fifth of maintenance; the price step is at most 15% and fits between the two margins; five steps in a row plus the penalty stay within maintenance (the formula `core` checks); for leverage from 1 to 50 the step is not zero |

Seven more helper functions have a condition on their input: `xm`, `xi`, `xa` (an account slot of the CPI table, out of
20), `seed2`, `find_pda2` (a seed, out of 4), `clmm_seg` (a segment, out of 100), `clmm_rec` (a record, out of 100). The
prover accepted the condition at every call in the program. They are not part of the 34.

## Checks inside instructions

These are properties of values at one point in the code, not contracts for the whole instruction.

| Function | What the prover accepted | File |
|---|---|---|
| `deposit` | new shares do not dilute existing ones (both price branches); the total and the depositor's shares grow by exactly the minted amount; the first deposit leaves 1,000 shares | `ins/ins.rt` |
| `withdraw` | the payout is at most the pool cash and the request limit; the burned amount matches the total and the receipt; the share of the others does not get worse; what is left of the request and its limit does not grow | `ins/ins.rt` |
| `request_withdraw` | the request is at most the shares held; the limit is at most their part of the fund | `ins/ins.rt` |
| `close_single_leg_side` | open interest is reduced by at most itself | `core/kern.rt` |
| `sync_leg_margins` | margin of an active position is at least the minimum; the lock is at most the capital and the margin needed | `core/kern.rt` |
| `credit_market_from_loser` | the loser's money splits with nothing left over: repayment to the fund and the pool | `core/kern.rt` |
| `realize_fronted_pnl` | the PnL payout is the sum of the pool part and the fund part, each at most what is available | `core/kern.rt` |
| `realize_winner_pnl` | the fund fronts at most what it holds | `core/kern.rt` |
| `credit_sat_gain` | credited PnL is at most what was earned, without overflow | `core/kern.rt` |
| `settle_firewall_loss` | a loss splits with nothing left over: PnL, capital, lock, deficit | `core/kern.rt` |
| `bilateral_reduce_core` | both sides of the market shrink by exactly the amount written off, at most the position | `core/kern.rt` |
| `apply_side_pay` | with equal open interest, winners receive at most what losers are charged | `core/core.rt` |
| `handle_update_oracle` | the price move plus the funding cap is at most the allowed move; the final shift is at most their sum | `core/core.rt` |
| `handle_liquidate` | the closed size is at most the position; the fee is at most the funds and is charged once; the remaining open interest adds up | `core/core.rt` |
| `handle_claim_resolved` | the payout is at most the share; if the pool is at most total PnL, it is at most the PnL itself | `core/core.rt` |
| `handle_claim_reward` | the payout is above zero and at most what has accrued | `core/core.rt` |
| `handle_withdraw_collateral` | capital drops by exactly the withdrawn amount | `core/core.rt` |

### rc: markets, price, fees

File `rc/rc.rt`. `pool_price` and `clmm_price` are also in the table of functions with contracts.

| Function | What the prover accepted |
|---|---|
| `claim_fees` | creator part + platform part + fund part = the whole fee. The creator gets at most its share plus the bonus, the platform at most its share minus the bonus, both together at most the sum of the two shares. If the two shares are at most 100% together, the fund gets at least its share and less than 2 units more (rounding) |
| `init_config`, `set_config` | the three fee shares add up to exactly 100% before they are stored |
| `set_tier` | the discount cap and the creator bonus are at most 100% |
| `trade`, discount | the discount is at most the allowed one; the refund is at most that part of half the fee, and with a discount up to 100% at most half the fee |
| `trade`, leverage | after an increase the position value, rounded down, is at most the leverage limit times the collateral, if that value fits in 64 bits |
| `trade`, price | a buy fills at mark plus the offset, a sell at mark minus it; the offset is at most the difference of the two margins, and below it when that difference is above zero; the price is within the trader's limit; the house position after the trade is computed exactly, if position plus trade fits in 64 bits |
| `lev_limit` | the limit is at most the market maximum; on a thin pool it is at most the thin-pool limit, if two reads of the same cell in a row return the same number |
| `create_market` | leverage is from 1 to 50, the starting leverage is at most the maximum; scale, depth and the funding cap are in range |
| `crank`, price step | with open positions, the step is at most the allowed one, and the new price is between the old price and the oracle price. An empty market takes the oracle price at once, with no step limit |
| `crank`, funding | the price move plus funding is at most the allowed step; funding is at most the rate and the market cap for the time passed; the side opposite the house pays |
| `pyth_price` | the price is no older than the limit; the confidence is within the limit, if conf·10000/price fits in 64 bits; the conversion to core units is exact (with a negative exponent: rounded down, if the result fits in 64 bits) |
| `pool_price` | the price is the ratio of the reserves, rounded down; for Meteora DAMM v2 it is at most the exact one |
| `clmm_price` | the median weights cover at least 600 seconds in at most 100 segments; spot price and liquidity are not overstated; spot is at most 10^12 |
| `clmm_open`, `clmm_extra` | a position grows only if spot is within 1% of mark (prices up to 10^12, mark above zero); the extra charge goes to the side that gains from the old price |
| `liquidate_vs_house` | only a position below maintenance margin is liquidated; the closed size is at most the position; the penalty is at most the collateral left and at most the rate; reads stay inside the portfolio |

## Do the contracts have teeth

`tools/mutate.py` breaks the code, leaves the contracts alone and expects the prover to refuse. In the published run it
refused all 139 broken variants ([`logs/mutants.log`](logs/mutants.log)): 59 broken variants for insurance and core,
and 80 for rc.

For insurance and core it took three rounds to get there. The first round (48 variants) accepted three of them: the contracts of
`post_adl_raw_add`, `settle_firewall_loss` and the close size in liquidation were too weak. In the last two the broken
code would still have stopped at a subtraction check one line below, which the contract did not show. The second round
(59 variants) accepted one more, `settle_firewall_loss` again, because the stronger check stood below that same
subtraction. It now stands on the line that computes the value.

For rc the first round (80 variants) refused 71 at a goal and 8 only because a hand-written proof did not fit the broken
code, and accepted one. The proofs behind seven of the eight were rebuilt so that the prover shows the false goal itself;
the eighth has a counterexample. The accepted variant broke nothing: at a price step of 2 the condition already holds,
so lowering the step by 2 at once changes no outcome. It was replaced with a variant that does break the code.

The variants touch each function in the tables at least once, but not each property separately. The goal of
`margin_req` and the last check of `claim_fees` are closed by hand-written proofs, so on broken code the prover complains
about the proof and prints no open goal. For these 2 of the 139 variants the log gives a counterexample that shows the
contract is false there.

## What is not covered

- The `vault` program.
- `rc`: that `claim_fees` reads the same fee shares that `set_config` stored. Each side is checked on its own, the link
  through account memory is not.
- `rc`: that a number computed by `mdiv` fits in 64 bits. If it does not, the high bits are lost without an error. For
  fees this only makes the parts smaller. The leverage limit and the Pyth confidence and conversion are accepted with the
  condition "fits in 64 bits". By reading the code, not by the prover: with the `core` limits of 10^13 on size and 10^12
  on price, a position is worth at most 10^19, which is below 2^64.
- `rc`: the price median itself (the segments are sorted in memory) and the table of powers of 1.0001. Weights, bounds
  and sign are covered, "the price equals 1.0001^tick" is not.
- `rc`: binding of a pool to a market, PDA checks, parsing of accounts of other programs (Pyth, PumpSwap, Raydium,
  Meteora, Token-2022).
- `rc`: the minimum liquidity in `clmm_open`, the fields of `set_market`, the market counter, all of `init_dex`.
- Accounts and chain memory: owner and signer checks, byte layout, whether the stored value equals the computed one,
  overlapping addresses.
- CPI, which means the token transfers themselves.
- Properties across several instructions, for example "all receipts add up to the total".
- Whether a program stops with an error. On overflow it aborts the transaction, and the checks only describe runs that
  reach that line.
- Bytecode. rattlec has no proof, and the claim that it reads the source the same way Rattle does rests on tests.
- The Rattle front end and its proof checker AnTT are trusted. The authors of Rattle call it a research preview and
  list known gaps.

## Run it again

From the repository root:

```bash
bash scripts/build.sh                               # clones and builds rattlec @109dccc into .rattlec/
RATTLE=/path/to/rattle-repo bash prover/prove.sh    # hashes, crate/, prover; ONCHAIN=1 reads the hashes from mainnet
RATTLE=/path/to/rattle-repo bash prover/tools/mutants.sh   # optional: broken variants
```

- `RATTLE` is a checkout of [anthropics/rattle](https://github.com/anthropics/rattle) at
  `3237c1496bb7566637d2bacf51c67d8c984d4e56` with a built compiler: `cd rattle && ./bootstrap.sh`. Our build took
  3 h 43 min on 16 cores with a memory peak of 17 GB. sha256 of the binary:
  `f33002fbf311d44a0c1d4df229dbcbed5bdb06e401a992fb12f615fdc35747e0`.
- `RATTLEC` points to another rattlec binary if you do not use `.rattlec/`.
- `PATH` needs python3, Bazel (bazelisk) and a C compiler, which Bazel asks for during setup. `ONCHAIN=1` also needs the
  solana CLI.
- A clean `prove.sh` run takes about 6 minutes. Output goes to `prover/out/`.

`tools/check-hash.sh` runs alone in seconds and needs only rattlec and python3.

## Files

| Path | Contents |
|---|---|
| `annotated/` | the source with contracts, builds to the mainnet bytes |
| `crate/` | what the prover reads: `ins`, `core_perc`, `rc`, the `sol` stubs and the program `whole`, which reaches all three entry points |
| `crate/*/proofs/`, `crate/*/specs/` | proofs and definitions |
| `tools/annotate.py` | adds the contracts without moving any code |
| `tools/check-hash.sh`, `tools/make-crate.sh` | the two links described above |
| `tools/name_reads.py` | gives names to values read from accounts in the `rc` crate |
| `tools/onchain-hash.sh` | executable hash of a program read from mainnet |
| `tools/mutate.py`, `tools/mutants.sh` | broken variants |
| `logs/prove.log`, `logs/mutants.log` | full logs of the published run |
| `logs/crate.diff` | every edit between `annotated/` and `crate/` |
| `logs/bootstrap.log` | log of the compiler build, with the local path replaced by `RATTLE_BUILD` |
