//! Line-by-line checks of the InsuranceModule (programs/ins) and the Core stub (programs/core_stub)
//! in LiteSVM (Agave), with the real SPL Token program and signature verification.
//!
//! ins_checks <ins.so> <core_stub.so>
//!
//! What is checked:
//!   - every InitPool check from Lean `handleInitPool` in order: its own error code at its own place;
//!   - Token-2022 instead of SPL Token with the Core stub: rejected with 120 (Deposit, Withdraw with payout, Core op 6/8/9);
//!   - sol_log_64_ events as in Lean (51..56) with the same arguments;
//!   - the full cycle with CPI: InitPool, Deposit (Core op 8), Request, Withdraw (Core op 9 signed by the
//!     pool PDA, then SPL TransferChecked signed by the vault PDA), Cancel, Close; buffer pool (op 24/25);
//!   - Core stub: op 5/6/7 (portfolio for the Vault), codes 102/107/108/111/112/113/120/122/127.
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
const TOKEN22: [u8; 32] = [
    0x06, 0xdd, 0xf6, 0xe1, 0xee, 0x75, 0x8f, 0xde, 0x18, 0x42, 0x5d, 0xbc, 0xe4, 0x6c, 0xcd, 0xda, 0xb6, 0x1a, 0xfc,
    0x4d, 0x83, 0xb9, 0x0d, 0x27, 0xfe, 0xbd, 0xf9, 0x28, 0xd8, 0xa1, 0x8b, 0xfc,
];

const E_IXDATA: u64 = 3 << 32;
const E_ACCDATA: u64 = 4 << 32;
const E_INCORRECT_PROGRAM: u64 = 7 << 32;
const E_SIG: u64 = 8 << 32;
const E_INITED: u64 = 9 << 32;
const E_KEYS: u64 = 11 << 32;
const E_OWNER: u64 = 18 << 32;

const POOL_RENT: u64 = 2_060_160;
const SLOT0: u64 = 1000;

fn tok() -> Address { Address::new_from_array(TOKEN) }
fn tok22() -> Address { Address::new_from_array(TOKEN22) }
fn sys() -> Address { Address::new_from_array([0u8; 32]) }
fn w(k: Address) -> AccountMeta { AccountMeta::new(k, false) }
fn ws(k: Address) -> AccountMeta { AccountMeta::new(k, true) }
fn r(k: Address) -> AccountMeta { AccountMeta::new_readonly(k, false) }
fn rs(k: Address) -> AccountMeta { AccountMeta::new_readonly(k, true) }
fn u64le(v: u64) -> [u8; 8] { v.to_le_bytes() }
fn rd64(d: &[u8], o: usize) -> u64 { u64::from_le_bytes(d[o..o + 8].try_into().unwrap()) }

fn code_of(e: &TransactionError) -> u64 {
    match e {
        TransactionError::InstructionError(_, ie) => match ProgramError::try_from(ie.clone()) {
            Ok(pe) => u64::from(pe),
            Err(_) => match ie {
                InstructionError::Custom(c) => *c as u64,
                _ => u64::MAX,
            },
        },
        _ => u64::MAX,
    }
}

struct Report { ok: u32, bad: u32 }
impl Report {
    fn check(&mut self, name: &str, cond: bool, detail: String) {
        if cond { self.ok += 1; println!("OK   {name}"); } else { self.bad += 1; println!("FAIL {name}: {detail}"); }
    }
}

struct Env {
    svm: LiteSVM,
    payer: Keypair,
    ins: Address,
    core: Address,
}

enum Res { Ok(Vec<String>, u64), Err(u64, Vec<String>) }

impl Env {
    fn new(ins_so: &[u8], core_so: &[u8]) -> Env {
        let mut svm = LiteSVM::new();
        let ins = Keypair::new().pubkey();
        let core = Keypair::new().pubkey();
        svm.add_program(ins, ins_so).unwrap();
        svm.add_program(core, core_so).unwrap();
        let payer = Keypair::new();
        svm.airdrop(&payer.pubkey(), 100_000_000_000).unwrap();
        let mut e = Env { svm, payer, ins, core };
        e.set_slot(SLOT0);
        e
    }
    fn set_slot(&mut self, s: u64) {
        let mut c: Clock = self.svm.get_sysvar();
        c.slot = s;
        self.svm.set_sysvar(&c);
    }
    fn rent(&self, n: usize) -> u64 { self.svm.minimum_balance_for_rent_exemption(n) }
    fn put(&mut self, k: Address, owner: Address, data: Vec<u8>) {
        let lamports = self.rent(data.len()).max(1);
        self.svm.set_account(k, Account { lamports, data, owner, executable: false, rent_epoch: 0 }).unwrap();
    }
    fn data(&self, k: &Address) -> Vec<u8> { self.svm.get_account(k).map(|a| a.data).unwrap_or_default() }
    fn send(&mut self, ixs: Vec<Instruction>, extra: &[&Keypair]) -> Res {
        let mut signers: Vec<&Keypair> = vec![&self.payer];
        signers.extend_from_slice(extra);
        let tx = Transaction::new_signed_with_payer(&ixs, Some(&self.payer.pubkey()), &signers, self.svm.latest_blockhash());
        let res = self.svm.send_transaction(tx);
        self.svm.expire_blockhash();
        match res {
            Ok(m) => Res::Ok(m.logs, m.compute_units_consumed),
            Err(f) => { let mut l = vec![format!("err: {:?}", f.err)]; l.extend(f.meta.logs); Res::Err(code_of(&f.err), l) }
        }
    }
}

