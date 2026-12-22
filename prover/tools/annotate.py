#!/usr/bin/env python3
"""Writes the Rattle contracts into a copy of the ins, core and rc sources without moving any line or column of code.

rattlec skips requires/ensures/prove!, but it stores the place of every overflow check (file:line:column) in the .so.
So a contract takes the place of a comment line or goes to the end of a line, and the function body keeps its line
and column. tools/check-hash.sh checks the result.

    annotate.py REPOSITORY_ROOT OUTPUT_DIR
"""
import sys
from pathlib import Path

app, out = Path(sys.argv[1]), Path(sys.argv[2])


class File:
    def __init__(self, name):
        self.name = name
        self.lines = (app / name).read_text().split("\n")
        self.count = len(self.lines)

    def find(self, start):
        found = [i for i, line in enumerate(self.lines) if line.startswith(start)]
        assert len(found) == 1, (self.name, start, found)
        return found[0]

    def lift(self, start, clauses, onto=None):
        """The signature and the contract move one line up (over a comment), the body stays in place.

        If the line above is the end of another function, they are added to the end of that line."""
        i = self.find(start)
        line = self.lines[i]
        at = line.index("{")
        head = line[:at].rstrip() + " " + clauses
        above = self.lines[i - 1]
        if above.lstrip().startswith("//"):
            self.lines[i - 1] = head
        else:
            assert above.rstrip().endswith("}"), above
            self.lines[i - 1] = above + " " + head
        self.lines[i] = " " * at + line[at:]

    def clause(self, start, clauses):
        """The contract goes on the same line before `{`: fine when the body is below or has no checks."""
        i = self.find(start)
        line = self.lines[i]
        at = line.index("{")
        self.lines[i] = line[:at] + clauses + " " + line[at:]

    def prove(self, line, claim):
        """prove! at the end of a line that occurs exactly once."""
        found = [i for i, it in enumerate(self.lines) if it.strip() == line]
        assert len(found) == 1, (self.name, line, found)
        self.lines[found[0]] += " prove! { %s };" % claim

    def after(self, code, claim, nth=0, of=1):
        """prove! right after a piece of code inside a line that has no checks further on."""
        found = [i for i, it in enumerate(self.lines) if code in it]
        assert len(found) == of, (self.name, code, found)
        i = found[nth]
        self.lines[i] = self.lines[i].replace(code, code + " prove! { %s };" % claim, 1)

    def instead(self, comment, claim):
        """prove! in place of a comment line."""
        found = [i for i, it in enumerate(self.lines) if it.strip() == comment]
        assert comment.startswith("//") and len(found) == 1, (self.name, comment, found)
        i = found[0]
        self.lines[i] = self.lines[i][: self.lines[i].index("//")] + "prove! { %s };" % claim

    def save(self):
        assert len(self.lines) == self.count
        path = out / self.name
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text("\n".join(self.lines))


MAX = "2 ^ 64"

layout = File("programs/common/layout.rt")
layout.lift("pub fn sat_add(", "ensures { result ≡ min (a + b) (2 ^ 64 - 1) }")
layout.clause("pub fn fits(", "ensures { result ≡ true ↔ x < 2 ^ 64 }")
layout.lift("pub fn mul_div_ok(", "ensures { result ≡ true ↔ (0 < d) × (a * b / d < 2 ^ 64) }")
layout.lift(
    "pub fn mul_div(",
    "requires { 0 < d } requires fits { a * b / d < 2 ^ 64 } "
    "ensures floor { result ≡ a * b / d } ensures below { result * d ≤ a * b } ensures tight { a * b < result * d + d }",
)
layout.save()

ins = File("programs/ins/ins.rt")
ins.clause("fn pool_cash(", "ensures { result ≡ specs.cash k m.now.insurance m.now.buffer }")
ins.clause("fn nav_of(", "ensures { result ≡ min (specs.nav k m.now.insurance m.now.ins_fronted m.now.buffer) (2 ^ 64 - 1) }")
ins.lift("fn mint_by_halves(", "ensures { result ≡ true ↔ (k ≡ 0) × (2 ^ 64 ≤ m.now.insurance + m.now.ins_fronted) }")
ins.clause(
    "fn half_den(",
    "ensures low { m.now.insurance + m.now.ins_fronted ≤ 2 * result } "
    "ensures high { 2 * result ≤ m.now.insurance + m.now.ins_fronted + 1 }",
)

