// Общие хелперы rc_e2e и clmm_e2e (подключаются через include!)
use litesvm::LiteSVM;
use solana_account::Account;
use solana_address::Address;
use solana_clock::Clock;
use solana_instruction::{error::InstructionError, AccountMeta, Instruction};
use solana_keypair::Keypair;
use solana_program_error::ProgramError;
use solana_signer::Signer;
use solana_transaction::{Transaction, TransactionError};

const TOKEN: [u8; 32] = [
    0x06, 0xdd, 0xf6, 0xe1, 0xd7, 0x65, 0xa1, 0x93, 0xd9, 0xcb, 0xe1, 0x46, 0xce, 0xeb, 0x79, 0xac, 0x1c, 0xb4, 0x85,
    0xed, 0x5f, 0x5b, 0x37, 0x91, 0x3a, 0x8c, 0xf5, 0x85, 0x7e, 0xff, 0x00, 0xa9,
];
const PYTH_RECV: [u8; 32] = [
    0x0c, 0xb7, 0xfa, 0xbb, 0x52, 0xf7, 0xa6, 0x48, 0xbb, 0x5b, 0x31, 0x7d, 0x9a, 0x01, 0x8b, 0x90, 0x57, 0xcb, 0x02,
    0x47, 0x74, 0xfa, 0xfe, 0x01, 0xe6, 0xc4, 0xdf, 0x98, 0xcc, 0x38, 0x58, 0x81,
];
const PUMPSWAP: [u8; 32] = [
    0x0c, 0x14, 0xde, 0xfc, 0x82, 0x5e, 0xc6, 0x76, 0x94, 0x25, 0x08, 0x18, 0xbb, 0x65, 0x40, 0x65, 0xf4, 0x29, 0x8d,
    0x31, 0x56, 0xd5, 0x71, 0xb4, 0xd4, 0xf8, 0x09, 0x0c, 0x18, 0xe9, 0xa8, 0x63,
];
const WSOL: [u8; 32] = [
    0x06, 0x9b, 0x88, 0x57, 0xfe, 0xab, 0x81, 0x84, 0xfb, 0x68, 0x7f, 0x63, 0x46, 0x18, 0xc0, 0x35, 0xda, 0xc4, 0x39,
    0xdc, 0x1a, 0xeb, 0x3b, 0x55, 0x98, 0xa0, 0xf0, 0x00, 0x00, 0x00, 0x00, 0x01,
];
const SOL_FEED_ID: [u8; 32] = [
    0xef, 0x0d, 0x8b, 0x6f, 0xda, 0x2c, 0xeb, 0xa4, 0x1d, 0xa1, 0x5d, 0x40, 0x95, 0xd1, 0xda, 0x39, 0x2a, 0x0d, 0x2f,
    0x8e, 0xd0, 0xc6, 0xc7, 0xbc, 0x0f, 0x4c, 0xfa, 0xc8, 0xc2, 0x80, 0xb5, 0x6d,
];

fn tok() -> Address { Address::new_from_array(TOKEN) }
fn sys() -> Address { Address::new_from_array([0u8; 32]) }
fn w(k: Address) -> AccountMeta { AccountMeta::new(k, false) }
fn ws(k: Address) -> AccountMeta { AccountMeta::new(k, true) }
fn r(k: Address) -> AccountMeta { AccountMeta::new_readonly(k, false) }
fn rs(k: Address) -> AccountMeta { AccountMeta::new_readonly(k, true) }
fn rd64(d: &[u8], o: usize) -> u64 { u64::from_le_bytes(d[o..o + 8].try_into().unwrap()) }
fn put64(d: &mut [u8], o: usize, v: u64) { d[o..o + 8].copy_from_slice(&v.to_le_bytes()); }
fn putk(d: &mut [u8], o: usize, k: &Address) { d[o..o + 32].copy_from_slice(k.as_ref()); }

