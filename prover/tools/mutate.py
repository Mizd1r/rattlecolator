#!/usr/bin/env python3
"""Checks that the contracts have teeth: breaks the CODE (not the contract) in a copy of the crate and expects a refusal.

    mutate.py CRATES WORK_COPY COMMAND...     COMMAND gets the bazel target as its last argument and runs in the copy

tools/mutants.sh runs it. A mutant that the prover accepts means that no contract covers the broken line.
"""
import re
import shutil
import subprocess
import sys
from pathlib import Path

crates, work, command = Path(sys.argv[1]), Path(sys.argv[2]), sys.argv[3:]
INS, LAY = "ins/src/lib.rt", "ins/src/layout.rt"
CORE, KERN = "core_perc/src/lib.rt", "core_perc/src/kern.rt"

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
]

# This goal is closed by a hand-written proof, so the prover complains about the proof and prints no open goal.
# The counterexample shows that the contract is false for the broken code.
BY_HAND = {
    "margin_req: margin below the exact value": "counterexample eff = mark = bps = 1: the broken code gives 0 and the contract asks for 1 <= 0",
}

passed = 0
survivors, refused_early = [], []
for path, old, new, name in MUTANTS:
    source = crates / path
    text = source.read_text()
    if text.count(old) != 1:
        print(f"BAD LIST        {name}: the line occurs {text.count(old)} times")
        sys.exit(2)
    for file in [INS, LAY, CORE, KERN]:
        shutil.copyfile(crates / file, work / file)
    (work / path).write_text(text.replace(old, new))
    target = "//ins:ins" if path.startswith("ins") else "//core_perc:core_perc"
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
