#!/usr/bin/env python3
"""Writes the Rattle contracts into a copy of the insurance and core sources without moving any line or column of code.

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