fn code_of(e: &TransactionError) -> u64 {
    match e {
        TransactionError::InstructionError(_, ie) => match ProgramError::try_from(ie.clone()) {
            Ok(pe) => u64::from(pe),
            Err(_) => match ie { InstructionError::Custom(c) => *c as u64, _ => u64::MAX },
        },
        _ => u64::MAX,
    }
}

fn mint_data(auth: &Address, decimals: u8) -> Vec<u8> {
    let mut d = vec![0u8; 82];
    d[0..4].copy_from_slice(&1u32.to_le_bytes());
    d[4..36].copy_from_slice(auth.as_ref());
    put64(&mut d, 36, 1_000_000_000_000_000);
    d[44] = decimals;
    d[45] = 1;
    d
}
fn tok_acc(mint: &Address, owner: &Address, amount: u64) -> Vec<u8> {
    let mut d = vec![0u8; 165];
    putk(&mut d, 0, mint);
    putk(&mut d, 32, owner);
    put64(&mut d, 64, amount);
    d[108] = 1;
    d
}

struct Rep { ok: u32, bad: u32 }
impl Rep {
    fn check(&mut self, name: &str, cond: bool, detail: String) {
        if cond { self.ok += 1; println!("OK   {name}"); } else { self.bad += 1; println!("FAIL {name}: {detail}"); }
    }
}

struct E {
    svm: LiteSVM,
    payer: Keypair,
    core: Address,
    ins: Address,
    rc: Address,
    slot: u64,
    cfg: Address,
    auth: Address,
}

impl E {
    fn pda(&self, prog: &Address, seeds: &[&[u8]]) -> (Address, u8) { Address::find_program_address(seeds, prog) }
    fn set_slot(&mut self, s: u64) {
        self.slot = s;
        let mut c: Clock = self.svm.get_sysvar();
        c.slot = s;
        self.svm.set_sysvar(&c);
        self.svm.expire_blockhash();
    }
    fn adv(&mut self, d: u64) { let s = self.slot + d; self.set_slot(s); }
    fn send(&mut self, ixs: Vec<Instruction>, extra: &[&Keypair]) -> Result<(Vec<String>, u64), (u64, Vec<String>)> {
        let mut signers: Vec<&Keypair> = vec![&self.payer];
        for k in extra { if k.pubkey() != self.payer.pubkey() { signers.push(k); } }
        let mut all = vec![solana_instruction::Instruction {
            program_id: Address::from_str_const("ComputeBudget111111111111111111111111111111"),
            accounts: vec![],
            data: { let mut d = vec![2u8]; d.extend_from_slice(&1_400_000u32.to_le_bytes()); d },
        }];
        all.extend(ixs);
        self.svm.expire_blockhash();
        let tx = Transaction::new_signed_with_payer(&all, Some(&self.payer.pubkey()), &signers, self.svm.latest_blockhash());
        match self.svm.send_transaction(tx) {
            Ok(m) => Ok((m.logs, m.compute_units_consumed)),
            Err(f) => Err((code_of(&f.err), f.meta.logs)),
        }
    }
    fn acc(&self, k: &Address) -> Vec<u8> { self.svm.get_account(k).map(|a| a.data).unwrap_or_default() }
    fn lamports(&self, k: &Address) -> u64 { self.svm.get_account(k).map(|a| a.lamports).unwrap_or(0) }
    fn tok_amt(&self, k: &Address) -> u64 { rd64(&self.acc(k), 64) }
    fn put(&mut self, k: Address, owner: Address, data: Vec<u8>) {
        let lam = self.svm.minimum_balance_for_rent_exemption(data.len()).max(1);
        self.svm.set_account(k, Account { lamports: lam, data, owner, executable: false, rent_epoch: 0 }).unwrap();
    }
    fn new_user(&mut self, mint: &Address, amount: u64) -> (Keypair, Address) {
        let kp = Keypair::new();
        self.svm.airdrop(&kp.pubkey(), 10_000_000_000).unwrap();
        let t = Address::new_unique();
        self.put(t, tok(), tok_acc(mint, &kp.pubkey(), amount));
        (kp, t)
    }
}

