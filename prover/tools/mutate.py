#!/usr/bin/env python3
"""Checks that the contracts have teeth: breaks the CODE (not the contract) in a copy of the crate and expects a refusal.

    mutate.py CRATES WORK_COPY COMMAND...     COMMAND gets the bazel target as its last argument and runs in the copy
    ONLY=rc mutate.py ...                     one crate only (ins, core_perc or rc)

tools/mutants.sh runs it. A mutant that the prover accepts means that no contract covers the broken line.
"""
import os
import re
import shutil
import subprocess
import sys
from pathlib import Path

crates, work, command = Path(sys.argv[1]), Path(sys.argv[2]), sys.argv[3:]
INS, LAY = "ins/src/lib.rt", "ins/src/layout.rt"
CORE, KERN = "core_perc/src/lib.rt", "core_perc/src/kern.rt"
RC = "rc/src/lib.rt"

MUTANTS = [
    (LAY, "if a > u64::MAX - b { u64::MAX } else { a + b }", "if a > u64::MAX - b { a } else { a + b }", "sat_add"),
    (LAY, "{ d > 0 && fits(", "{ d > 0 || fits(", "mul_div_ok"),
    (LAY, "x <= (u64::MAX as u128)", "x < (u64::MAX as u128)", "fits"),
    (LAY, "{ ((a as u128) * (b as u128) / (d as u128)) as u64 }", "{ (((a as u128) * (b as u128) + 1) / (d as u128)) as u64 }", "ins mul_div"),
    (INS, "{ if k == 0 { m.insurance } else { m.buffer } }", "{ if k == 0 { m.buffer } else { m.insurance } }", "pool_cash"),
    (INS, "{ sat_add(m.insurance, m.ins_fronted) }", "{ m.insurance }", "nav_of"),
    (INS, "{ k == 0 && m.insurance > u64::MAX - m.ins_fronted }", "{ k == 0 && m.insurance >= u64::MAX - m.ins_fronted }", "mint_by_halves"),
    (INS, "((m.insurance & 1) | (m.ins_fronted & 1))", "((m.insurance & 1) & (m.ins_fronted & 1))", "half_den"),
    (INS, "minted = amount - DEAD_INS_SHARES;", "minted = amount;", "deposit: first deposit"),
    (INS, "minted = mul_div(amount >> 1, tot, hd);", "minted = mul_div(amount, tot, hd);", "deposit: mint by halves"),
    (INS, "minted = mul_div(amount, tot, nav);", "minted = mul_div(tot, amount, nav - 1 + 1) + 1;", "deposit: one extra share minted"),
    (INS, "if req > cur_sh { return E_FUNDS; }", "", "request: check req <= shares removed"),
    (INS, "if burn > cur_sh { return E_FUNDS; }", "", "withdraw: check burn <= shares removed"),
    (INS, "if cur_sh > tot { return E_NONZERO; }", "", "withdraw: check shares <= total removed"),
    (INS, "if burn > pending { return E_EXCEEDS; }", "", "withdraw: check burn <= pending removed"),
    (INS, "if live_payout <= cap_limit { live_payout } else { cap_limit }", "if live_payout <= cap_limit { cap_limit } else { live_payout }", "withdraw: max instead of min"),
    (INS, "exit_cap - cap_limit } } else", "exit_cap } } else", "withdraw: limit not reduced"),
    (KERN, "{ if a < b { a } else { b } }", "{ if a < b { b } else { a } }", "min64"),
    (KERN, "if a > U64MAX - b { return (0, E_OVERFLOW); }", "if a >= U64MAX - b { return (0, E_OVERFLOW); }", "ck_add"),
    (KERN, "{ q as u64 } else { (q as u64) + 1 }", "{ q as u64 } else { q as u64 }", "mul_div_ceil: no rounding up"),
    (KERN, "if a == 0 || b == 0 { return 0; }\n    let q: u128", "if a == 0 || b == 0 { return 1; }\n    let q: u128", "core mul_div"),
    (KERN, ">> 64) as u64 }", ">> 63) as u64 }", "mul_hi"),
    (KERN, "if q == U64MAX { return U64MAX; }", "if q == U64MAX { return 0; }", "mul_div_ceil_sat: cap"),
    (KERN, "{ q } else { q + 1 }\n    } else {", "{ q + 1 } else { q + 1 }\n    } else {", "mul_div_ceil_sat: one unit too many"),
    (KERN, "if mul_hi(a, b) >= d { return U64MAX; }\n    mul_div(a, b, d)", "if mul_hi(a, b) >= d { return 0; }\n    mul_div(a, b, d)", "mul_div_sat"),
    (KERN, "{ raw_b } else { mul_div_ceil(raw_b, oi, raw) }", "{ raw_b } else { mul_div(raw_b, oi, raw) }", "eff_qty_ceil: rounded down"),
    (KERN, "{ raw_b } else { mul_div(raw_b, oi, raw) }\n", "{ raw_b } else { mul_div_ceil(raw_b, oi, raw) }\n", "leg_close_cap: rounded up"),
    (KERN, "mul_div_ceil(mul_div_ceil(eff, mark, POS_SCALE), bps, BPS_DEN)", "mul_div_ceil(mul_div(eff, mark, POS_SCALE), bps, BPS_DEN)", "margin_req: margin below the exact value"),
    (KERN, "if r < floor { floor } else { r }", "r", "margin_adl_floor: no minimum"),
    (KERN, "mul_div(ADL_ONE, oi, raw)", "mul_div(ADL_ONE, raw, oi)", "derive_adl"),
    (KERN, "let r1 = if c == 0 { 1 } else { c };\n    min64(r1, raw_leg)", "let r1 = if c == 0 { 1 } else { c };\n    r1", "proportional_raw_red"),
    (KERN, "(if r < qty { qty } else { r }, 0)", "(if r < qty { r } else { qty }, 0)", "post_adl_raw_add"),
    (KERN, "min64(c1, ois)\n", "c1\n", "proportional_oi_for_raw"),
    (KERN, "if !(red > 0 && r_leg >= red && r_mkt >= red) { return (0, E_PARAMS); }", "", "side_cap_and_red: check removed"),
    (KERN, "let top = min64(need, free_cap);", "let top = need;", "sync_leg_margins"),
    (KERN, "let repay = min64(cap_deb, fronted);", "let repay = cap_deb;", "credit_market_from_loser"),
    (KERN, "if tot_avail >= tot_pnl && pos_pnl <= tot_pnl {", "if tot_avail >= tot_pnl {", "realize_fronted_pnl"),
    (KERN, "{ min64(cap_ins - fronted, ins) }", "{ cap_ins - fronted }", "realize_winner_pnl"),
    (KERN, "let gain = min64(raw_gain, room);", "let gain = raw_gain;", "credit_sat_gain"),
    (KERN, "let lock_deb = min64(rem2, leg_lock);", "let lock_deb = rem2;", "settle_firewall_loss"),
    (KERN, "red_l2 = rl_l;", "red_l2 = rm_l;", "bilateral_reduce_core"),
    (CORE, "{ dk } else { mul_div(oi_w, dk, r_w) }", "{ dk } else { mul_div_ceil(oi_w, dk, r_w) }", "winner_gain_k: rounded up"),
    (CORE, "{ dk } else { mul_div_ceil(oi_l, dk, r_l) }", "{ dk } else { mul_div(oi_l, dk, r_l) }", "apply_side_pay: loss rounded down"),
    (CORE, "let fund_cap = min64(max_fd, rem_budget);", "let fund_cap = max_fd;", "update_oracle: funding without the budget"),
    (CORE, "net_delta = diff.wrapping_add(fund_e6); }\n        else if diff >= fund_e6 { net_long = true;", "net_delta = diff.wrapping_add(fund_e6).wrapping_add(1); }\n        else if diff >= fund_e6 { net_long = true;", "update_oracle: net_delta"),
    (CORE, "|| req_qty == 0 || req_qty >= raw_b { raw_b }", "|| req_qty == 0 { raw_b }", "liquidate: close larger than the position"),
    (CORE, "let liq_fee = min64(max_fee, avail);", "let liq_fee = max_fee;", "liquidate: fee larger than the funds"),
    (CORE, "if !(amt > 0 && amt <= avail) { return E_PARAMS; }", "", "claim_reward: check removed"),
    (INS, "new_tot = tot + minted;", "new_tot = tot + minted / 2;", "deposit: total grows by less than minted"),
    (INS, "let new_sh = old_sh + minted;", "let new_sh = old_sh;", "deposit: shares not credited"),
    (INS, "let new_tot = tot - burn;", "let new_tot = tot;", "withdraw: total not reduced"),
    (INS, "if delay > 0 { pending - burn } else { pending };", "if delay > 0 { pending } else { pending };", "withdraw: request not reduced"),
    (KERN, "if active && im0 < min_mm { min_mm }", "if active && im0 < min_mm { im0 }", "sync_leg_margins: below the minimum"),
    (KERN, "else if raw_b == r { oi }", "else if raw_b == r { r }", "close_single_leg_side"),
    (CORE, "let fee_lock = liq_fee - fee_free;", "let fee_lock = liq_fee;", "liquidate: fee charged twice"),
    (CORE, "{ mul_div(pos_pnl, num, den) };", "{ mul_div(pos_pnl, den, num) };", "claim_resolved: share upside down"),
    (CORE, "let rem = free_cap - amount;", "let rem = free_cap;", "withdraw_collateral: rest not reduced"),
    (CORE, "let rem_raw = raw_b - raw_close;", "let rem_raw = raw_b;", "liquidate: rest of the position"),
    (CORE, "let rem_oi = min_oi - eff;", "let rem_oi = min_oi;", "liquidate: rest of the open interest"),
    # ---------------- rc: arithmetic and fees
    (RC, "{ if a < b { a } else { b } }", "{ if a < b { b } else { a } }", "rc min64"),
    (RC, "{ if a > b { a } else { b } }", "{ if a > b { b } else { a } }", "rc max64"),
    (RC, "{ ((a as u128) * (b as u128) / (d as u128)) as u64 }", "{ (((a as u128) * (b as u128) + 1) / (d as u128)) as u64 }", "rc mdiv: rounded up"),
    (RC, "while i < e {", "while i + 1 < e {", "pow10: one power less"),
    (RC, "let pb = load_u16(x.wrapping_add(5)) as u64;\n    if cb + ib + pb != BPS {", "let pb = load_u16(x.wrapping_add(5)) as u64;\n    if cb + ib + pb > BPS {", "init_config: shares not equal to 100%"),
    (RC, "let pb = load_u16(x.wrapping_add(6)) as u64;\n        if cb + ib + pb != BPS {", "let pb = load_u16(x.wrapping_add(6)) as u64;\n        if cb + ib + pb < BPS {", "set_config: shares above 100%"),
    (RC, "if md > BPS || bo > BPS {", "if md > BPS {", "set_tier: bonus above 100%"),
    (RC, "mdiv(avail, creator_bps + bonus, BPS)", "mdiv(avail, creator_bps + bonus + 1, BPS)", "claim_fees: one extra bps for the creator"),
    (RC, "mdiv(avail, creator_bps + bonus, BPS)", "mdiv(avail, creator_bps + bonus, BPS - 1)", "claim_fees: creator share of a smaller whole"),
    (RC, "mdiv(avail, platform_bps - bonus, BPS)", "mdiv(avail, platform_bps, BPS)", "claim_fees: bonus not taken from the platform share"),
    (RC, "mdiv(avail, platform_bps - bonus, BPS)", "(mdiv(avail, platform_bps - bonus, BPS) / 2)", "claim_fees: half for the platform, the rest to the fund"),
    (RC, "let is = avail - cs - ps;", "let is = avail - cs;", "claim_fees: platform share paid twice"),
    (RC, "let is = avail - cs - ps;", "let is = (avail - cs - ps) / 2;", "claim_fees: part of the fee lost"),
    (RC, "if disc > max_disc {", "if disc > max_disc + 1 {", "trade: discount above the allowed one"),
    (RC, "mdiv(fee, disc, 2 * BPS)", "mdiv(fee, disc, BPS)", "trade: refund from the whole fee, not from half"),
    # ---------------- rc: price
    (RC, "if age > max_age {", "if age > max_age + 1 {", "pyth: stale price"),
    (RC, "if conf_bps > max_conf {", "if conf_bps > max_conf + 1 {", "pyth: wide confidence"),
    (RC, "pow10((0 - e6) as u64)", "pow10((1 - e6) as u64)", "pyth: wrong power, negative exponent"),
    (RC, "{ p * pow10(e6 as u64) * scale }", "{ p * pow10(e6 as u64) }", "pyth: scale lost"),
    (RC, "if qres == 0 { return (0, 0, R_NO_LIQ); }", "", "pool_price: empty liquidity"),
    (RC, "        if px == 0 || px > 1_000_000_000_000 {", "        if px == 0 {", "pool_price: DAMM without the upper bound"),
    (RC, "* (scale as u128) / (qres as u128);\n    if px == 0 || px > 1_000_000_000_000 {", "* (scale as u128) / (qres as u128);\n    if px > 1_000_000_000_000 {", "pool_price: zero price"),
    (RC, "let px: u128 = (bres as u128) * 1_000_000u128 * (scale as u128) / (qres as u128);", "let px: u128 = (bres as u128) * 1_000_000u128 * (scale as u128) / (qres as u128) + 1;", "pool_price: one unit too many"),
    (RC, "let px: u128 = if !flipped {", "let px: u128 = if flipped {", "pool_price: DAMM sides swapped"),
    (RC, "if px > 1_000_000_000_000 { return 0; }", "", "clmm_tick_px: without the upper bound"),
    (RC, "let px: u128 = if t < 0 {", "let px: u128 = if t > 0 {", "clmm_tick_px: tick sign"),
    (RC, "let mut v: u128 = 1u128 << 64;", "let mut v: u128 = 1u128 << 65;", "clmm_tick_px: scale"),
    (RC, "let w = min64(now.wrapping_sub(ts), CL_WINDOW);", "let w = now.wrapping_sub(ts);", "clmm_price: weight of the last price above the window"),
    (RC, "ts.wrapping_sub(max64(pts, start));", "ts.wrapping_sub(pts);", "clmm_price: weight outside the window"),
    (RC, "    if ts > start { return (0, 0, R_STALE); }", "", "clmm_price: window not filled"),
    (RC, "if idx == 0 { 99 }", "if idx == 0 { 100 }", "clmm_price: record outside the ring"),
    (RC, "while ts > start && k < 99 {", "while ts > start && k < 100 {", "clmm_price: 101 segments"),
    (RC, "if px == 0 || s == 0 ||", "if s == 0 ||", "clmm_price: zero price"),
    (RC, "* (mul as u128)) >> 32;", "* (mul as u128)) >> 31;", "clmm_price: spot doubled"),
    (RC, "if spot == 0 || spot > 1_000_000_000_000 {", "if spot == 0 {", "clmm_price: spot without the upper bound"),
    (RC, "((l * s32) >> 32) / 200;", "((l * s32) >> 32) / 20;", "clmm_price: liquidity 10 times too high"),
    (RC, "/ mark).wrapping_add(1)", "/ mark)", "clmm_gap: rounded down"),
    (RC, "if spot > mark { spot.wrapping_sub(mark) }", "if spot > mark { spot.wrapping_sub(mark) / 2 }", "clmm_gap: half of the gap"),
    (RC, "const CL_MAX_GAP: u64 = 100;", "const CL_MAX_GAP: u64 = 101;", "clmm_open: gap above 1%"),
    (RC, "if (side == 0) != (spot > mark) {", "if (side == 0) == (spot > mark) {", "clmm_extra: charge on the wrong side"),
    # ---------------- rc: market parameters and leverage
    (RC, "let im = BPS / max_lev;", "let im = BPS / max_lev / 2;", "risk_params: half the initial margin"),
    (RC, "let mm = im / 2;", "let mm = im / 3;", "risk_params: lower maintenance margin"),
    (RC, "let liq = mm / 5;", "let liq = mm / 4;", "risk_params: higher penalty"),
    (RC, "min64(1500, im - mm)", "min64(1501, im - mm)", "risk_params: step above 15%"),
    (RC, "if k5 + l5 <= mm && mm + mv <= im { break; }", "if k5 <= mm && mm + mv <= im { break; }", "risk_params: penalty not counted"),
    (RC, "        mv -= 1;", "        mv -= mv;", "risk_params: the price can freeze"),
    (RC, "max_lev >= 1 && max_lev <= 50 &&", "max_lev >= 1 &&", "create_market: leverage above 50"),
    (RC, "start_lev <= max_lev &&", "", "create_market: starting leverage above the maximum"),
    (RC, "sexp <= 12 &&", "sexp <= 13 &&", "create_market: scale"),
    (RC, "&& max_fund <= 1000)", ")", "create_market: funding cap"),
    (RC, "if lim > maxl { lim = maxl; }", "", "lev_limit: above the maximum"),
    (RC, "if lim > thin_lev {", "if lim < thin_lev {", "lev_limit: a thin pool raises leverage"),
    (RC, "(lim as u128) * (coll as u128) {", "(lim as u128) * (coll as u128) + 1 {", "trade: leverage above the limit"),
    (RC, "mdiv(traw1, trade_mark, 1_000_000)", "mdiv(traw1, trade_mark, 2_000_000)", "trade: position value halved"),
    # ---------------- rc: price movement and funding
    (RC, "{ raw_mm >> 1 }", "{ raw_mm + 1 }", "crank: step limit too high"),
    (RC, "{ newp = old + max_allowed; }", "{ newp = old + max_allowed + 1; }", "crank: step up above the limit"),
    (RC, "{ newp = old - max_allowed; }", "{ newp = old - max_allowed - 1; }", "crank: step down above the limit"),
    (RC, "if target > old + max_allowed {", "if target > old {", "crank: overshoots the oracle price"),
    (RC, "let rate = min64(mdiv(ld(m, MC_FUND_K), hraw, ld(m, MC_DEPTH)), max_fund);", "let rate = mdiv(ld(m, MC_FUND_K), hraw, ld(m, MC_DEPTH));", "crank: rate without the cap"),
    (RC, "fe6 = min64(want, min64(rem, cap));", "fe6 = min64(want, cap);", "crank: funding above the step limit"),
    (RC, "fe6 = min64(want, min64(rem, cap));", "fe6 = min64(rem, cap);", "crank: funding above the rate"),
    (RC, "let dt = min64(cur - last, SLOTS_8H * 10);", "let dt = cur - last;", "crank: time without the cap"),
    (RC, "if hlong { fsign = 1; }", "if !hlong { fsign = 1; }", "crank: the wrong side pays"),
    # ---------------- rc: trade price
    (RC, "if buy { hs0 - (qty as i128) } else { hs0 + (qty as i128) }", "if buy { hs0 + (qty as i128) } else { hs0 - (qty as i128) }", "trade: house book moves the wrong way"),
    (RC, "{ (0 - hs1) as u64 }", "{ (1 - hs1) as u64 }", "trade: absolute size of the house position"),
    (RC, "{ max_bps - 1 }", "{ max_bps }", "trade: price offset reaches the limit"),
    (RC, "let delta = mdiv(mark, bps, BPS);", "let delta = mdiv(mark, bps, BPS) + 1;", "trade: offset above the rate"),
    (RC, "let px = if buy { mark + delta } else { mark - delta };", "let px = if buy { mark - delta } else { mark + delta };", "trade: offset in favour of the trader"),
    (RC, "if buy && px > limit { return R_SLIPPAGE; }", "", "trade: buy above the price limit"),
    (RC, "if !buy && px < limit { return R_SLIPPAGE; }", "", "trade: sell below the price limit"),
    # ---------------- rc: liquidation
    (RC, "if !(eq < need) {", "if !(eq <= need) {", "liquidate: healthy position"),
    (RC, "if raws == 0 || oi >= raws { raw_b }", "if raws == 0 || oi >= raws { raws }", "liquidate: closed more than the position"),
    (RC, "let fee = min64(full_fee, cap);", "let fee = full_fee;", "liquidate: penalty above the collateral left"),
    (RC, "mdiv(q, liq_mark, 1_000_000)", "mdiv(q, liq_mark, 100_000)", "liquidate: position value too high"),
    (RC, "    if li == 8 { return R_BAD_PARAMS; }", "", "liquidate: read past the end of the portfolio"),
    # ---------------- rc: CPI tables
    (RC, "while k < n && s < 15 {", "while k < n && s < 21 {", "trade: more than 20 accounts in the CPI"),
    (RC, "let mut s: u64 = 7;\n    while k < n && s < 18 {", "let mut s: u64 = 7;\n    while k < n && s < 21 {", "withdraw: more than 20 accounts in the CPI"),
    (RC, "let mut k: u64 = 13;\n    while k < n && s < 18 {", "let mut k: u64 = 13;\n    while k < n && s < 21 {", "liquidate: more than 20 accounts in the CPI"),
    (RC, "while k < n && k < 24 {", "while k < n && k < 28 {", "liquidate vs house: more than 20 accounts in the CPI"),
    (RC, "seed2(3, X_TMP + 16, 8); 4 }", "seed2(4, X_TMP + 16, 8); 4 }", "create_market: a fifth seed"),
]