# deposit
NAV = "specs.nav k m.old.insurance m.old.ins_fronted m.old.buffer"
ins.prove("new_tot = nav + amount;", "minted + 1000 ≡ amount")
ins.prove("minted = mul_div(amount >> 1, tot, hd);", f"minted * ({NAV}) ≤ amount * tot")
ins.prove("minted = mul_div(amount, tot, nav);", f"minted * ({NAV}) ≤ amount * tot")
ins.prove("new_tot = tot + minted;", f"(new_tot ≡ tot + minted) × (({NAV}) * new_tot ≤ (({NAV}) + amount) * tot)")
ins.prove("let new_sh = old_sh + minted;", "new_sh ≡ old_sh + minted")
# withdraw
ins.prove("cap_limit = mul_div(burn, exit_cap, pending);", "(burn ≤ pending) × (cap_limit ≤ exit_cap)")
ins.prove("let live_payout = mul_div(burn, cash, tot);", "live_payout ≤ cash")
ins.prove(
    "let payout = if live_payout <= cap_limit { live_payout } else { cap_limit };",
    "(payout ≤ cash) × (payout ≤ cap_limit) × (payout * tot ≤ burn * cash)",
)
ins.prove(
    "let new_tot = tot - burn;",
    "(new_tot + burn ≡ tot) × (new_rec + burn ≡ cur_sh) × (new_rec ≤ new_tot) × (cash * new_tot ≤ (cash - payout) * tot)",
)
ins.prove("let new_pending = if delay > 0 { pending - burn } else { pending };", "0 < delay → new_pending + burn ≡ pending")
ins.prove(
    "let new_cap = if delay > 0 { if new_pending == 0 { 0 } else { exit_cap - cap_limit } } else { exit_cap };",
    "0 < delay → new_cap + payout ≤ exit_cap",
)
# request
ins.prove("let cap = mul_div(req, nav, tot);", "(req ≤ cur_sh) × (cap * tot ≤ req * nav) × (cur_sh ≤ tot → cap ≤ nav)")
ins.save()