// Pyth PriceUpdateV2 (Full): feed_id@41, price@73, conf@81, expo@89, publish@93, posted_slot@125
fn pyth_data(price: i64, conf: u64, posted: u64) -> Vec<u8> {
    let mut d = vec![0u8; 134];
    d[40] = 1;
    d[41..73].copy_from_slice(&SOL_FEED_ID);
    d[73..81].copy_from_slice(&price.to_le_bytes());
    put64(&mut d, 81, conf);
    d[89..93].copy_from_slice(&(-8i32).to_le_bytes());
    put64(&mut d, 125, posted);
    d
}

struct Mkt {
    dex: Address,
    dvault: Address,
    mint: Address,
    mkt: Address,
    mcfg: Address,
    house: Address,
    oracle: Address,
    va: Address,
    vb: Address,
    pool: Address,
    cooldown: u64,
    delay: u64,
}

fn leg(e: &E, pfl: &Address, m: &Mkt) -> (u8, u64) {
    let d = e.acc(pfl);
    let mid = rd64(&e.acc(&m.mkt), 8);
    if d.len() < 976 { return (0, 0); }
    for i in 0..8 {
        let b = 144 + i * 104;
        if d[b] != 0 && rd64(&d, b + 8) == mid { return (d[b + 1], rd64(&d, b + 48)); }
    }
    (0, 0)
}
fn has_leg(e: &E, pfl: &Address, m: &Mkt) -> bool {
    let d = e.acc(pfl);
    let mid = rd64(&e.acc(&m.mkt), 8);
    (0..8).any(|i| { let b = 144 + i * 104; d.len() >= 976 && d[b] != 0 && rd64(&d, b + 8) == mid })
}

