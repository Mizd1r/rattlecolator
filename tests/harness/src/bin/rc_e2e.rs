//! Rattlecolator: end-to-end run of the platform (rc) + the Percolator Core in Rattle (core) + the insurance
//! fund (ins) in LiteSVM (Agave, signature verification, real SPL Token / Token-2022).
//!
//! rc_e2e <core.so> <ins.so> <rc.so>
//!
//! Scenario: config, Dex, a SOL/USD market on Pyth (USDC collateral) and a memecoin market on a PumpSwap pool
//! (collateral in the token itself), creator fund (ins), house capital, traders: open and close long/short
//! with PnL, funding, leverage limit from the fund, thin pool, liquidation (the house takes the position,
//! fee to the fund), fees to creator/fund/platform, LP deposit and withdrawal through the queue, pause
//! (cannot open, can close and withdraw), market close with rent returned.
include!("../rc_common.rs");

fn main() {
    let a: Vec<String> = std::env::args().collect();
    let core_so = std::fs::read(&a[1]).unwrap();
    let ins_so = std::fs::read(&a[2]).unwrap();
    let rc_so = std::fs::read(&a[3]).unwrap();
    let mut rep = Rep { ok: 0, bad: 0 };

    let mut svm = LiteSVM::new();
    let core = Address::new_unique();
    let ins = Address::new_unique();
    let rc = Address::new_unique();
    svm.add_program(core, &core_so).unwrap();
    svm.add_program(ins, &ins_so).unwrap();
    svm.add_program(rc, &rc_so).unwrap();
    let payer = Keypair::new();
    svm.airdrop(&payer.pubkey(), 100_000_000_000).unwrap();
    let (cfg, _) = Address::find_program_address(&[b"cfg"], &rc);
    let (auth, _) = Address::find_program_address(&[b"auth"], &rc);
    let mut e = E { svm, payer, core, ins, rc, slot: 0, cfg, auth };
    e.set_slot(1000);
    let admin = Keypair::new();
    e.svm.airdrop(&admin.pubkey(), 10_000_000_000).unwrap();
    let platform = Keypair::new();

    // ---- InitConfig: fee shares 40% creator / 40% fund / 20% platform
    {
        let mut d = vec![0u8];
        d.extend_from_slice(&4000u16.to_le_bytes());
        d.extend_from_slice(&4000u16.to_le_bytes());
        d.extend_from_slice(&2000u16.to_le_bytes());
        d.extend_from_slice(platform.pubkey().as_ref());
        d.extend_from_slice(core.as_ref());
        d.extend_from_slice(ins.as_ref());
        let ix = Instruction { program_id: rc, accounts: vec![ws(admin.pubkey()), w(cfg), r(sys())], data: d };
        let res = e.send(vec![ix], &[&admin]);
        rep.check("rc InitConfig", res.is_ok(), format!("{:?}", res.err()));
    }

    // ---- mints with a freeze authority: mainnet USDC (EPjF…) is allowed, any other is not (Core 103)
    {
        let usdc_main = Address::from_str_const("EPjFWdd5AufqSSqeM2qN1xzybapC8G4wEGGkZwyTDt1v");
        let frz = Address::new_unique();
        for (m, name, want_ok) in [(usdc_main, "mainnet USDC with freeze authority: InitDex ok", true), (frz, "other mint with freeze authority: InitDex rejected", false)] {
            let mut d = mint_data(&admin.pubkey(), 6);
            d[46..50].copy_from_slice(&1u32.to_le_bytes());
            d[50..82].copy_from_slice(admin.pubkey().as_ref());
            e.put(m, tok(), d);
            let (dex, _) = e.pda(&rc, &[b"dex", m.as_ref()]);
            let (dvault, vbump) = e.pda(&e.core.clone(), &[b"dvlt", dex.as_ref()]);
            let ix = Instruction { program_id: rc, accounts: vec![ws(admin.pubkey()), r(cfg), r(e.core), w(dex), r(m), w(dvault), r(tok()), r(sys())], data: vec![3, vbump] };
            let res = e.send(vec![ix], &[&admin]);
            rep.check(name, res.is_ok() == want_ok, format!("{:?}", res.err()));
        }
    }

    // ---- SOL/USD market (Pyth, USDC collateral)
    let usdc = Address::new_unique();
    e.put(usdc, tok(), mint_data(&admin.pubkey(), 6));
    let pyth = Address::new_unique();
    let px0: i64 = 6_018_711_820; // $60.18711820
    let s0 = e.slot;
    e.put(pyth, Address::new_from_array(PYTH_RECV), pyth_data(px0, 2_000_000, s0));
    let creator = Keypair::new();
    e.svm.airdrop(&creator.pubkey(), 10_000_000_000).unwrap();
    let creator_tok = Address::new_unique();
    e.put(creator_tok, tok(), tok_acc(&usdc, &creator.pubkey(), 10_000_000_000));

    let m1 = create_market(&mut e, &mut rep, &creator, usdc, pyth, None, 1, 0, 10, 3, 2, 300_000_000, 0, "SOL/USD Pyth");

    // creator fund: ins InitPool + Deposit 300 USDC, house capital 500 USDC
    let creator_rec = ins_pool_and_deposit(&mut e, &mut rep, &m1, &creator, creator_tok, 300_000_000, "creator");
    core_deposit(&mut e, &mut rep, &m1, &creator, creator_tok, m1.house, 500_000_000, "house capital 500 USDC");

    // oracle crank by the keeper (a gas-only key)
    let keeper = Keypair::new();
    e.svm.airdrop(&keeper.pubkey(), 1_000_000_000).unwrap();
    e.adv(2);
    crank_ok(&mut e, &mut rep, &m1, &keeper, "crank SOL/USD");
    let mark0 = rd64(&e.acc(&m1.mkt), 80);
    rep.check("mark = Pyth price in Core units (usd*1e6)", mark0 == 60_187_118, format!("mark {mark0}"));

    // ---- trader A: 100 USDC, long 1 SOL
    let (ta, ta_tok) = e.new_user(&usdc, 1_000_000_000);
    let ta_pfl = init_trader(&mut e, &mut rep, &m1, &ta);
    core_deposit(&mut e, &mut rep, &m1, &ta, ta_tok, ta_pfl, 100_000_000, "A: collateral 100 USDC");
    let cap_a0 = rd64(&e.acc(&ta_pfl), 88);
    let res = trade(&mut e, &m1, &ta, ta_pfl, 0, 1_000_000, 0, &[]);
    rep.check("A: long 1 SOL", res.is_ok(), format!("{:?}", res.as_ref().err()));
    let (side, raw) = leg(&e, &ta_pfl, &m1);
    rep.check("A: long 1 SOL leg in Core", side == 1 && raw == 1_000_000, format!("side {side} raw {raw}"));
    let (hs, hr) = leg(&e, &m1.house, &m1);
    rep.check("house became short 1 SOL (counterparty)", hs == 2 && hr == 1_000_000, format!("{hs} {hr}"));

    // price +3%: several crank steps (Core limits the step to maxMove)
    let target = px0 + px0 * 3 / 100;
    for _ in 0..12 {
        e.adv(3);
        let s = e.slot;
        e.put(pyth, Address::new_from_array(PYTH_RECV), pyth_data(target, 2_000_000, s));
        let _ = crank(&mut e, &m1, &keeper);
    }
    let mark1 = rd64(&e.acc(&m1.mkt), 80);
    rep.check("mark caught up with the +3% price in steps", mark1 == (target as u64) / 100, format!("mark {mark1}"));
    // race with the keeper: a second crank in the same slot does not fail with 126, it is skipped (price already fresh)
    {
        e.adv(1);
        let s = e.slot;
        e.put(pyth, Address::new_from_array(PYTH_RECV), pyth_data(target, 2_000_000, s));
        let r1 = crank(&mut e, &m1, &keeper);
        let last1 = rd64(&e.acc(&m1.mkt), 80);
        let r2 = crank(&mut e, &m1, &ta);
        let last2 = rd64(&e.acc(&m1.mkt), 80);
        rep.check("crank twice in one slot: the second is ok without 126, same mark", r1.is_ok() && r2.is_ok() && last1 == last2, format!("{:?} {:?} {last1} {last2}", r1.as_ref().err().map(|x| x.0), r2.as_ref().err().map(|x| x.0)));
    }
    let res = trade(&mut e, &m1, &ta, ta_pfl, 1, 1_000_000, 0, &[]);
    rep.check("A: close long", res.is_ok(), format!("{:?}", res.as_ref().err()));
    let cap_a1 = rd64(&e.acc(&ta_pfl), 88);
    let (side, raw) = leg(&e, &ta_pfl, &m1);
    rep.check("A: position closed", raw == 0 && side == 0, format!("{side} {raw}"));
    rep.check("A: long PnL positive (~+1.8 USDC minus spread and fees)", cap_a1 > cap_a0 + 1_000_000, format!("{cap_a0} -> {cap_a1}"));
    println!("     A: capital {cap_a0} -> {cap_a1}");

    // ---- short: A sells 1 SOL, price -2%, buys back
    let res = trade(&mut e, &m1, &ta, ta_pfl, 1, 1_000_000, 0, &[]);
    rep.check("A: short 1 SOL", res.is_ok(), format!("{:?}", res.as_ref().err()));
    let (side, _) = leg(&e, &ta_pfl, &m1);
    rep.check("A: short leg", side == 2, format!("{side}"));
    let target2 = target - target * 2 / 100;
    for _ in 0..12 {
        e.adv(3);
        let s = e.slot;
        e.put(pyth, Address::new_from_array(PYTH_RECV), pyth_data(target2, 2_000_000, s));
        let _ = crank(&mut e, &m1, &keeper);
    }
    let cap_s0 = rd64(&e.acc(&ta_pfl), 88);
    let res = trade(&mut e, &m1, &ta, ta_pfl, 0, 1_000_000, 0, &[]);
    rep.check("A: close short", res.is_ok(), format!("{:?}", res.as_ref().err()));
    let cap_s1 = rd64(&e.acc(&ta_pfl), 88);
    rep.check("A: short PnL positive", cap_s1 > cap_s0, format!("{cap_s0} -> {cap_s1}"));

    // ---- slippage limit
    let mark = rd64(&e.acc(&m1.mkt), 80);
    let res = trade(&mut e, &m1, &ta, ta_pfl, 0, 1_000_000, mark, &[]);
    rep.check("price limit: a buy limited at the mark is rejected (spread) 6008", matches!(res, Err((6008, _))), format!("{:?}", res.as_ref().err().map(|x| x.0)));

    // ---- funding: A long 2 SOL, house short => longs pay
    let res = trade(&mut e, &m1, &ta, ta_pfl, 0, 2_000_000, 0, &[]);
    rep.check("A: long 2 SOL for funding", res.is_ok(), format!("{:?}", res.as_ref().err()));
    let kl0 = rd64(&e.acc(&m1.mkt), 256);
    let ks0 = rd64(&e.acc(&m1.mkt), 264);
    for _ in 0..5 {
        e.adv(2000);
        let s = e.slot;
        e.put(pyth, Address::new_from_array(PYTH_RECV), pyth_data(target2, 2_000_000, s));
        crank_ok(&mut e, &mut rep, &m1, &keeper, "crank with funding");
    }
    let kl1 = rd64(&e.acc(&m1.mkt), 256);
    let ks1 = rd64(&e.acc(&m1.mkt), 264);
    rep.check("funding: longs' K fell, shorts' K rose (longs pay the house)", kl1 < kl0 && ks1 > ks0, format!("kL {kl0}->{kl1} kS {ks0}->{ks1}"));
    let pa = rd64(&e.acc(&ta_pfl), 88);
    let res = trade(&mut e, &m1, &ta, ta_pfl, 1, 2_000_000, 0, &[]);
    rep.check("A: close long after funding", res.is_ok(), format!("{:?}", res.as_ref().err()));
    let pb = rd64(&e.acc(&ta_pfl), 88);
    println!("     A: capital before/after the close with funding {pa} -> {pb}");

    // ---- leverage limit: fund 300 USDC, start 3x, +1x per 300 USDC => 4x; B's collateral 20 USDC
    let (tb, tb_tok) = e.new_user(&usdc, 1_000_000_000);
    let tb_pfl = init_trader(&mut e, &mut rep, &m1, &tb);
    core_deposit(&mut e, &mut rep, &m1, &tb, tb_tok, tb_pfl, 20_000_000, "B: collateral 20 USDC");
    let res = trade(&mut e, &m1, &tb, tb_pfl, 0, 1_500_000, 0, &[]);
    rep.check("B: 1.5 SOL (~88 USDC, 4.4x) rejected by the leverage limit 6007", matches!(res, Err((6007, _))), format!("{:?}", res.as_ref().err().map(|x| x.0)));
    let res = trade(&mut e, &m1, &tb, tb_pfl, 0, 1_200_000, 0, &[]);
    rep.check("B: 1.2 SOL (~3.6x) passes", res.is_ok(), format!("{:?}", res.as_ref().err()));

    // ---- market pause: cannot open, can close
    set_market(&mut e, &mut rep, &m1, &admin, 0, 1, "admin: pause the market");
    let res = trade(&mut e, &m1, &ta, ta_pfl, 0, 100_000, 0, &[]);
    rep.check("pause: opening a position is refused 6002", matches!(res, Err((6002, _))), format!("{:?}", res.as_ref().err().map(|x| x.0)));
    let res = trade(&mut e, &m1, &tb, tb_pfl, 1, 200_000, 0, &[]);
    rep.check("pause: reducing a position works", res.is_ok(), format!("{:?}", res.as_ref().err()));
    let res = withdraw(&mut e, &m1, &ta, ta_pfl, ta_tok, 1_000_000);
    rep.check("pause: withdrawing collateral works", res.is_ok(), format!("{:?}", res.as_ref().err()));
    set_market(&mut e, &mut rep, &m1, &admin, 0, 0, "admin: unpause");
    let res = set_market_try(&mut e, &m1, &ta, 0, 1);
    rep.check("a non-admin cannot pause 6001", matches!(res, Err((6001, _))), format!("{:?}", res.as_ref().err().map(|x| x.0)));

    // ---- liquidation: the price falls, B (1.0 SOL long, 20 USDC) goes below MM, the house takes the position
    let ins_before = rd64(&e.acc(&m1.mkt), 184);
    let auth_tok = Address::new_unique();
    e.put(auth_tok, tok(), tok_acc(&usdc, &e.auth.clone(), 0));
    let mut p = target2;
    let mut liquidated = false;
    for _ in 0..80 {
        p = p - p * 6 / 1000;
        e.adv(3);
        let s = e.slot;
        e.put(pyth, Address::new_from_array(PYTH_RECV), pyth_data(p, 2_000_000, s));
        let _ = crank(&mut e, &m1, &keeper);
        // keeper: refresh + liquidate mode 1 in one transaction
        let refresh = Instruction { program_id: core, accounts: vec![w(m1.dex), w(m1.mkt), w(tb_pfl)], data: vec![10] };
        let liq = liquidate_ix(&e, &m1, &keeper.pubkey(), tb_pfl, auth_tok, 1);
        match e.send(vec![refresh, liq], &[&keeper]) {
            Ok(_) => { liquidated = true; break; }
            Err((c, logs)) => {
                if std::env::var("RC_DEBUG").is_ok() {
                    println!("     liq attempt mark {} code {c}: {:?}", rd64(&e.acc(&m1.mkt), 80), logs.iter().rev().take(3).collect::<Vec<_>>());
                }
            }
        }
    }
    rep.check("liquidation of B: the house took the position (Core op 12 mode 1 via rc)", liquidated, String::new());
    let (sb, rb) = leg(&e, &tb_pfl, &m1);
    rep.check("B has no position after liquidation", rb == 0, format!("{sb} {rb}"));
    let ins_after = rd64(&e.acc(&m1.mkt), 184);
    rep.check("liquidation fee went to the insurance fund", ins_after > ins_before, format!("{ins_before} -> {ins_after}"));

    // ---- fees: 40/40/20
    let platform_tok = Address::new_unique();
    e.put(platform_tok, tok(), tok_acc(&usdc, &platform.pubkey(), 0));
    let rew = rd64(&e.acc(&m1.mkt), 304);
    let c0 = e.tok_amt(&creator_tok);
    let i0 = rd64(&e.acc(&m1.mkt), 184);
    let ix = Instruction {
        program_id: rc,
        accounts: vec![rs(keeper.pubkey()), r(cfg), r(m1.mcfg), r(core), w(m1.dex), w(m1.mkt), r(e.auth), r(usdc), w(m1.dvault), w(creator_tok), w(platform_tok), w(auth_tok), r(tok())],
        data: vec![9],
    };
    let res = e.send(vec![ix], &[&keeper]);
    rep.check("ClaimFees (keeper)", res.is_ok(), format!("{:?}", res.as_ref().err()));
    let c1 = e.tok_amt(&creator_tok);
    let p1 = e.tok_amt(&platform_tok);
    let i1 = rd64(&e.acc(&m1.mkt), 184);
    let cs = rew * 4000 / 10000;
    let ps = rew * 2000 / 10000;
    rep.check(&format!("fees {rew}: 40% to the creator"), c1 - c0 == cs, format!("{}", c1 - c0));
    rep.check("fees: 20% to the platform", p1 == ps, format!("{p1}"));
    rep.check("fees: 40% to the fund (Market.insurance)", i1 - i0 == rew - cs - ps, format!("{}", i1 - i0));
    rep.check("rewardAccrued = 0 after distribution", rd64(&e.acc(&m1.mkt), 304) == 0, String::new());

    // ---- tiers (op 15 SetTier): fee discount signed by the attestor, creator boost, share recipient
    let att = Keypair::new();
    e.svm.airdrop(&att.pubkey(), 1_000_000_000).unwrap();
    let (tcfg, _) = Address::find_program_address(&[b"tier"], &rc);
    let set_tier = |e: &mut E, who: &Keypair, md: u16, bo: u16| {
        let mut d = vec![15u8];
        d.extend_from_slice(att.pubkey().as_ref());
        d.extend_from_slice(&md.to_le_bytes());
        d.extend_from_slice(&bo.to_le_bytes());
        let ix = Instruction { program_id: e.rc, accounts: vec![ws(who.pubkey()), r(e.cfg), w(tcfg), r(sys())], data: d };
        e.send(vec![ix], &[who])
    };
    let res = set_tier(&mut e, &ta, 5000, 1000);
    rep.check("SetTier: not admin 6001", matches!(res, Err((6001, _))), format!("{:?}", res.as_ref().err().map(|x| x.0)));
    let res = set_tier(&mut e, &admin, 5000, 1000);
    rep.check("SetTier: admin created tcfg (attestor, max discount 50%, boost 10%)", res.is_ok() && e.acc(&tcfg).len() == 64, format!("{:?}", res.as_ref().err()));
    let res = set_tier(&mut e, &admin, 5000, 1000);
    rep.check("SetTier: repeat updates it", res.is_ok(), format!("{:?}", res.as_ref().err()));
    e.adv(2);
    crank_ok(&mut e, &mut rep, &m1, &keeper, "crank before discounted trades");
    let r0 = rd64(&e.acc(&m1.mkt), 304);
    let t0 = e.tok_amt(&ta_tok);
    let res = trade_disc(&mut e, &m1, &ta, ta_pfl, 0, 200_000, &att, tcfg, ta_tok, 2500);
    rep.check("trade with a 25% discount (attestor signature)", res.is_ok(), format!("{:?}", res.as_ref().err()));
    let r1 = rd64(&e.acc(&m1.mkt), 304);
    let t1 = e.tok_amt(&ta_tok);
    let rebate = t1 - t0;
    let fee = r1 - r0 + rebate;
    rep.check(&format!("refund {rebate} = 25% of the trader's fee (half of {fee}: both sides pay the fee)"), fee > 0 && rebate == fee * 2500 / 20000, format!("fee {fee} rebate {rebate}"));
    let res = trade_disc(&mut e, &m1, &ta, ta_pfl, 0, 100_000, &att, tcfg, ta_tok, 6000);
    rep.check("discount above the tcfg cap 6009", matches!(res, Err((6009, _))), format!("{:?}", res.as_ref().err().map(|x| x.0)));
    let fake = Keypair::new();
    e.svm.airdrop(&fake.pubkey(), 1_000_000_000).unwrap();
    let res = trade_disc(&mut e, &m1, &ta, ta_pfl, 0, 100_000, &fake, tcfg, ta_tok, 2500);
    rep.check("foreign attestor 6001", matches!(res, Err((6001, _))), format!("{:?}", res.as_ref().err().map(|x| x.0)));
    let res = trade_disc(&mut e, &m1, &ta, ta_pfl, 0, 100_000, &att, tcfg, tb_tok, 2500);
    rep.check("refund to a foreign token account 6010", matches!(res, Err((6010, _))), format!("{:?}", res.as_ref().err().map(|x| x.0)));
    let r2 = rd64(&e.acc(&m1.mkt), 304);
    let res = trade(&mut e, &m1, &ta, ta_pfl, 1, 200_000, 0, &[]);
    let r3 = rd64(&e.acc(&m1.mkt), 304);
    rep.check("close without a discount (old op 5 format) works", res.is_ok() && r3 >= r2 && leg(&e, &ta_pfl, &m1).1 == 0, format!("{:?} {r2} -> {r3} leg {:?}", res.as_ref().err(), leg(&e, &ta_pfl, &m1)));

    // creator boost (Pro flag) and share recipient (MC_FEE_TO)
    let res = set_flag(&mut e, &m1, &fake, tcfg, 11, &[1, 0, 0, 0, 0, 0, 0, 0]);
    rep.check("boost flag: not the attestor 6001", matches!(res, Err((6001, _))), format!("{:?}", res.as_ref().err().map(|x| x.0)));
    let res = set_flag(&mut e, &m1, &att, tcfg, 11, &[1, 0, 0, 0, 0, 0, 0, 0]);
    rep.check("boost flag set by the attestor", res.is_ok(), format!("{:?}", res.as_ref().err()));
    let claim = |e: &E, ctok: Address, with_tier: bool| {
        let mut acc = vec![rs(keeper.pubkey()), r(e.cfg), r(m1.mcfg), r(e.core), w(m1.dex), w(m1.mkt), r(e.auth), r(usdc), w(m1.dvault), w(ctok), w(platform_tok), w(auth_tok), r(tok())];
        if with_tier { acc.push(r(tcfg)); }
        Instruction { program_id: e.rc, accounts: acc, data: vec![9] }
    };
    let ix = claim(&e, creator_tok, false);
    let res = e.send(vec![ix], &[&keeper]);
    rep.check("ClaimFees with the flag but without tcfg is rejected", res.is_err(), String::new());
    let rew = rd64(&e.acc(&m1.mkt), 304);
    let (c0, p0) = (e.tok_amt(&creator_tok), e.tok_amt(&platform_tok));
    let ix = claim(&e, creator_tok, true);
    let res = e.send(vec![ix], &[&keeper]);
    rep.check("ClaimFees with the boost", res.is_ok(), format!("{:?}", res.as_ref().err()));
    let (c1, p1) = (e.tok_amt(&creator_tok), e.tok_amt(&platform_tok));
    rep.check(&format!("boost: 50% of {rew} to the creator, 10% to the platform"), c1 - c0 == rew * 5000 / 10000 && p1 - p0 == rew * 1000 / 10000, format!("{} {}", c1 - c0, p1 - p0));
    // share recipient: the attestor only for platform markets
    let dev = Keypair::new();
    let dev_tok = Address::new_unique();
    e.put(dev_tok, tok(), tok_acc(&usdc, &dev.pubkey(), 0));
    let res = set_flag(&mut e, &m1, &att, tcfg, 12, dev.pubkey().as_ref());
    rep.check("share recipient: attestor on a non-platform market 6001", matches!(res, Err((6001, _))), format!("{:?}", res.as_ref().err().map(|x| x.0)));
    let setp = |e: &mut E, k: &Address| {
        let mut d = vec![1u8, 2];
        d.extend_from_slice(k.as_ref());
        let ix = Instruction { program_id: e.rc, accounts: vec![rs(admin.pubkey()), w(e.cfg)], data: d };
        e.send(vec![ix], &[&admin])
    };
    let _ = setp(&mut e, &creator.pubkey()); // market m1 "created by the platform"
    let res = set_flag(&mut e, &m1, &att, tcfg, 12, dev.pubkey().as_ref());
    rep.check("share recipient: the attestor set the recipient for a platform market", res.is_ok(), format!("{:?}", res.as_ref().err()));
    let _ = setp(&mut e, &platform.pubkey());
    e.adv(2);
    crank_ok(&mut e, &mut rep, &m1, &keeper, "crank");
    let _ = trade(&mut e, &m1, &ta, ta_pfl, 0, 200_000, 0, &[]);
    let _ = trade(&mut e, &m1, &ta, ta_pfl, 1, 200_000, 0, &[]);
    let ix = claim(&e, creator_tok, true);
    let res = e.send(vec![ix], &[&keeper]);
    rep.check("ClaimFees to the former creator's token account 6010", matches!(res, Err((6010, _))), format!("{:?}", res.as_ref().err().map(|x| x.0)));
    let rew = rd64(&e.acc(&m1.mkt), 304);
    let ix = claim(&e, dev_tok, true);
    let res = e.send(vec![ix], &[&keeper]);
    rep.check(&format!("ClaimFees: share {rew} went to the recipient"), res.is_ok() && e.tok_amt(&dev_tok) == rew * 5000 / 10000, format!("{:?} dev {}", res.as_ref().err(), e.tok_amt(&dev_tok)));
    let res = set_flag(&mut e, &m1, &admin, tcfg, 11, &[0, 0, 0, 0, 0, 0, 0, 0]);
    rep.check("admin clears the boost flag", res.is_ok(), format!("{:?}", res.as_ref().err()));

    // ---- LP: deposit into the fund, withdrawal request, cancel, request, withdraw after the delay
    let (lp, lp_tok) = e.new_user(&usdc, 1_000_000_000);
    let lp_rec = ins_deposit(&mut e, &mut rep, &m1, &lp, lp_tok, 100_000_000, "LP");
    let sh = rd64(&e.acc(&lp_rec), 8);
    let req = |e: &E, sh: u64| Instruction { program_id: e.ins, accounts: vec![r(m1.pool), w(lp_rec), rs(lp.pubkey()), r(m1.mkt)], data: { let mut d = vec![4u8]; d.extend_from_slice(&sh.to_le_bytes()); d } };
    e.adv(m1.cooldown + 1);
    let res = e.send(vec![req(&e, sh)], &[&lp]);
    rep.check("LP: withdrawal request queued", res.is_ok(), format!("{:?}", res.as_ref().err()));
    let res = e.send(vec![Instruction { program_id: ins, accounts: vec![w(lp_rec), rs(lp.pubkey())], data: vec![5] }], &[&lp]);
    rep.check("LP: request cancelled", res.is_ok(), format!("{:?}", res.as_ref().err()));
    e.adv(1);
    let res = e.send(vec![req(&e, sh)], &[&lp]);
    rep.check("LP: request again", res.is_ok(), format!("{:?}", res.as_ref().err()));
    let wd = |e: &E, sh: u64| Instruction {
        program_id: e.ins,
        accounts: vec![w(m1.pool), w(lp_rec), rs(lp.pubkey()), w(m1.dex), w(m1.mkt), w(lp_tok), r(usdc), w(m1.dvault), r(tok()), r(e.core)],
        data: { let mut d = vec![2u8]; d.extend_from_slice(&sh.to_le_bytes()); d },
    };
    let res = e.send(vec![wd(&e, sh)], &[&lp]);
    rep.check("LP: withdrawal before maturity rejected (513)", matches!(res, Err((513, _))), format!("{:?}", res.as_ref().err().map(|x| x.0)));
    e.adv(m1.delay + 1);
    let lt0 = e.tok_amt(&lp_tok);
    let res = e.send(vec![wd(&e, sh)], &[&lp]);
    rep.check("LP: withdrawal after the delay", res.is_ok(), format!("{:?}", res.as_ref().err()));
    let lt1 = e.tok_amt(&lp_tok);
    println!("     LP: deposited 100 USDC, withdrew {}", lt1 - lt0);
    rep.check("LP: got back at least ~the deposit (share of fees/liquidations)", lt1 - lt0 >= 99_000_000, format!("{}", lt1 - lt0));

    // ---- memecoin market: PumpSwap pool, collateral = the market token
    let meme = Address::new_unique();
    e.put(meme, tok(), mint_data(&admin.pubkey(), 6));
    let wsol = Address::new_from_array(WSOL);
    if e.svm.get_account(&wsol).is_none() { e.put(wsol, tok(), mint_data(&admin.pubkey(), 9)); }
    let pool = Address::new_unique();
    let pva = Address::new_unique();
    let pvb = Address::new_unique();
    e.put(pva, tok(), tok_acc(&meme, &pool, 800_000_000_000_000)); // 800M tokens
    e.put(pvb, tok(), tok_acc(&wsol, &pool, 80_000_000_000));      // 80 SOL
    let mut pd = vec![0u8; 301];
    putk(&mut pd, 43, &meme);
    putk(&mut pd, 75, &wsol);
    putk(&mut pd, 139, &pva);
    putk(&mut pd, 171, &pvb);
    e.put(pool, Address::new_from_array(PUMPSWAP), pd);
    let mcreator_tok = Address::new_unique();
    e.put(mcreator_tok, tok(), tok_acc(&meme, &creator.pubkey(), 100_000_000_000_000));
    // thin pool: threshold 100 SOL of quote, at most 2x on a thin market
    let m2 = create_market(&mut e, &mut rep, &creator, meme, pool, Some((pva, pvb)), 2, 0, 5, 5, 2, 0, 100_000_000_000, "MEME/SOL PumpSwap");
    let _ = ins_pool_and_deposit(&mut e, &mut rep, &m2, &creator, mcreator_tok, 1_000_000_000_000, "creator MEME");
    core_deposit(&mut e, &mut rep, &m2, &creator, mcreator_tok, m2.house, 20_000_000_000_000, "house MEME");
    e.adv(2);
    crank_ok(&mut e, &mut rep, &m2, &keeper, "crank MEME from the pool");
    let mk2 = rd64(&e.acc(&m2.mkt), 80);
    rep.check("MEME price = raw tokens per lamport * 1e6 = 1e10", mk2 == 10_000_000_000, format!("{mk2}"));
    let (tm, tm_tok) = e.new_user(&meme, 100_000_000_000_000);
    let tm_pfl = init_trader(&mut e, &mut rep, &m2, &tm);
    core_deposit(&mut e, &mut rep, &m2, &tm, tm_tok, tm_pfl, 10_000_000_000_000, "trader: collateral 10M MEME");
    // selling SOL-in-MEME = long MEME: 0.25 SOL = 2.5M MEME (0.25x) ok; 2.75x on a thin pool no
    let res = trade(&mut e, &m2, &tm, tm_pfl, 1, 250_000_000, 0, &[]);
    rep.check("MEME: long the token (short the SOL-in-MEME market) passes", res.is_ok(), format!("{:?}", res.as_ref().err()));
    let res = trade(&mut e, &m2, &tm, tm_pfl, 1, 2_500_000_000, 0, &[]);
    rep.check("MEME: thin pool (<100 SOL) caps leverage at 2x: 2.75x rejected 6007", matches!(res, Err((6007, _))), format!("{:?}", res.as_ref().err().map(|x| x.0)));

    // ---- closing the SOL/USD market: closing flag, oracle goes stale, wind-down, resolve, withdraw, CloseMarket
    set_market(&mut e, &mut rep, &m1, &creator, 1, 1, "creator: close the market (closing)");
    let res = crank(&mut e, &m1, &keeper);
    rep.check("closing: crank rejected 6011", matches!(res, Err((6011, _))), format!("{:?}", res.as_ref().err().map(|x| x.0)));
    e.adv(200);
    let res = e.send(vec![Instruction { program_id: core, accounts: vec![w(m1.mkt)], data: vec![14] }], &[]);
    rep.check("Core op 14 StartWindDown (oracle stale)", res.is_ok(), format!("{:?}", res.as_ref().err()));
    for pfl in [tb_pfl, ta_pfl, m1.house] {
        if leg(&e, &pfl, &m1).1 > 0 {
            let res = e.send(vec![Instruction { program_id: core, accounts: vec![w(m1.dex), w(m1.mkt), w(pfl)], data: vec![13] }], &[]);
            rep.check("Core op 13 ClearDeadLeg", res.is_ok(), format!("{:?}", res.as_ref().err()));
        }
    }
    let res = e.send(vec![Instruction { program_id: core, accounts: vec![w(m1.dex), w(m1.mkt)], data: vec![16] }], &[]);
    rep.check("Core op 16 ResolveMarket", res.is_ok(), format!("{:?}", res.as_ref().err()));
    for (kp, pfl, t) in [(&ta, ta_pfl, ta_tok), (&tb, tb_pfl, tb_tok)] {
        if has_leg(&e, &pfl, &m1) {
            let _ = e.send(vec![Instruction { program_id: core, accounts: vec![w(m1.dex), w(m1.mkt), w(pfl)], data: vec![17] }], &[]);
        }
        let cap = rd64(&e.acc(&pfl), 88);
        if cap > 0 {
            let res = withdraw(&mut e, &m1, kp, pfl, t, cap);
            rep.check("trader withdrew all collateral after resolve", res.is_ok(), format!("{:?}", res.as_ref().err()));
        }
        let lam0 = e.lamports(&kp.pubkey());
        let ix = Instruction { program_id: rc, accounts: vec![ws(kp.pubkey()), r(cfg), r(core), r(m1.dex), w(pfl), r(e.auth)], data: vec![13] };
        let res = e.send(vec![ix], &[kp]);
        rep.check("CloseTrader: portfolio rent returned to the trader", res.is_ok() && e.lamports(&kp.pubkey()) > lam0, format!("{:?}", res.as_ref().err()));
    }
    // the creator withdraws the fund share (through the queue)
    let csh = rd64(&e.acc(&creator_rec), 8);
    let res = e.send(vec![Instruction { program_id: ins, accounts: vec![r(m1.pool), w(creator_rec), rs(creator.pubkey()), r(m1.mkt)], data: { let mut d = vec![4u8]; d.extend_from_slice(&csh.to_le_bytes()); d } }], &[&creator]);
    rep.check("creator: fund withdrawal request", res.is_ok(), format!("{:?}", res.as_ref().err()));
    e.adv(m1.delay + 1);
    let res = e.send(vec![Instruction { program_id: ins, accounts: vec![w(m1.pool), w(creator_rec), rs(creator.pubkey()), w(m1.dex), w(m1.mkt), w(creator_tok), r(usdc), w(m1.dvault), r(tok()), r(core)], data: { let mut d = vec![2u8]; d.extend_from_slice(&csh.to_le_bytes()); d } }], &[&creator]);
    rep.check("creator: fund withdrawal", res.is_ok(), format!("{:?}", res.as_ref().err()));
    let creator_lam0 = e.lamports(&creator.pubkey());
    let ix = Instruction {
        program_id: rc,
        accounts: vec![rs(creator.pubkey()), w(cfg), w(m1.mcfg), r(core), w(m1.dex), w(m1.mkt), w(m1.house), r(e.auth), w(creator.pubkey()), w(creator_tok), r(usdc), w(m1.dvault), r(tok())],
        data: vec![12],
    };
    let ct0 = e.tok_amt(&creator_tok);
    let res = e.send(vec![ix], &[&creator]);
    rep.check("rc CloseMarket", res.is_ok(), format!("{:?}", res.as_ref().err()));
    let ct1 = e.tok_amt(&creator_tok);
    rep.check("house capital returned to the creator", ct1 > ct0, format!("{ct0} -> {ct1}"));
    rep.check("house + mcfg rent returned to the creator", e.lamports(&creator.pubkey()) > creator_lam0, String::new());
    rep.check("mcfg closed", e.lamports(&m1.mcfg) == 0, String::new());
    println!("     Core Market: insurance remainder {} (DEAD_INS_SHARES), lamports {}", rd64(&e.acc(&m1.mkt), 184), e.lamports(&m1.mkt));

    println!("\nTOTAL rc_e2e: {} ok, {} failed", rep.ok, rep.bad);
    std::process::exit(if rep.bad == 0 { 0 } else { 1 });
}