fn mint_data(auth: &Address, decimals: u8) -> Vec<u8> {
    let mut d = vec![0u8; 82];
    d[0..4].copy_from_slice(&1u32.to_le_bytes());
    d[4..36].copy_from_slice(auth.as_ref());
    d[36..44].copy_from_slice(&u64le(1_000_000_000_000));
    d[44] = decimals;
    d[45] = 1;
    d
}
fn tok_acc(mint: &Address, owner: &Address, amount: u64) -> Vec<u8> {
    let mut d = vec![0u8; 165];
    d[0..32].copy_from_slice(mint.as_ref());
    d[32..64].copy_from_slice(owner.as_ref());
    d[64..72].copy_from_slice(&u64le(amount));
    d[108] = 1; // AccountState::Initialized
    d
}

/// Core stub market with a vault and both PDA pools (insurance and buffer) as authorities.
struct Mkt {
    dex: Address,
    mkt: Address,
    mint: Address,
    vault: Address,
    user: Keypair,
    user_tok: Address,
    cooldown: u64,
    delay: u64,
    ins_pool: (Address, u8),
    buf_pool: (Address, u8),
}

fn pool_pda(e: &Env, tag: &[u8], mkt: &Address, cooldown: u64, delay: u64) -> (Address, u8) {
    let c = u64le(cooldown);
    let d = u64le(delay);
    if delay == 0 {
        Address::find_program_address(&[tag, mkt.as_ref(), &c], &e.ins)
    } else {
        Address::find_program_address(&[tag, mkt.as_ref(), &c, &d], &e.ins)
    }
}

fn setup_market(e: &mut Env, cooldown: u64, delay: u64, market_id: u64, max_front_bps: u16) -> Mkt {
    let dex = Keypair::new().pubkey();
    let mkt = Keypair::new().pubkey();
    let mint = Keypair::new().pubkey();
    e.put(dex, e.core, vec![0u8; 136]);
    e.put(mkt, e.core, vec![0u8; 464]);
    let pk = e.payer.pubkey();
    e.put(mint, tok(), mint_data(&pk, 6));
    let (vault, _) = Address::find_program_address(&[b"dvlt", dex.as_ref()], &e.core);
    let ins_pool = pool_pda(e, b"ins_pool", &mkt, cooldown, delay);
    let buf_pool = pool_pda(e, b"buf_pool", &mkt, cooldown, delay);
    let mut data = vec![0u8];
    data.extend_from_slice(&u64le(market_id));
    data.extend_from_slice(&max_front_bps.to_le_bytes());
    let ix = Instruction {
        program_id: e.core,
        accounts: vec![ws(pk), w(dex), w(mkt), r(mint), w(vault), r(sys()), r(tok()), r(ins_pool.0), r(buf_pool.0)],
        data,
    };
    match e.send(vec![ix], &[]) {
        Res::Ok(..) => {}
        Res::Err(c, l) => panic!("StubInitMarket: {c:#x} {l:?}"),
    }
    let user = Keypair::new();
    e.svm.airdrop(&user.pubkey(), 10_000_000_000).unwrap();
    let user_tok = Keypair::new().pubkey();
    let up = user.pubkey();
    e.put(user_tok, tok(), tok_acc(&mint, &up, 100_000_000));
    Mkt { dex, mkt, mint, vault, user, user_tok, cooldown, delay, ins_pool, buf_pool }
}

fn init_pool_ix(e: &Env, m: &Mkt, kind: u8, payer: AccountMeta, sysprog: Address, rent: u64) -> Instruction {
    let (pool, bump) = if kind == 0 { m.ins_pool } else { m.buf_pool };
    let mut data = vec![0u8, bump];
    data.extend_from_slice(&u64le(m.cooldown));
    data.extend_from_slice(&u64le(rent));
    data.extend_from_slice(&u64le(m.delay));
    data.push(kind);
    Instruction {
        program_id: e.ins,
        accounts: vec![w(pool), payer, r(m.mkt), r(m.dex), r(m.mint), r(e.core), r(sysprog)],
        data,
    }
}

fn pool_ix(e: &Env, m: &Mkt, kind: u8, op: u8, receipt: AccountMeta, tok_acc: Address, amount: u64, extra: Option<u64>, tokprog: Address) -> Instruction {
    let pool = if kind == 0 { m.ins_pool.0 } else { m.buf_pool.0 };
    let mut data = vec![op];
    data.extend_from_slice(&u64le(amount));
    if let Some(x) = extra { data.extend_from_slice(&u64le(x)); }
    Instruction {
        program_id: e.ins,
        accounts: vec![w(pool), receipt, rs(m.user.pubkey()), w(m.dex), w(m.mkt), w(tok_acc), r(m.mint), w(m.vault), r(tokprog), r(e.core)],
        data,
    }
}

fn log64(a: u64, b: u64, c: u64, d: u64, e: u64) -> String {
    format!("Program log: {a:#x}, {b:#x}, {c:#x}, {d:#x}, {e:#x}")
}
fn has(logs: &[String], s: &str) -> bool { logs.iter().any(|l| l == s) }