#[allow(clippy::too_many_arguments)]
fn create_market(e: &mut E, rep: &mut Rep, creator: &Keypair, mint: Address, oracle: Address, vaults: Option<(Address, Address)>,
                 otype: u8, sexp: u8, max_lev: u16, start_lev: u16, thin_lev: u16, ins_per_lev: u64, thin_liq: u64, name: &str) -> Mkt {
    let (dex, _) = e.pda(&e.rc.clone(), &[b"dex", mint.as_ref()]);
    let (dvault, vbump) = e.pda(&e.core.clone(), &[b"dvlt", dex.as_ref()]);
    if e.svm.get_account(&dex).map(|a| a.data.len()).unwrap_or(0) == 0 {
        let ix = Instruction {
            program_id: e.rc,
            accounts: vec![ws(creator.pubkey()), r(e.cfg), r(e.core), w(dex), r(mint), w(dvault), r(tok()), r(sys())],
            data: vec![3, vbump],
        };
        let res = e.send(vec![ix], &[creator]);
        rep.check(&format!("{name}: rc InitDex (Core op 0, Dex per mint)"), res.is_ok(), format!("{:?}", res.as_ref().err()));
    }
    let mkt = Address::new_unique();
    let lam = e.svm.minimum_balance_for_rent_exemption(464);
    let core = e.core;
    e.svm.set_account(mkt, Account { lamports: lam, data: vec![0u8; 464], owner: core, executable: false, rent_epoch: 0 }).unwrap();
    let (mcfg, _) = e.pda(&e.rc.clone(), &[b"mcfg", mkt.as_ref()]);
    let (house, _) = e.pda(&e.rc.clone(), &[b"hp", mkt.as_ref()]);
    let (va, vb) = vaults.unwrap_or((Address::new_unique(), Address::new_unique()));
    let cooldown = 5u64;
    let delay = 20u64;
    let mut d = vec![2u8, otype, sexp];
    d.extend_from_slice(&max_lev.to_le_bytes());
    d.extend_from_slice(&start_lev.to_le_bytes());
    d.extend_from_slice(&thin_lev.to_le_bytes());
    d.extend_from_slice(&10u16.to_le_bytes());   // spread 10 bps
    d.extend_from_slice(&30u16.to_le_bytes());   // skew 30 bps at depth
    d.extend_from_slice(&100u16.to_le_bytes());  // funding 1%/8h at depth
    d.extend_from_slice(&10u16.to_le_bytes());   // fee 10 bps
    d.extend_from_slice(&2000u16.to_le_bytes()); // maxFront 20%
    d.extend_from_slice(&ins_per_lev.to_le_bytes());
    d.extend_from_slice(&thin_liq.to_le_bytes());
    d.extend_from_slice(&(if otype == 1 { 10_000_000u64 } else { 10_000_000_000u64 }).to_le_bytes()); // depth
    d.extend_from_slice(&1_000_000_000_000u64.to_le_bytes()); // maxOi
    d.extend_from_slice(&100_000u64.to_le_bytes());           // minMm
    d.extend_from_slice(&150u64.to_le_bytes());               // maxStaleness
    d.extend_from_slice(&cooldown.to_le_bytes());
    d.extend_from_slice(&delay.to_le_bytes());
    d.extend_from_slice(&SOL_FEED_ID);
    d.extend_from_slice(&500u16.to_le_bytes());               // maxFund8hBps 5%
    while d.len() < 125 { d.push(0); }
    let ix = Instruction {
        program_id: e.rc,
        accounts: vec![ws(creator.pubkey()), w(e.cfg), w(mcfg), r(e.core), w(dex), w(mkt), w(house), r(mint), r(e.auth), r(sys()), r(oracle), r(va), r(vb)],
        data: d,
    };
    let res = e.send(vec![ix], &[creator]);
    rep.check(&format!("{name}: rc CreateMarket (Core op 2 + house op 5)"), res.is_ok(), format!("{:?}", res.as_ref().err()));
    let mut cd = [0u8; 8];
    cd.copy_from_slice(&cooldown.to_le_bytes());
    let mut dd = [0u8; 8];
    dd.copy_from_slice(&delay.to_le_bytes());
    let (pool, _) = Address::find_program_address(&[b"ins_pool", mkt.as_ref(), &cd, &dd], &e.ins);
    Mkt { dex, dvault, mint, mkt, mcfg, house, oracle, va, vb, pool, cooldown, delay }
}

fn ins_pool_and_deposit(e: &mut E, rep: &mut Rep, m: &Mkt, owner: &Keypair, src: Address, amount: u64, name: &str) -> Address {
    let (pool, bump) = Address::find_program_address(&[b"ins_pool", m.mkt.as_ref(), &m.cooldown.to_le_bytes(), &m.delay.to_le_bytes()], &e.ins);
    let mut d = vec![0u8, bump];
    d.extend_from_slice(&m.cooldown.to_le_bytes());
    d.extend_from_slice(&2_100_000u64.to_le_bytes());
    d.extend_from_slice(&m.delay.to_le_bytes());
    let ix = Instruction { program_id: e.ins, accounts: vec![w(pool), ws(owner.pubkey()), r(m.mkt), r(m.dex), r(m.mint), r(e.core), r(sys())], data: d };
    let res = e.send(vec![ix], &[owner]);
    rep.check(&format!("{name}: ins InitPool"), res.is_ok(), format!("{:?}", res.as_ref().err()));
    ins_deposit(e, rep, m, owner, src, amount, name)
}