# ---------------------------------------------------------------- core: PnL, margin, liquidation, funding
kern = File("programs/core/kern.rt")
kern.clause("pub fn min64(", "ensures { result ≡ min a b }")
kern.clause("pub fn ck_add(", "ensures ok { result.1 ≡ 0 → result.0 ≡ a + b } ensures refused { result.1 ≢ 0 → 2 ^ 64 ≤ a + b }")
kern.clause("pub fn mul_div(", "ensures floor { result ≡ a * b / d } ensures divisor { 0 < d }")
kern.clause("pub fn mul_div_ceil(", "ensures divisor { 0 < d } ensures covers { a * b ≤ result * d } ensures tight { result * d < a * b + d }")
kern.lift("pub fn mul_hi(", "ensures { result ≡ a * b / 2 ^ 64 }")
kern.clause(
    "pub fn mul_div_ceil_sat(",
    "ensures covers { 0 < d → (result ≡ 2 ^ 64 - 1) ⊎ (a * b ≤ result * d) } ensures tight { 0 < d → result * d < a * b + d }",
)
kern.clause("pub fn mul_div_sat(", "ensures { 0 < d → result ≡ min (a * b / d) (2 ^ 64 - 1) }")
kern.clause("pub fn eff_qty_ceil(", "ensures bound { result ≤ raw_b } ensures covers { oi < raw → raw_b * oi ≤ result * raw }")
kern.clause("pub fn leg_close_cap(", "ensures bound { result ≤ raw_b } ensures below { oi < raw → result * raw ≤ raw_b * oi }")
kern.clause("pub fn margin_req(", "ensures { eff * mark * bps ≤ result * 1000000 * 10000 }")
kern.clause(
    "pub fn margin_adl_floor(",
    "ensures at_least { eff * mark * bps ≤ result * 1000000 * 10000 } ensures floor { 0 < eff → floor ≤ result }",
)
kern.clause("pub fn derive_adl(", "ensures { result ≤ 1000000000 }")
kern.clause("pub fn proportional_raw_red(", "ensures { result ≤ raw_leg }")
kern.clause("pub fn post_adl_raw_add(", "ensures { result.1 ≡ 0 → qty ≤ result.0 } ensures exact { result.1 ≡ 0 → ois < raws → result.0 ≡ qty * raws / ois }")
kern.clause("pub fn proportional_oi_for_raw(", "ensures { result ≤ ois }")
kern.clause(
    "pub fn side_cap_and_red(",
    "ensures { result.1 ≡ 0 → (0 < result.0) × (result.0 ≤ r_leg) × (result.0 ≤ r_mkt) × (qty ≤ ois) }",
)
kern.prove("let red = if oi == 0 || r == 0 { 0 } else if raw_b == r { oi } else { mul_div(raw_b, oi, r) };", "red ≤ oi")
kern.prove("let top = min64(need, free_cap);", "(top ≤ free_cap) × (old_lock + top ≤ new_mm)")
kern.prove("let to_r = cap_deb - repay;", "(repay + to_r ≡ cap_deb) × (repay ≤ fronted)")
kern.prove("let from_ins = pos_pnl - from_r;", "(from_r + from_ins ≡ pos_pnl) × (from_r ≤ r_pool) × (from_ins ≤ avail_ins)")
kern.prove("let avail = if cap_ins > fronted { min64(cap_ins - fronted, ins) } else { 0 };", "avail ≤ ins")
kern.prove("let gain = min64(raw_gain, room);", "(gain ≤ raw_gain) × (cur_tot + gain < 2 ^ 64) × (pos_pnl + gain < 2 ^ 64)")
# On its own line, before `leg_lock - lock_deb`: further down the subtraction check would stop broken code by itself.
kern.prove("let lock_deb = min64(rem2, leg_lock);", "lock_deb ≡ min rem2 leg_lock")
kern.prove(
    "let cap_deb = free_deb + lock_deb;",
    "(burned + cap_deb + (rem2 - lock_deb) ≡ loss) × (free_deb ≡ min rem1 free_cap)",
)
kern.prove(
    "let new_im = if active && im0 < min_mm { min_mm } else { im0 };",
    "active ≡ true → (min_mm ≤ new_mm) × (min_mm ≤ new_im)",
)
kern.prove(
    "let rm_s2 = rm_s - red_s2;",
    "(rm_l2 + red_l2 ≡ rm_l) × (rm_s2 + red_s2 ≡ rm_s) × (red_l2 ≤ rl_l) × (red_s2 ≤ rl_s)",
)
kern.save()

core = File("programs/core/core.rt")
core.clause("fn winner_gain_k(", "ensures bound { result ≤ dk } ensures below { result * r_w ≤ oi_w * dk }")
core.prove(
    "let loss = if r_l == 0 { dk } else { mul_div_ceil(oi_l, dk, r_l) };",
    "oi_w ≡ oi_l → 0 < r_l → gain * r_w ≤ loss * r_l",
)
core.prove("let fund_cap = min64(max_fd, rem_budget);", "diff + fund_cap ≤ max_allowed")
core.prove("if net_delta > 0 {", "net_delta ≤ diff + fund_e6")
core.prove(
    "let raw_close = if shortfall > 0 || (free_cap == 0 && leg_lock == 0) || req_qty == 0 || req_qty >= raw_b { raw_b } else { req_qty };",
    "raw_close ≤ raw_b",
)
core.prove("let rem_raw = raw_b - raw_close;", "rem_raw + raw_close ≡ raw_b")
core.prove("let rem_oi = min_oi - eff;", "rem_oi + eff ≡ min_oi")
core.prove(
    "let pay = if den == 0 || pos_pnl == 0 { 0 } else { mul_div(pos_pnl, num, den) };",
    "(pay * den ≤ pos_pnl * num) × (num ≤ den → pay ≤ pos_pnl)",
)
core.prove("if !(amt > 0 && amt <= avail) { return E_PARAMS; }", "(0 < amt) × (amt ≤ avail)")
core.prove("let rem = free_cap - amount;", "rem + amount ≡ free_cap")
core.prove("let liq_fee = min64(max_fee, avail);", "liq_fee ≤ avail")
core.prove("let fee_lock = liq_fee - fee_free;", "(fee_free ≤ free_cap) × (fee_lock ≤ leg_lock) × (fee_free + fee_lock ≡ liq_fee)")
core.save()