fn expect_err(rep: &mut Report, name: &str, res: Res, want: u64) {
    match res {
        Res::Ok(..) => rep.check(name, false, format!("expected code {want:#x}, but the tx succeeded")),
        Res::Err(c, l) => rep.check(name, c == want, format!("code {c:#x}, expected {want:#x}; logs {l:?}")),
    }
}
fn expect_ok(rep: &mut Report, name: &str, res: Res) -> Vec<String> {
    match res {
        Res::Ok(l, cu) => { rep.check(&format!("{name} ({cu} CU)"), true, String::new()); l }
        Res::Err(c, l) => { rep.check(name, false, format!("code {c:#x}; logs {l:?}")); vec![] }
    }
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let ins_so = std::fs::read(&args[1]).unwrap();
    let core_so = std::fs::read(&args[2]).unwrap();
    let mut rep = Report { ok: 0, bad: 0 };

    // ============================================================ InitPool line by line (handleInitPool)
    println!("== InitPool: every Lean check in order");
    {
        let mut e = Env::new(&ins_so, &core_so);
        let m = setup_market(&mut e, 5, 0, 77, 5000);
        let pk = e.payer.pubkey();
        let good = |e: &Env| init_pool_ix(e, &m, 0, ws(pk), sys(), POOL_RENT);

        let mut ix = good(&e); ix.accounts.truncate(6);
        expect_err(&mut rep, "InitPool: 6 accounts = NotEnoughAccountKeys", e.send(vec![ix], &[]), E_KEYS);
        let mut ix = good(&e); ix.accounts[4] = r(m.dex);
        expect_err(&mut rep, "InitPool: duplicate account = 109 aliasedAccounts", e.send(vec![ix], &[]), 109);
        let mut ix = good(&e); ix.data.truncate(17);
        expect_err(&mut rep, "InitPool: 17 bytes of data = InvalidInstructionData", e.send(vec![ix], &[]), E_IXDATA);
        let other = Keypair::new();
        e.svm.airdrop(&other.pubkey(), 1_000_000_000).unwrap();
        let ix = init_pool_ix(&e, &m, 0, w(other.pubkey()), sys(), POOL_RENT);
        expect_err(&mut rep, "InitPool: payer not signing = MissingRequiredSignature", e.send(vec![ix], &[]), E_SIG);
        let mut ix = good(&e); ix.accounts[0] = r(m.ins_pool.0);
        expect_err(&mut rep, "InitPool: pool not writable = InvalidAccountData", e.send(vec![ix], &[]), E_ACCDATA);
        let ix = init_pool_ix(&e, &m, 0, rs(other.pubkey()), sys(), POOL_RENT);
        expect_err(&mut rep, "InitPool: payer not writable = InvalidAccountData", e.send(vec![ix], &[&other]), E_ACCDATA);
        let ix = init_pool_ix(&e, &m, 0, ws(pk), tok(), POOL_RENT);
        expect_err(&mut rep, "InitPool: checkSystemProg (not the system program) = IncorrectProgramId", e.send(vec![ix], &[]), E_INCORRECT_PROGRAM);
        // pool signs: put a signer key in place of the PDA (a PDA cannot sign)
        let fake = Keypair::new();
        let mut ix = good(&e); ix.accounts[0] = ws(fake.pubkey());
        expect_err(&mut rep, "InitPool: pool signs = 103 invalidParams", e.send(vec![ix], &[&fake]), 103);
        let mut ix = good(&e); ix.data[26] = 2;
        expect_err(&mut rep, "InitPool: poolKind 2 = 103", e.send(vec![ix], &[]), 103);
        let mut ix = good(&e); ix.data[2..10].copy_from_slice(&u64le(1_512_001));
        expect_err(&mut rep, "InitPool: cooldown > MAX_COOLDOWN_SLOTS = 103", e.send(vec![ix], &[]), 103);
        let mut ix = good(&e); ix.data[18..26].copy_from_slice(&u64le(1_512_001));
        expect_err(&mut rep, "InitPool: delay > MAX_WITHDRAW_DELAY_SLOTS = 103", e.send(vec![ix], &[]), 103);
        let ix = init_pool_ix(&e, &m, 0, ws(pk), sys(), POOL_RENT - 1);
        expect_err(&mut rep, "InitPool: rentLamports < 2 060 160 = 103", e.send(vec![ix], &[]), 103);

        // pool no longer a system account / has data
        let saved = e.svm.get_account(&m.ins_pool.0);
        e.put(m.ins_pool.0, e.ins, vec![0u8; 0]);
        expect_err(&mut rep, "InitPool: pool not owned by the system program = AccountAlreadyInitialized", e.send(vec![good(&e)], &[]), E_INITED);
        e.put(m.ins_pool.0, sys(), vec![0u8; 8]);
        expect_err(&mut rep, "InitPool: pool with data = AccountAlreadyInitialized", e.send(vec![good(&e)], &[]), E_INITED);
        match saved { Some(a) => e.svm.set_account(m.ins_pool.0, a).unwrap(), None => e.svm.set_account(m.ins_pool.0, Account::default()).unwrap() }

        // market
        let mkt_acc = e.svm.get_account(&m.mkt).unwrap();
        let mut a = mkt_acc.clone(); a.owner = e.ins; e.svm.set_account(m.mkt, a).unwrap();
        expect_err(&mut rep, "InitPool: mkt not owned by percProg = IllegalOwner", e.send(vec![good(&e)], &[]), E_OWNER);
        let mut a = mkt_acc.clone(); a.data.truncate(463); e.svm.set_account(m.mkt, a).unwrap();
        expect_err(&mut rep, "InitPool: mkt shorter than 464 = InvalidAccountData", e.send(vec![good(&e)], &[]), E_ACCDATA);
        let mut a = mkt_acc.clone(); a.data[0] ^= 1; e.svm.set_account(m.mkt, a).unwrap();
        expect_err(&mut rep, "InitPool: mkt magic = 100", e.send(vec![good(&e)], &[]), 100);
        let mut a = mkt_acc.clone(); a.data[16] ^= 1; e.svm.set_account(m.mkt, a).unwrap();
        expect_err(&mut rep, "InitPool: mkt.dex != dex = 501 dexMismatch", e.send(vec![good(&e)], &[]), 501);
        let mut a = mkt_acc.clone(); a.data[368] ^= 1; e.svm.set_account(m.mkt, a).unwrap();
        expect_err(&mut rep, "InitPool: mkt.insuranceAuth != pool = 506 authMismatch", e.send(vec![good(&e)], &[]), 506);
        e.svm.set_account(m.mkt, mkt_acc).unwrap();
        // dex
        let dex_acc = e.svm.get_account(&m.dex).unwrap();
        let mut a = dex_acc.clone(); a.owner = e.ins; e.svm.set_account(m.dex, a).unwrap();
        expect_err(&mut rep, "InitPool: dex not owned by percProg = IllegalOwner", e.send(vec![good(&e)], &[]), E_OWNER);
        let mut a = dex_acc.clone(); a.data.truncate(135); e.svm.set_account(m.dex, a).unwrap();
        expect_err(&mut rep, "InitPool: dex shorter than 136 = InvalidAccountData", e.send(vec![good(&e)], &[]), E_ACCDATA);
        let mut a = dex_acc.clone(); a.data[0] ^= 1; e.svm.set_account(m.dex, a).unwrap();
        expect_err(&mut rep, "InitPool: dex magic = 100", e.send(vec![good(&e)], &[]), 100);
        let mut a = dex_acc.clone(); a.data[8] ^= 1; e.svm.set_account(m.dex, a).unwrap();
        expect_err(&mut rep, "InitPool: dex.quoteMint != mint = 503 mintMismatch", e.send(vec![good(&e)], &[]), 503);
        e.svm.set_account(m.dex, dex_acc).unwrap();

        // wrong bump: the runtime will not sign for someone else's PDA (Agave checks the PDA derivation)
        let mut ix = good(&e); ix.data[1] = ix.data[1].wrapping_sub(1);
        match e.send(vec![ix], &[]) {
            Res::Ok(..) => rep.check("InitPool: wrong bump rejected by the runtime", false, "tx succeeded".into()),
            Res::Err(_, l) => rep.check(&format!("InitPool: wrong bump rejected by the runtime ({})", l[0]), true, String::new()),
        }

        // 1 lamport pre-sent to the pool address (griefing) does not block: Transfer tops up the rent
        e.svm.set_account(m.ins_pool.0, Account { lamports: 1, data: vec![], owner: sys(), executable: false, rent_epoch: 0 }).unwrap();
        let logs = expect_ok(&mut rep, "InitPool: success on a pre-funded address (4 seeds, delay 0)", e.send(vec![good(&e)], &[]));
        let pa = e.svm.get_account(&m.ins_pool.0).unwrap();
        rep.check("InitPool: pool 168 bytes, owned by the module, rent exactly rentLamports", pa.data.len() == 168 && pa.owner == e.ins && pa.lamports == POOL_RENT, format!("{} {} {}", pa.data.len(), pa.owner, pa.lamports));
        let mut want = vec![0u8; 168];
        want[0..4].copy_from_slice(&0x50534E49u32.to_le_bytes());
        want[4] = m.ins_pool.1;
        want[8..16].copy_from_slice(&u64le(5));
        want[24..56].copy_from_slice(e.core.as_ref());
        want[56..88].copy_from_slice(m.dex.as_ref());
        want[88..120].copy_from_slice(m.mkt.as_ref());
        want[120..152].copy_from_slice(m.mint.as_ref());
        want[160..168].copy_from_slice(&u64le(77));
        rep.check("InitPool: pool bytes as InsPoolOff in Lean", pa.data == want, "bytes differ".into());
        rep.check("InitPool: event 51 (cooldown, bump, delay, 0)", has(&logs, &log64(51, 5, m.ins_pool.1 as u64, 0, 0)), format!("{logs:?}"));
        expect_err(&mut rep, "InitPool: repeat = AccountAlreadyInitialized", e.send(vec![good(&e)], &[]), E_INITED);
        // buffer pool of the same market (kind 1, seeds "buf_pool", mkt.bufferAuth)
        let ix = init_pool_ix(&e, &m, 1, ws(pk), sys(), POOL_RENT);
        let logs = expect_ok(&mut rep, "InitPool: buffer pool (kind 1, buf_pool)", e.send(vec![ix], &[]));
        rep.check("InitPool kind 1: poolKind byte = 1, event 51", e.data(&m.buf_pool.0)[5] == 1 && has(&logs, &log64(51, 5, m.buf_pool.1 as u64, 0, 0)), String::new());
    }

    // ============================================================ full cycle, delay > 0 (5 seeds)
    println!("== Full insurance pool cycle with CPI into the Core stub (delay 10, 5 seeds)");
    {
        let mut e = Env::new(&ins_so, &core_so);
        let m = setup_market(&mut e, 0, 10, 9, 5000);
        let pk = e.payer.pubkey();
        let ix = init_pool_ix(&e, &m, 0, ws(pk), sys(), POOL_RENT);
        let logs = expect_ok(&mut rep, "InitPool delay 10", e.send(vec![ix], &[]));
        rep.check("event 51 with delay 10", has(&logs, &log64(51, 0, m.ins_pool.1 as u64, 10, 0)), format!("{logs:?}"));
        let receipt = Keypair::new();
        e.put(receipt.pubkey(), e.ins, vec![0u8; 136]);
        let rk = receipt.pubkey();

        // Token-2022 instead of SPL Token: rejected with 120
        let ix = pool_ix(&e, &m, 0, 1, ws(rk), m.user_tok, 5_000_000, None, tok22());
        expect_err(&mut rep, "Deposit: Token-2022 = 120 (the Core stub takes SPL Token only)", e.send(vec![ix], &[&m.user, &receipt]), 120);
        let ix = pool_ix(&e, &m, 0, 1, w(rk), m.user_tok, 5_000_000, None, tok());
        expect_err(&mut rep, "Deposit: fresh receipt not signing = MissingRequiredSignature", e.send(vec![ix], &[&m.user]), E_SIG);
        let ix = pool_ix(&e, &m, 0, 1, ws(rk), m.user_tok, 1000, None, tok());
        expect_err(&mut rep, "Deposit: first deposit <= DEAD_INS_SHARES = 103", e.send(vec![ix], &[&m.user, &receipt]), 103);
        let ix = pool_ix(&e, &m, 0, 1, ws(rk), m.user_tok, 5_000_000, Some(4_999_001), tok());
        expect_err(&mut rep, "Deposit: minShares not met = 510", e.send(vec![ix], &[&m.user, &receipt]), 510);
        let ix = pool_ix(&e, &m, 0, 1, ws(rk), m.user_tok, 5_000_000, Some(4_999_000), tok());
        let logs = expect_ok(&mut rep, "Deposit 5.0 (CPI Core op 8, SPL TransferChecked)", e.send(vec![ix], &[&m.user, &receipt]));
        rep.check("event 52 (amount, minted, newTotalShares, nav) = (5000000, 4999000, 5000000, 0)", has(&logs, &log64(52, 5_000_000, 4_999_000, 5_000_000, 0)), format!("{logs:?}"));
        let md = e.data(&m.mkt);
        rep.check("Core: mkt.insurance = 5000000, vault holds 5000000 tokens", rd64(&md, 184) == 5_000_000 && rd64(&e.data(&m.vault), 64) == 5_000_000, String::new());
        let dd = e.data(&m.dex);
        rep.check("Core: dex.totalInsurance = dex.vaultBalance = 5000000", rd64(&dd, 104) == 5_000_000 && rd64(&dd, 88) == 5_000_000, String::new());

        e.set_slot(SLOT0 + 5);
        let ix = pool_ix(&e, &m, 0, 1, w(rk), m.user_tok, 1_000_000, None, tok());
        let logs = expect_ok(&mut rep, "Deposit 1.0 into an existing receipt", e.send(vec![ix], &[&m.user]));
        rep.check("event 52 = (1000000, 1000000, 6000000, 5000000)", has(&logs, &log64(52, 1_000_000, 1_000_000, 6_000_000, 5_000_000)), format!("{logs:?}"));

        let wd = |e: &Env, burn: u64, minp: Option<u64>, tp: Address| pool_ix(e, &m, 0, 2, w(rk), m.user_tok, burn, minp, tp);
        expect_err(&mut rep, "Withdraw without RequestWithdraw = 511", e.send(vec![wd(&e, 1000, None, tok())], &[&m.user]), 511);
        // RequestWithdraw [pool, receipt W, owner S, mkt]
        let req = |e: &Env, sh: u64| Instruction {
            program_id: e.ins,
            accounts: vec![r(m.ins_pool.0), w(rk), rs(m.user.pubkey()), r(m.mkt)],
            data: [vec![4u8], u64le(sh).to_vec()].concat(),
        };
        let logs = expect_ok(&mut rep, "RequestWithdraw 3000000", e.send(vec![req(&e, 3_000_000)], &[&m.user]));
        rep.check("event 55 (shares, unlock, exitCap, slot) = (3000000, 1015, 3000000, 1005)", has(&logs, &log64(55, 3_000_000, SLOT0 + 15, 3_000_000, SLOT0 + 5)), format!("{logs:?}"));
        expect_err(&mut rep, "RequestWithdraw again = 514", e.send(vec![req(&e, 1)], &[&m.user]), 514);
        expect_err(&mut rep, "Withdraw before the timer = 513", e.send(vec![wd(&e, 3_000_000, None, tok())], &[&m.user]), 513);
        // CancelWithdraw [receipt W, owner S]
        let cancel = Instruction { program_id: e.ins, accounts: vec![w(rk), rs(m.user.pubkey())], data: vec![5] };
        let logs = expect_ok(&mut rep, "CancelWithdraw", e.send(vec![cancel], &[&m.user]));
        rep.check("event 56 (slot, 0, 0, 0)", has(&logs, &log64(56, SLOT0 + 5, 0, 0, 0)), format!("{logs:?}"));
        expect_ok(&mut rep, "RequestWithdraw 3000000 again", e.send(vec![req(&e, 3_000_000)], &[&m.user]));
        e.set_slot(SLOT0 + 15);
        expect_err(&mut rep, "Withdraw more than requested = 512", e.send(vec![wd(&e, 3_000_001, None, tok())], &[&m.user]), 512);
        expect_err(&mut rep, "Withdraw with minPayout above the payout = 515", e.send(vec![wd(&e, 3_000_000, Some(3_000_001), tok())], &[&m.user]), 515);
        expect_err(&mut rep, "Withdraw with payout and Token-2022 = 120", e.send(vec![wd(&e, 3_000_000, None, tok22())], &[&m.user]), 120);
        let before = rd64(&e.data(&m.user_tok), 64);
        let logs = expect_ok(&mut rep, "Withdraw 3000000 (CPI Core op 9 signed by the pool PDA, 3 levels)", e.send(vec![wd(&e, 3_000_000, None, tok())], &[&m.user]));
        let after = rd64(&e.data(&m.user_tok), 64);
        rep.check("event 53 (burn, payout, newTotalShares, cash) = (3000000, 3000000, 3000000, 6000000)", has(&logs, &log64(53, 3_000_000, 3_000_000, 3_000_000, 6_000_000)), format!("{logs:?}"));
        rep.check("the user received 3000000 tokens", after - before == 3_000_000, format!("{}", after - before));
        let rdd = e.data(&rk);
        rep.check("receipt: shares 2999000, queue cleared", rd64(&rdd, 8) == 2_999_000 && rd64(&rdd, 88) == 0 && rd64(&rdd, 96) == 0 && rd64(&rdd, 120) == 0, String::new());
        // Close of a non-empty receipt = 509
        let close = |e: &Env| Instruction { program_id: e.ins, accounts: vec![w(rk), ws(m.user.pubkey())], data: vec![3] };
        expect_err(&mut rep, "CloseReceipt with shares = 509", e.send(vec![close(&e)], &[&m.user]), 509);
        expect_ok(&mut rep, "RequestWithdraw of the remainder", e.send(vec![req(&e, 2_999_000)], &[&m.user]));
        e.set_slot(SLOT0 + 30);
        expect_ok(&mut rep, "Withdraw of the remainder", e.send(vec![wd(&e, 2_999_000, None, tok())], &[&m.user]));
        rep.check("exactly DEAD_INS_SHARES = 1000 left in the vault", rd64(&e.data(&m.vault), 64) == 1000 && rd64(&e.data(&m.mkt), 184) == 1000, format!("{}", rd64(&e.data(&m.vault), 64)));
        let rent = e.svm.get_account(&rk).unwrap().lamports;
        let lam0 = e.svm.get_account(&m.user.pubkey()).unwrap().lamports;
        let logs = expect_ok(&mut rep, "CloseReceipt", e.send(vec![close(&e)], &[&m.user]));
        let lam1 = e.svm.get_account(&m.user.pubkey()).unwrap().lamports;
        rep.check("event 54 (rent, 0, 0, 0)", has(&logs, &log64(54, rent, 0, 0, 0)), format!("{logs:?}"));
        rep.check("receipt rent returned to the owner", lam1 == lam0 + rent, format!("{lam0} {lam1} {rent}"));
    }

    // ============================================================ buffer pool (op 24/25)
    println!("== Buffer pool: Deposit via Core op 24, Withdraw via op 25 (signed by bufferAuth = PDA buf_pool)");
    {
        let mut e = Env::new(&ins_so, &core_so);
        let m = setup_market(&mut e, 0, 0, 3, 0);
        let pk = e.payer.pubkey();
        expect_ok(&mut rep, "InitPool kind 1", e.send(vec![init_pool_ix(&e, &m, 1, ws(pk), sys(), POOL_RENT)], &[]));
        let receipt = Keypair::new();
        e.put(receipt.pubkey(), e.ins, vec![0u8; 136]);
        let rk = receipt.pubkey();
        let ix = pool_ix(&e, &m, 1, 1, ws(rk), m.user_tok, 2_000_000, None, tok());
        expect_ok(&mut rep, "Deposit into the buffer pool (Core op 24)", e.send(vec![ix], &[&m.user, &receipt]));
        let md = e.data(&m.mkt);
        rep.check("Core: mkt.buffer = 2000000, mkt.insurance = 0, dex.totalBuffer = 2000000", rd64(&md, 400) == 2_000_000 && rd64(&md, 184) == 0 && rd64(&e.data(&m.dex), 128) == 2_000_000, String::new());
        let ix = pool_ix(&e, &m, 1, 2, w(rk), m.user_tok, 999_000, None, tok());
        let logs = expect_ok(&mut rep, "Withdraw from the buffer pool without delay (Core op 25)", e.send(vec![ix], &[&m.user]));
        rep.check("event 53 = (999000, 999000, 1001000, 2000000)", has(&logs, &log64(53, 999_000, 999_000, 1_001_000, 2_000_000)), format!("{logs:?}"));
        rep.check("Core: mkt.buffer = 1001000", rd64(&e.data(&m.mkt), 400) == 1_001_000, String::new());
    }

    // ============================================================ I + F >= 2^64: price on halves (depositMintShares)
    println!("== Deposit with I + F >= 2^64: halfDen, saturating nav");
    {
        let mut e = Env::new(&ins_so, &core_so);
        let m = setup_market(&mut e, 0, 0, 4, 10000);
        let pk = e.payer.pubkey();
        expect_ok(&mut rep, "InitPool", e.send(vec![init_pool_ix(&e, &m, 0, ws(pk), sys(), POOL_RENT)], &[]));
        let receipt = Keypair::new();
        e.put(receipt.pubkey(), e.ins, vec![0u8; 136]);
        let rk = receipt.pubkey();
        expect_ok(&mut rep, "Deposit 5.0", e.send(vec![pool_ix(&e, &m, 0, 1, ws(rk), m.user_tok, 5_000_000, None, tok())], &[&m.user, &receipt]));
        let mut a = e.svm.get_account(&m.mkt).unwrap();
        a.data[184..192].copy_from_slice(&u64le(1u64 << 63));
        a.data[360..368].copy_from_slice(&u64le((1u64 << 63) + 2));
        e.svm.set_account(m.mkt, a).unwrap();
        let mut a = e.svm.get_account(&m.ins_pool.0).unwrap();
        a.data[16..24].copy_from_slice(&u64le(1u64 << 62));
        e.svm.set_account(m.ins_pool.0, a).unwrap();
        let logs = expect_ok(&mut rep, "Deposit 1.0 with I + F = 2^64 + 2", e.send(vec![pool_ix(&e, &m, 0, 1, w(rk), m.user_tok, 1_000_000, None, tok())], &[&m.user]));
        // minted = (1000000 >> 1) * 2^62 / (2^62 + 2^62 + 1) = 249999, nav = satAdd = u64::MAX
        rep.check("event 52 = (1000000, 249999, 2^62 + 249999, u64::MAX)", has(&logs, &log64(52, 1_000_000, 249_999, (1u64 << 62) + 249_999, u64::MAX)), format!("{logs:?}"));
    }

    // ============================================================ Core stub: portfolio for the Vault, codes
    println!("== Core stub: op 5/6/7 (976-byte portfolio), op 9/25 authorities, checkDexVaultAndMint");
    {
        let mut e = Env::new(&ins_so, &core_so);
        let m = setup_market(&mut e, 0, 0, 1, 0);
        let pfl = Keypair::new().pubkey();
        e.put(pfl, e.core, vec![0u8; 976]);
        let up = m.user.pubkey();
        let initp = |e: &Env| Instruction { program_id: e.core, accounts: vec![r(m.dex), w(pfl), rs(up)], data: vec![5] };
        expect_ok(&mut rep, "Core op 5 InitPortfolio", e.send(vec![initp(&e)], &[&m.user]));
        let fd = e.data(&pfl);
        rep.check("portfolio: magic PFLO, dex @24, owner @56, the rest zeros", u32::from_le_bytes(fd[0..4].try_into().unwrap()) == 0x4F4C4650 && fd[24..56] == m.dex.as_ref()[..] && fd[56..88] == up.as_ref()[..] && fd[88..].iter().all(|&b| b == 0), String::new());
        expect_err(&mut rep, "Core op 5 again = AccountAlreadyInitialized", e.send(vec![initp(&e)], &[&m.user]), E_INITED);
        let xfer = |e: &Env, op: u8, tp: Address, amount: u64| Instruction {
            program_id: e.core,
            accounts: vec![w(m.dex), w(pfl), rs(up), w(m.user_tok), r(m.mint), w(m.vault), r(tp)],
            data: [vec![op], u64le(amount).to_vec()].concat(),
        };
        expect_err(&mut rep, "Core op 6 with Token-2022 = 120", e.send(vec![xfer(&e, 6, tok22(), 1)], &[&m.user]), 120);
        expect_ok(&mut rep, "Core op 6 DepositCollateral 7000000", e.send(vec![xfer(&e, 6, tok(), 7_000_000)], &[&m.user]));
        rep.check("portfolio capital = 7000000, dex.totalCapital = 7000000", rd64(&e.data(&pfl), 88) == 7_000_000 && rd64(&e.data(&m.dex), 96) == 7_000_000, String::new());
        expect_err(&mut rep, "Core op 7 more than capital = 108", e.send(vec![xfer(&e, 7, tok(), 7_000_001)], &[&m.user]), 108);
        // foreign owner
        let stranger = Keypair::new();
        let mut ix = xfer(&e, 7, tok(), 1); ix.accounts[2] = rs(stranger.pubkey());
        expect_err(&mut rep, "Core op 7 not the portfolio owner = 111", e.send(vec![ix], &[&stranger]), 111);
        // totalIm
        let saved = e.svm.get_account(&pfl).unwrap();
        let mut a = saved.clone(); a.data[104..112].copy_from_slice(&u64le(6_000_001)); e.svm.set_account(pfl, a).unwrap();
        expect_err(&mut rep, "Core op 7: remainder below totalIm = 107", e.send(vec![xfer(&e, 7, tok(), 1_000_000)], &[&m.user]), 107);
        // leg with a position
        let mut a = saved.clone(); a.data[144] = 1; a.data[145] = 1; a.data[144 + 88..144 + 96].copy_from_slice(&u64le(SLOT0 - 1)); e.svm.set_account(pfl, a).unwrap();
        expect_err(&mut rep, "Core op 7: leg not refreshed in this slot = 122", e.send(vec![xfer(&e, 7, tok(), 1)], &[&m.user]), 122);
        let mut a = saved.clone(); a.data[144] = 1; a.data[145] = 2; a.data[144 + 88..144 + 96].copy_from_slice(&u64le(SLOT0)); a.data[144 + 72..144 + 80].copy_from_slice(&u64le(5)); e.svm.set_account(pfl, a).unwrap();
        expect_err(&mut rep, "Core op 7: lockedMm < cachedMm = 107", e.send(vec![xfer(&e, 7, tok(), 1)], &[&m.user]), 107);
        let mut a = saved.clone(); a.data[144 + 104] = 1; a.data[145 + 104] = 1; a.data[144 + 104 + 88..144 + 104 + 96].copy_from_slice(&u64le(SLOT0)); e.svm.set_account(pfl, a).unwrap();
        expect_err(&mut rep, "Core op 7: a fresh leg with a position is not supported by the stub = 122", e.send(vec![xfer(&e, 7, tok(), 1)], &[&m.user]), 122);
        let mut a = saved.clone(); a.data[144] = 1; a.data[145] = 0; e.svm.set_account(pfl, a).unwrap();
        let before = rd64(&e.data(&m.user_tok), 64);
        expect_ok(&mut rep, "Core op 7 WithdrawCollateral 2500000 (a flat leg is skipped)", e.send(vec![xfer(&e, 7, tok(), 2_500_000)], &[&m.user]));
        rep.check("op 7: tokens arrived, capital 4500000, dex.vaultBalance 4500000", rd64(&e.data(&m.user_tok), 64) - before == 2_500_000 && rd64(&e.data(&pfl), 88) == 4_500_000 && rd64(&e.data(&m.dex), 88) == 4_500_000, String::new());

        // op 8 / 9 codes
        let ins_ix = |e: &Env, op: u8, auth: AccountMeta, mint: Address, vault: Address, dex: Address| Instruction {
            program_id: e.core,
            accounts: vec![w(dex), w(m.mkt), auth, w(m.user_tok), r(mint), w(vault), r(tok())],
            data: [vec![op], u64le(1000).to_vec()].concat(),
        };
        expect_ok(&mut rep, "Core op 8 DepositInsurance directly (donation)", e.send(vec![ins_ix(&e, 8, rs(up), m.mint, m.vault, m.dex)], &[&m.user]));
        expect_err(&mut rep, "Core op 9 signer not insuranceAuth = 102", e.send(vec![ins_ix(&e, 9, rs(up), m.mint, m.vault, m.dex)], &[&m.user]), 102);
        expect_err(&mut rep, "Core op 25 signer not bufferAuth = 102", e.send(vec![ins_ix(&e, 25, rs(up), m.mint, m.vault, m.dex)], &[&m.user]), 102);
        let mint2 = Keypair::new().pubkey();
        let pk = e.payer.pubkey();
        e.put(mint2, tok(), mint_data(&pk, 6));
        expect_err(&mut rep, "Core op 8 foreign mint = 112 mintMismatch", e.send(vec![ins_ix(&e, 8, rs(up), mint2, m.vault, m.dex)], &[&m.user]), 112);
        let fake_vault = Keypair::new().pubkey();
        e.put(fake_vault, tok(), tok_acc(&m.mint, &fake_vault, 0));
        expect_err(&mut rep, "Core op 8 foreign vault = 113 vaultMismatch", e.send(vec![ins_ix(&e, 8, rs(up), m.mint, fake_vault, m.dex)], &[&m.user]), 113);
        let dex2 = Keypair::new().pubkey();
        let mut dd = e.data(&m.dex); dd[72] ^= 1;
        e.put(dex2, e.core, dd);
        expect_err(&mut rep, "Core op 8 mkt.dex != dex = 127 dexMismatch", e.send(vec![ins_ix(&e, 8, rs(up), m.mint, m.vault, dex2)], &[&m.user]), 127);
        expect_err(&mut rep, "Core op 8 srcTok = vault = 109", e.send(vec![Instruction { program_id: e.core, accounts: vec![w(m.dex), w(m.mkt), rs(up), w(m.vault), r(m.mint), w(m.vault), r(tok())], data: [vec![8u8], u64le(1).to_vec()].concat() }], &[&m.user]), 109);
    }

    println!("TOTAL ins_checks: passed {}, failed {}", rep.ok, rep.bad);
    if rep.bad > 0 { std::process::exit(1); }
}