fn ins_deposit(e: &mut E, rep: &mut Rep, m: &Mkt, owner: &Keypair, src: Address, amount: u64, name: &str) -> Address {
    let rec = Keypair::new();
    let lam = e.svm.minimum_balance_for_rent_exemption(136);
    let ins = e.ins;
    e.svm.set_account(rec.pubkey(), Account { lamports: lam, data: vec![0u8; 136], owner: ins, executable: false, rent_epoch: 0 }).unwrap();
    let mut d = vec![1u8];
    d.extend_from_slice(&amount.to_le_bytes());
    let ix = Instruction {
        program_id: e.ins,
        accounts: vec![w(m.pool), AccountMeta::new(rec.pubkey(), true), rs(owner.pubkey()), w(m.dex), w(m.mkt), w(src), r(m.mint), w(m.dvault), r(tok()), r(e.core)],
        data: d,
    };
    let res = e.send(vec![ix], &[owner, &rec]);
    rep.check(&format!("{name}: deposit {amount} into the insurance fund (ins op 1, Core op 8)"), res.is_ok(), format!("{:?}", res.as_ref().err()));
    rec.pubkey()
}

fn core_deposit(e: &mut E, rep: &mut Rep, m: &Mkt, owner: &Keypair, src: Address, pfl: Address, amount: u64, name: &str) {
    let mut d = vec![6u8];
    d.extend_from_slice(&amount.to_le_bytes());
    let ix = Instruction { program_id: e.core, accounts: vec![w(m.dex), w(pfl), rs(owner.pubkey()), w(src), r(m.mint), w(m.dvault), r(tok())], data: d };
    let res = e.send(vec![ix], &[owner]);
    rep.check(&format!("{name} (Core op 6)"), res.is_ok(), format!("{:?}", res.as_ref().err()));
}

fn crank_ix(e: &E, m: &Mkt, k: &Address) -> Instruction {
    Instruction {
        program_id: e.rc,
        accounts: vec![rs(*k), r(e.cfg), w(m.mcfg), r(e.core), w(m.mkt), r(e.auth), r(m.house), r(m.oracle), r(m.va), r(m.vb)],
        data: vec![4],
    }
}
fn crank(e: &mut E, m: &Mkt, k: &Keypair) -> Result<(Vec<String>, u64), (u64, Vec<String>)> {
    let ix = crank_ix(e, m, &k.pubkey());
    e.send(vec![ix], &[k])
}
fn crank_ok(e: &mut E, rep: &mut Rep, m: &Mkt, k: &Keypair, name: &str) {
    let res = crank(e, m, k);
    rep.check(name, res.is_ok(), format!("{:?}", res.as_ref().err()));
}

fn init_trader(e: &mut E, rep: &mut Rep, m: &Mkt, u: &Keypair) -> Address {
    let (pfl, _) = Address::find_program_address(&[b"tp", m.dex.as_ref(), u.pubkey().as_ref()], &e.rc);
    if e.svm.get_account(&pfl).map(|a| a.data.len()).unwrap_or(0) > 0 { return pfl; }
    let ix = Instruction { program_id: e.rc, accounts: vec![ws(u.pubkey()), r(e.cfg), r(e.core), r(m.dex), w(pfl), r(e.auth), r(sys())], data: vec![6] };
    let res = e.send(vec![ix], &[u]);
    rep.check("rc InitTrader (portfolio PDA, owner auth)", res.is_ok(), format!("{:?}", res.as_ref().err()));
    pfl
}

#[allow(clippy::too_many_arguments)]
fn trade(e: &mut E, m: &Mkt, u: &Keypair, pfl: Address, side: u8, qty: u64, limit: u64, extra: &[Address]) -> Result<(Vec<String>, u64), (u64, Vec<String>)> {
    let mut d = vec![5u8, side];
    d.extend_from_slice(&qty.to_le_bytes());
    d.extend_from_slice(&limit.to_le_bytes());
    let mut acc = vec![rs(u.pubkey()), r(e.cfg), r(m.mcfg), r(e.core), w(m.dex), w(m.mkt), w(pfl), w(m.house), r(e.auth)];
    for x in extra { acc.push(r(*x)); }
    let ix = Instruction { program_id: e.rc, accounts: acc, data: d };
    // a crank in the same slot is not needed: Core checks oracle freshness (maxStaleness)
    e.send(vec![ix], &[u])
}