# ---------------------------------------------------------------- rc: markets, price, platform fees
# Names such as creator_bps and max_disc exist only in crate/, tools/name_reads.py adds them.
rc = File("programs/rc/rc.rt")
rc.clause("fn min64(", "ensures { result ≡ min a b }")
rc.clause("fn max64(", "ensures { result ≡ max a b }")
rc.lift(
    "fn mdiv(",
    "ensures divisor { 0 < d } ensures below { result * d ≤ a * b } ensures word { result ≡ a * b / d % 2 ^ 64 } "
    "ensures exact { a * b / d < 2 ^ 64 → result ≡ a * b / d }",
)
rc.clause("fn pow10(", "ensures { result ≡ 10 ^ e }")

# fees
split = "if cb + ib + pb != BPS { return R_BAD_PARAMS; }"
for nth in 0, 1:
    rc.after(split, "cb + ib + pb ≡ 10000", nth, 2)
rc.prove("if md > BPS || bo > BPS { return R_BAD_PARAMS; }", "(md ≤ 10000) × (bo ≤ 10000)")
rc.prove(
    "let is = avail - cs - ps;",
    "(cs + ps + is ≡ avail) × (bonus ≤ platform_bps) "
    "× (cs * 10000 ≤ avail * (creator_bps + bonus)) × (ps * 10000 ≤ avail * (platform_bps - bonus)) }; "
    "prove! { ((cs + ps) * 10000 ≤ avail * (creator_bps + platform_bps)) "
    "× (creator_bps + platform_bps ≤ 10000 → avail * (10000 - (creator_bps + platform_bps)) ≤ is * 10000) }; "
    "prove! { (creator_bps + platform_bps ≤ 10000 → is * 10000 < avail * (10000 - (creator_bps + platform_bps)) + 20000)",
)
rc.prove("if disc > ld(dat(9), T_MAX_DISC) { return R_BAD_PARAMS; }", "disc ≤ max_disc")
rc.prove("let rb = mdiv(fee, disc, 2 * BPS);", "(rb * 20000 ≤ fee * disc) × (disc ≤ 10000 → 2 * rb ≤ fee)")