# These goals are closed by a hand-written proof, so the prover complains about the proof and prints no open goal.
# The counterexamples show that the contract is false for the broken code.
BY_HAND = {
    "margin_req: margin below the exact value": "counterexample eff = mark = bps = 1: the broken code gives 0 and the contract asks for 1 <= 0",
    "claim_fees: half for the platform, the rest to the fund": "counterexample avail = 1000000, shares 40% and 40%: the fund gets 400000 and the contract asks for less than 200002",
}

only = os.environ.get("ONLY")
MUTANTS = [m for m in MUTANTS if only in (None, m[0].split("/")[0])]
passed = 0
survivors, refused_early = [], []
for path, old, new, name in MUTANTS:
    source = crates / path
    text = source.read_text()
    if text.count(old) != 1:
        print(f"BAD LIST        {name}: the line occurs {text.count(old)} times")
        sys.exit(2)
    for file in [INS, LAY, CORE, KERN, RC]:
        shutil.copyfile(crates / file, work / file)
    (work / path).write_text(text.replace(old, new))
    crate = path.split("/")[0]
    target = f"//{crate}:{crate}"
    run = subprocess.run(command + [target], cwd=work, capture_output=True, text=True)
    output = run.stdout + run.stderr
    goals = re.findall(r"^\s+goal ([^,\n]+), line (\d+)", output, re.M)
    if run.returncode == 0:
        survivors.append(name)
        print(f"ACCEPTED (bad)  {name}", flush=True)
    elif goals:
        passed += 1
        print(f"refused         {name}: " + "; ".join(f"{g} (line {l})" for g, l in goals[:4]), flush=True)
    elif name in BY_HAND:
        passed += 1
        print(f"refused         {name}: the hand-written proof does not fit the broken code; {BY_HAND[name]}", flush=True)
    else:
        first = next((line for line in output.split("\n") if line.startswith("error")), "no error text")
        refused_early.append(name)
        print(f"OTHER ERROR     {name}: {first[:200]}", flush=True)
print(f"\ntotal {len(MUTANTS)}, refused at a goal {passed}, accepted {len(survivors)}, failed for another reason {len(refused_early)}")
sys.exit(bool(survivors or refused_early))