#[allow(clippy::too_many_arguments)]
fn trade_disc(e: &mut E, m: &Mkt, u: &Keypair, pfl: Address, side: u8, qty: u64, att: &Keypair, tcfg: Address, utok: Address, disc: u16) -> Result<(Vec<String>, u64), (u64, Vec<String>)> {
    let mut d = vec![5u8, side];
    d.extend_from_slice(&qty.to_le_bytes());
    d.extend_from_slice(&0u64.to_le_bytes());
    d.extend_from_slice(&disc.to_le_bytes());
    let acc = vec![rs(u.pubkey()), r(e.cfg), r(m.mcfg), r(e.core), w(m.dex), w(m.mkt), w(pfl), w(m.house), r(e.auth),
        r(tcfg), rs(att.pubkey()), w(utok), r(m.mint), w(m.dvault), r(tok())];
    let ix = Instruction { program_id: e.rc, accounts: acc, data: d };
    e.send(vec![ix], &[u, att])
}

fn set_flag(e: &mut E, m: &Mkt, s: &Keypair, tcfg: Address, f: u8, v: &[u8]) -> Result<(Vec<String>, u64), (u64, Vec<String>)> {
    let mut d = vec![10u8, f];
    d.extend_from_slice(v);
    while d.len() < 10 { d.push(0); }
    let ix = Instruction { program_id: e.rc, accounts: vec![rs(s.pubkey()), r(e.cfg), w(m.mcfg), r(tcfg)], data: d };
    e.send(vec![ix], &[s])
}

fn withdraw(e: &mut E, m: &Mkt, u: &Keypair, pfl: Address, dest: Address, amount: u64) -> Result<(Vec<String>, u64), (u64, Vec<String>)> {
    let mut d = vec![7u8];
    d.extend_from_slice(&amount.to_le_bytes());
    let mut acc = vec![rs(u.pubkey()), r(e.cfg), r(e.core), w(m.dex), w(pfl), r(e.auth), w(dest), r(m.mint), w(m.dvault), r(tok())];
    if has_leg(e, &pfl, m) { acc.push(r(m.mkt)); }
    let ix = Instruction { program_id: e.rc, accounts: acc, data: d };
    // Core op 7 requires the legs to be fresh in this slot
    let refresh = Instruction { program_id: e.core, accounts: vec![w(m.dex), w(m.mkt), w(pfl)], data: vec![10] };
    if has_leg(e, &pfl, m) { e.send(vec![refresh, ix], &[u]) } else { e.send(vec![ix], &[u]) }
}

fn liquidate_ix(e: &E, m: &Mkt, keeper: &Address, victim: Address, auth_tok: Address, mode: u8) -> Instruction {
    let mut d = vec![8u8, mode];
    d.extend_from_slice(&0u64.to_le_bytes());
    Instruction {
        program_id: e.rc,
        accounts: vec![rs(*keeper), r(e.cfg), r(m.mcfg), r(e.core), w(m.dex), w(m.mkt), w(victim), w(auth_tok), r(m.mint), w(m.dvault), r(tok()), w(m.house), r(e.auth)],
        data: d,
    }
}

fn set_market_try(e: &mut E, m: &Mkt, s: &Keypair, f: u8, v: u64) -> Result<(Vec<String>, u64), (u64, Vec<String>)> {
    let mut d = vec![10u8, f];
    d.extend_from_slice(&v.to_le_bytes());
    let ix = Instruction { program_id: e.rc, accounts: vec![rs(s.pubkey()), r(e.cfg), w(m.mcfg)], data: d };
    e.send(vec![ix], &[s])
}
fn set_market(e: &mut E, rep: &mut Rep, m: &Mkt, s: &Keypair, f: u8, v: u64, name: &str) {
    let res = set_market_try(e, m, s, f, v);
    rep.check(name, res.is_ok(), format!("{:?}", res.as_ref().err()));
}