# oracle price
rc.prove("if age > ld(cfg_dat(), CF_PYTH_AGE) { return (0, 0, R_STALE); }", "age ≤ max_age")
rc.prove(
    "if mdiv(conf, BPS, p) > ld(cfg_dat(), CF_MAX_CONF) { return (0, 0, R_STALE); }",
    "conf * 10000 < 2 ^ 64 * p → conf * 10000 < (max_conf + 1) * p",
)
rc.prove(
    "let core_px = if e6 >= 0 { p * pow10(e6 as u64) * scale } else { mdiv(p, scale, pow10((0 - e6) as u64)) };",
    "((k : ℕ) → e6 ≡ pos k → core_px ≡ p * 10 ^ k * scale) "
    "× ((k : ℕ) → 0 < k → e6 +ℤ pos k ≡ pos 0 → core_px * 10 ^ k ≤ p * scale) "
    "× ((k : ℕ) → 0 < k → e6 +ℤ pos k ≡ pos 0 → p * scale / 10 ^ k < 2 ^ 64 → core_px ≡ p * scale / 10 ^ k)",
)
PRICE = "(0 < result.0) × (result.0 ≤ 1000000000000)"
rc.clause("fn pool_price(", "ensures { result.2 ≡ 0 → %s × (0 < result.1) }" % PRICE)
band = "if px == 0 || px > 1_000_000_000_000 { return (0, 0, R_BAD_ORACLE); }"
rc.after(
    band,
    "(flipped ≡ false → px * s * s ≤ 1000000 * scale * 2 ^ 128) × (flipped ≡ true → px * 2 ^ 128 ≤ s * s * (1000000 * scale))",
    0, 2,
)
rc.after(
    band,
    "(px * qres ≤ bres * 1000000 * scale) × (bres * 1000000 * scale < px * qres + qres)",
    1, 2,
)
rc.clause(
    "fn clmm_tick_px(",
    "ensures bound { result ≤ 1000000000000 } ensures up { 0 < result → pos 0 ≤ℤ t → mul ≤ result } "
    "ensures down { t <ℤ pos 0 → result ≤ mul }",
)
rc.clause("fn clmm_price(", "ensures { result.2 ≡ 0 → %s }" % PRICE)
rc.prove("total = w;", "total + max ts start ≡ now")
rc.prove("if ts > start { return (0, 0, R_STALE); }", "(600 ≤ total) × (n ≤ 100)")
rc.prove("let spot: u128 = (((s32 * s32) >> 32) * (mul as u128)) >> 32;", "spot * 2 ^ 128 ≤ s * s * mul")
rc.prove("if spot == 0 || spot > 1_000_000_000_000 { return (0, 0, R_BAD_ORACLE); }", "(0 < spot) × (spot ≤ 1000000000000)")
rc.prove("let liq: u128 = ((l * s32) >> 32) / 200;", "liq * 200 * 2 ^ 64 ≤ l * s")
rc.clause(
    "fn clmm_gap(",
    "ensures covers { spot ≤ 1000000000000 → mark ≤ 1000000000000 → 0 < mark → "
    "(spot * 10000 < mark * 10000 + result * mark) × (mark * 10000 < spot * 10000 + result * mark) } "
    "ensures tight { spot ≤ 1000000000000 → mark ≤ 1000000000000 → 0 < mark → "
    "result * mark ≤ max (spot - mark) (mark - spot) * 10000 + mark }",
)
rc.prove(
    "if clmm_gap(ld(m, MC_LAST_PX), ld(mk, MK_MARK)) > CL_MAX_GAP { return R_ORACLE_GAP; }",
    "open_spot ≤ 1000000000000 → open_mark ≤ 1000000000000 → 0 < open_mark → "
    "(open_spot * 100 < open_mark * 101) × (open_mark * 99 < open_spot * 100)",
)

# market parameters, collateral and leverage
rc.clause(
    "fn risk_params(",
    "ensures initial { result.0 ≡ 10000 / max_lev } ensures maintenance { result.1 ≡ result.0 / 2 } "
    "ensures penalty { result.2 ≡ result.1 / 5 } ensures step { (result.3 ≤ 1500) × (result.1 + result.3 ≤ result.0) } "
    "ensures survives { specs.worst result.2 result.3 ≤ result.1 } "
    "ensures alive { 1 ≤ max_lev → max_lev ≤ 50 → 0 < result.3 }",
)
rc.prove(
    "if !(max_lev >= 1 && max_lev <= 50 && start_lev >= 1 && start_lev <= max_lev && thin_lev >= 1) { return R_BAD_PARAMS; }",
    "(1 ≤ start_lev) × (start_lev ≤ max_lev) × (max_lev ≤ 50) × (1 ≤ thin_lev)",
)
rc.prove(
    "if !(depth > 0 && sexp <= 12 && max_fund >= 1 && max_fund <= 1000) { return R_BAD_PARAMS; }",
    "(0 < depth) × (sexp ≤ 12) × (1 ≤ max_fund) × (max_fund ≤ 1000)",
)
rc.prove("if lim > maxl { lim = maxl; }", "lim ≤ maxl")
rc.after("lim = ld(m, MC_THIN_LEV);", "new_lim ≡ thin_lev → (lim ≡ thin_lev) × (lim ≤ maxl)")
rc.prove(
    "if (notional as u128) > (lim as u128) * (coll as u128) { return R_LEVERAGE; }",
    "(notional ≤ lim * coll) × (traw1 * trade_mark < 2 ^ 64 * 1000000 → traw1 * trade_mark < (lim * coll + 1) * 1000000)",
)

