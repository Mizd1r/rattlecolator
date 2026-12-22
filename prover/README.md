# Rattle prover on the insurance and core programs

The [Rattle](https://github.com/anthropics/rattle) prover accepts part of the arithmetic of two programs deployed on
mainnet, `ins` (insurance fund) and `core` (Percolator):

- **25 functions** with contracts: 8 in `ins`, 17 in `core`.
- **33 `prove!` checks inside 17 more functions** that work with accounts: 3 functions in `ins`, 14 in `core`.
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

Rattle does not accept the rattlec files as they are. With these edits it accepts both programs in full, including the
account and CPI code:

| Edit | Reason |
|---|---|
| `#[path = ".."]` dropped | Rattle has no `#[path]` to `.rt` files, the modules sit side by side |
| `"..".as_ptr()` wrapped in `sol::address_of*` | a `u64` in rattlec, a pointer in Rattle |
| `#[entrypoint]` dropped, `entrypoint` made `pub` | the attribute exists only in rattlec, and `crate/whole` calls the function |
| `pub` on struct fields | rattlec does not check field privacy across modules |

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

## Do the contracts have teeth

`tools/mutate.py` breaks the code, leaves the contracts alone and expects the prover to refuse. In the published run it
refused all 59 broken variants ([`logs/mutants.log`](logs/mutants.log)).

It took three rounds to get there. The first round (48 variants) accepted three of them: the contracts of
`post_adl_raw_add`, `settle_firewall_loss` and the close size in liquidation were too weak. In the last two the broken
code would still have stopped at a subtraction check one line below, which the contract did not show. The second round
(59 variants) accepted one more, `settle_firewall_loss` again, because the stronger check stood below that same
subtraction. It now stands on the line that computes the value.

The variants touch each function in the tables at least once, but not each property separately. The goal of
`margin_req` is closed by a hand-written proof, so on broken code the prover complains about that proof and prints no
open goal. The counterexample in the log shows that the contract is false there.

## What is not covered

- The `rc` program (markets and platform fees) and the `vault` program.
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
RATTLE=/path/to/rattle-repo bash prover/prove.sh    # hashes, crate/, prover
RATTLE=/path/to/rattle-repo bash prover/tools/mutants.sh   # optional: broken variants
```

- `RATTLE` is a checkout of [anthropics/rattle](https://github.com/anthropics/rattle) at
  `3237c1496bb7566637d2bacf51c67d8c984d4e56` with a built compiler: `cd rattle && ./bootstrap.sh`. Our build took
  3 h 43 min on 16 cores with a memory peak of 17 GB. sha256 of the binary:
  `f33002fbf311d44a0c1d4df229dbcbed5bdb06e401a992fb12f615fdc35747e0`.
- `RATTLEC` points to another rattlec binary if you do not use `.rattlec/`.
- `PATH` needs python3, Bazel (bazelisk) and a C compiler, which Bazel asks for during setup.
- A clean `prove.sh` run takes about 6 minutes. Output goes to `prover/out/`.

`tools/check-hash.sh` runs alone in seconds and needs only rattlec and python3.

## Files

| Path | Contents |
|---|---|
| `annotated/` | the source with contracts, builds to the mainnet bytes |
| `crate/` | what the prover reads: `ins`, `core_perc`, the `sol` stubs and the program `whole`, which reaches both entry points |
| `crate/*/proofs/`, `crate/*/specs/` | proofs and definitions |
| `tools/annotate.py` | adds the contracts without moving any code |
| `tools/check-hash.sh`, `tools/make-crate.sh` | the two links described above |
| `tools/mutate.py`, `tools/mutants.sh` | broken variants |
| `logs/prove.log`, `logs/mutants.log` | full logs of the published run |
| `logs/crate.diff` | every edit between `annotated/` and `crate/` |
| `logs/bootstrap.log` | log of the compiler build, with the local path replaced by `RATTLE_BUILD` |
