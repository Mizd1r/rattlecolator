#!/usr/bin/env python3
"""Gives names to the numbers that rc reads from accounts inside an expression, so that checks can refer to them.

    name_reads.py FROM TO

`mdiv(avail, ld(c, CF_CREATOR_BPS) + bonus, BPS)` becomes `let creator_bps = ld(c, CF_CREATOR_BPS);` and
`mdiv(avail, creator_bps + bonus, BPS)`. The order of reads and calculations is the same, but rattlec
lays temporaries out differently, so the bytes of such a build differ. That is why this is an edit of crate/ and not of
annotated/: the code in annotated/ is untouched, and rattlec skips the checks that use these names.
Every replacement has to occur exactly once.
"""
import sys
from pathlib import Path

NAMES = [
    # pyth_price
    ("if age > ld(cfg_dat(), CF_PYTH_AGE) {",
     "let max_age = ld(cfg_dat(), CF_PYTH_AGE); if age > max_age {"),
    ("if mdiv(conf, BPS, p) > ld(cfg_dat(), CF_MAX_CONF) {",
     "let conf_bps = mdiv(conf, BPS, p); let max_conf = ld(cfg_dat(), CF_MAX_CONF); if conf_bps > max_conf {"),
    # clmm_open
    ("if clmm_gap(ld(m, MC_LAST_PX), ld(mk, MK_MARK)) > CL_MAX_GAP {",
     "let open_spot = ld(m, MC_LAST_PX); let open_mark = ld(mk, MK_MARK); if clmm_gap(open_spot, open_mark) > CL_MAX_GAP {"),
    # lev_limit: `if a && b { .. }` without else is `if a { if b { .. } }`
    ("if ld(m, MC_LAST_LIQ) < ld(m, MC_THIN_LIQ) && lim > ld(m, MC_THIN_LEV) { lim = ld(m, MC_THIN_LEV);",
     "if ld(m, MC_LAST_LIQ) < ld(m, MC_THIN_LIQ) { let thin_lev = ld(m, MC_THIN_LEV); if lim > thin_lev { let new_lim = ld(m, MC_THIN_LEV); lim = new_lim;"),
    # trade
    ("if disc > ld(dat(9), T_MAX_DISC) {",
     "let max_disc = ld(dat(9), T_MAX_DISC); if disc > max_disc {"),
    ("let notional = mdiv(traw1, ld(mk, MK_MARK), 1_000_000);",
     "let trade_mark = ld(mk, MK_MARK); let notional = mdiv(traw1, trade_mark, 1_000_000);"),
    # liquidate_vs_house
    ("if !(eq < ld(lp, LG_CMM)) {",
     "let need = ld(lp, LG_CMM); if !(eq < need) {"),
    ("let notional = mdiv(q, ld(mk, MK_MARK), 1_000_000);",
     "let liq_mark = ld(mk, MK_MARK); let notional = mdiv(q, liq_mark, 1_000_000);"),
    ("let fee = min64(mdiv(notional, ld(mk, MK_LIQ_FEE), BPS), ld(dat(6), PF_CAP));",
     "let liq_bps = ld(mk, MK_LIQ_FEE); let full_fee = mdiv(notional, liq_bps, BPS); let cap = ld(dat(6), PF_CAP); let fee = min64(full_fee, cap);"),
    # claim_fees
    ("let cs = mdiv(avail, ld(c, CF_CREATOR_BPS) + bonus, BPS);",
     "let creator_bps = ld(c, CF_CREATOR_BPS); let cs = mdiv(avail, creator_bps + bonus, BPS);"),
    ("let ps = mdiv(avail, ld(c, CF_PLATFORM_BPS) - bonus, BPS);",
     "let platform_bps = ld(c, CF_PLATFORM_BPS); let ps = mdiv(avail, platform_bps - bonus, BPS);"),
]

text = Path(sys.argv[1]).read_text()
lines = text.count("\n")
for old, new in NAMES:
    assert text.count(old) == 1, (text.count(old), old)
    text = text.replace(old, new)
# the closing brace of the nested if in lev_limit
at = text.index("\n", text.index("lim = new_lim;"))
text = text[:at] + " }" + text[at:]
assert text.count("\n") == lines
Path(sys.argv[2]).write_text(text)