# price movement and funding
rc.prove("let max_allowed = mdiv(old, eff, BPS);", "(eff ≤ raw_mm) × (max_allowed * 10000 ≤ old * eff)")
rc.prove(
    "let diff = if newp >= old { newp - old } else { old - newp };",
    "(diff ≤ max_allowed) × (diff ≡ max (newp - old) (old - newp)) "
    "× (newp ≤ max old target) × (min old target ≤ newp)",
)
rc.prove("let rate = min64(mdiv(ld(m, MC_FUND_K), hraw, ld(m, MC_DEPTH)), max_fund);", "rate ≤ max_fund")
rc.prove(
    "fe6 = min64(want, min64(rem, cap));",
    "(diff + fe6 ≤ max_allowed) × (fe6 * 720000000 ≤ old * (rate * dt)) "
    "× (fe6 * 720000000 ≤ old * (max_fund * dt)) × (dt ≤ 720000)",
)
rc.prove("if hlong { fsign = 1; }", "(hlong ≡ true → fsign ≡ 1) × (hlong ≡ false → fsign ≡ 0)")

# trade price
rc.prove(
    "let habs1: u64 = if hs1 < 0 { (0 - hs1) as u64 } else { hs1 as u64 };",
    "hraw0 + qty < 2 ^ 64 → (hlong0 ≡ buy → habs1 ≡ max (hraw0 - qty) (qty - hraw0)) × (hlong0 ≢ buy → habs1 ≡ hraw0 + qty)",
)
rc.prove(
    "if bps >= max_bps { bps = if max_bps > 0 { max_bps - 1 } else { 0 }; }",
    "(bps ≤ max_bps) × (0 < max_bps → bps < max_bps)",
)
rc.prove("let delta = mdiv(mark, bps, BPS);", "delta * 10000 ≤ mark * bps")
rc.prove(
    "let px = if buy { mark + delta } else { mark - delta };",
    "(buy ≡ true → px ≡ mark + delta) × (buy ≡ false → px + delta ≡ mark) "
    "× (px * 10000 ≤ mark * 10000 + mark * max_bps) × (mark * 10000 ≤ px * 10000 + mark * max_bps)",
)
rc.instead(
    "// Core op 11 mode 4: pflL = buyer, pflS = seller; both owners = auth",
    "limit ≢ 0 → (buy ≡ true → px ≤ limit) × (buy ≡ false → limit ≤ px)",
)
rc.prove("if (side == 0) != (spot > mark) { return 0; }", "(side ≡ 0 → mark < spot) × (side ≢ 0 → spot ≤ mark)")

# liquidation against the house book of the market
rc.prove("let lp = f + 144 + li * 104;", "(li < 8) × (lp + 104 ≤ f + 976)")
rc.after("if !(eq < ld(lp, LG_CMM)) { return 116; }", "eq < need")
rc.prove("let q = if raws == 0 || oi >= raws { raw_b } else { mdiv(raw_b, oi, raws) };", "(q ≤ raw_b) × (oi < raws → q * raws ≤ raw_b * oi)")
rc.prove(
    "let fee = min64(mdiv(notional, ld(mk, MK_LIQ_FEE), BPS), ld(dat(6), PF_CAP));",
    "(fee ≤ cap) × (notional * 1000000 ≤ q * liq_mark) × (fee * 10000 ≤ notional * liq_bps)",
)

# heap tables and records in accounts: the index stays inside the table. Every call has to show it.
rc.clause("fn xm(", "requires { slot < 20 }")
rc.clause("fn xi(", "requires { slot < 20 }")
rc.clause("fn xa(", "requires { slot < 20 }")
rc.clause("fn seed2(", "requires { slot < 4 }")
rc.clause("fn find_pda2(", "requires { n < 4 }")
rc.clause("fn clmm_seg(", "requires { n < 100 }")
rc.clause("fn clmm_rec(", "requires { idx < 100 }")
rc.save()
