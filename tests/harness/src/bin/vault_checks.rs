//! Line-by-line checks of PercolatorVault (programs/vault: ops 5, 6, 9 and loadFreshPvNav) in LiteSVM
//! (Agave) with signature verification, the real SPL Token program and the Core stub (op 7).
//!
//! vault_checks <vault.so> <core_stub.so>
//!
//! Vault, receipt and portfolio state is written directly (set_account): operations 0 InitVault and
//! 2 DepositVault are not in the program. The market and the Dex vault are created by the stub's op 0.
//! What is checked:
//!   - every check of op 5 / op 6 / op 9 in Lean's order: its own code at its own place;
//!   - events 65 and 66 with Lean's arguments, no event for op 9;
//!   - loadFreshPvNav: legs (freshness 122, bankrupt 107, market not passed 122, entryK 122,
//!     oracle 106 in op 5's strict mode, lax mode in op 9, cachedMm checked against the market margin);
//!   - full cycle: Request, Settle before the timer 514, Cancel, Request, Settle after the timer with payout
//!     via Core op 7 (signed by the vault PDA) and SPL TransferChecked; closing an empty receipt;
//!   - differences: Token-2022 (120 / 505), totalIm != 0 in op 9 = 507.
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
const E_SIG: u64 = 8 << 32;
const E_KEYS: u64 = 11 << 32;
const E_OWNER: u64 = 18 << 32;
const SLOT0: u64 = 1000;
const DELAY: u64 = 30;

fn tok() -> Address { Address::new_from_array(TOKEN) }
fn tok22() -> Address { Address::new_from_array(TOKEN22) }
fn sys() -> Address { Address::new_from_array([0u8; 32]) }
fn w(k: Address) -> AccountMeta { AccountMeta::new(k, false) }
fn ws(k: Address) -> AccountMeta { AccountMeta::new(k, true) }
fn r(k: Address) -> AccountMeta { AccountMeta::new_readonly(k, false) }
fn rs(k: Address) -> AccountMeta { AccountMeta::new_readonly(k, true) }
fn u64le(v: u64) -> [u8; 8] { v.to_le_bytes() }
fn rd64(d: &[u8], o: usize) -> u64 { u64::from_le_bytes(d[o..o + 8].try_into().unwrap()) }
fn put64(d: &mut [u8], o: usize, v: u64) { d[o..o + 8].copy_from_slice(&u64le(v)); }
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

struct Report { ok: u32, bad: u32 }
impl Report {
    fn check(&mut self, name: &str, cond: bool, detail: String) {
        if cond { self.ok += 1; println!("OK   {name}"); } else { self.bad += 1; println!("FAIL {name}: {detail}"); }
    }
}
enum Res { Ok(Vec<String>, u64), Err(u64, Vec<String>) }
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
fn log64(a: u64, b: u64, c: u64, d: u64, e: u64) -> String { format!("Program log: {a:#x}, {b:#x}, {c:#x}, {d:#x}, {e:#x}") }
fn has(logs: &[String], s: &str) -> bool { logs.iter().any(|l| l == s) }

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
    putk(&mut d, 0, mint);
    putk(&mut d, 32, owner);
    put64(&mut d, 64, amount);
    d[108] = 1;
    d
}

/// One vault's world: stub market, vault with tokens, vault portfolio, vault, owner's receipt.
struct W {
    svm: LiteSVM,
    payer: Keypair,
    vp: Address,   // vault program
    core: Address, // Core stub
    dex: Address,
    mkt: Address,
    mint: Address,
    dvault: Address,
    vault: Address,
    auth: Address,
    pfl: Address,
    owner: Keypair,
    rec: Address,
    dest: Address,
}

impl W {
    fn new(vault_so: &[u8], core_so: &[u8]) -> W {
        let mut svm = LiteSVM::new();
        let vp = Keypair::new().pubkey();
        let core = Keypair::new().pubkey();
        svm.add_program(vp, vault_so).unwrap();
        svm.add_program(core, core_so).unwrap();
        let payer = Keypair::new();
        svm.airdrop(&payer.pubkey(), 100_000_000_000).unwrap();
        let owner = Keypair::new();
        svm.airdrop(&owner.pubkey(), 1_000_000_000).unwrap();
        let k = || Keypair::new().pubkey();
        let (dex, mkt, mint, vault, pfl, rec, dest) = (k(), k(), k(), k(), k(), k(), k());
        let (dvault, _) = Address::find_program_address(&[b"dvlt", dex.as_ref()], &core);
        let (auth, _) = Address::find_program_address(&[b"pvlt", vault.as_ref()], &vp);
        let mut x = W { svm, payer, vp, core, dex, mkt, mint, dvault, vault, auth, pfl, owner, rec, dest };
        x.set_slot(SLOT0);
        x.put(dex, core, vec![0u8; 136]);
        x.put(mkt, core, vec![0u8; 464]);
        let pk = x.payer.pubkey();
        x.put(mint, tok(), mint_data(&pk, 6));
        let mut data = vec![0u8];
        data.extend_from_slice(&u64le(77));
        data.extend_from_slice(&5000u16.to_le_bytes());
        let ix = Instruction { program_id: core, accounts: vec![ws(pk), w(dex), w(mkt), r(mint), w(dvault), r(sys()), r(tok()), r(Keypair::new().pubkey())], data };
        if let Res::Err(c, l) = x.send(vec![ix], &[]) { panic!("StubInitMarket {c:#x} {l:?}"); }
        // vault: 1 000 000 tokens, in the Dex they are the vault portfolio's capital
        let mut dv = x.svm.get_account(&dvault).unwrap();
        put64(&mut dv.data, 64, 1_000_000);
        x.svm.set_account(dvault, dv).unwrap();
        let mut d = x.data(&dex);
        put64(&mut d, 88, 1_000_000);
        put64(&mut d, 96, 1_000_000);
        x.set_data(dex, d);
        x.put(pfl, core, x.portfolio(40_000, 0));
        x.put(vault, vp, x.vault_data(50_000, 0, 0));
        x.put(rec, vp, x.receipt(10_000, 0, 0, 0));
        let op = x.owner.pubkey();
        x.put(dest, tok(), tok_acc(&mint, &op, 0));
        x
    }
    fn set_slot(&mut self, s: u64) { let mut c: Clock = self.svm.get_sysvar(); c.slot = s; self.svm.set_sysvar(&c); }
    fn put(&mut self, k: Address, owner: Address, data: Vec<u8>) {
        let lamports = self.svm.minimum_balance_for_rent_exemption(data.len()).max(1);
        self.svm.set_account(k, Account { lamports, data, owner, executable: false, rent_epoch: 0 }).unwrap();
    }
    fn data(&self, k: &Address) -> Vec<u8> { self.svm.get_account(k).map(|a| a.data).unwrap_or_default() }
    fn lam(&self, k: &Address) -> u64 { self.svm.get_account(k).map(|a| a.lamports).unwrap_or(0) }
    fn set_data(&mut self, k: Address, data: Vec<u8>) { let mut a = self.svm.get_account(&k).unwrap(); a.data = data; self.svm.set_account(k, a).unwrap(); }
    fn edit(&mut self, k: Address, f: impl FnOnce(&mut Vec<u8>)) { let mut d = self.data(&k); f(&mut d); self.set_data(k, d); }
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
    fn portfolio(&self, capital: u64, total_im: u64) -> Vec<u8> {
        let mut d = vec![0u8; 976];
        d[0..4].copy_from_slice(&0x4F4C4650u32.to_le_bytes());
        putk(&mut d, 24, &self.dex);
        putk(&mut d, 56, &self.auth);
        put64(&mut d, 88, capital);
        put64(&mut d, 104, total_im);
        d
    }
    fn vault_data(&self, total: u64, tpend: u64, lockup: u64) -> Vec<u8> {
        let (_, bump) = Address::find_program_address(&[b"pvlt", self.vault.as_ref()], &self.vp);
        let mut d = vec![0u8; 304];
        d[0..4].copy_from_slice(&0x544C5650u32.to_le_bytes());
        d[4] = bump;
        d[5] = 1;
        putk(&mut d, 8, &self.core);
        putk(&mut d, 40, &self.dex);
        putk(&mut d, 72, &self.pfl);
        put64(&mut d, 136, lockup);
        put64(&mut d, 152, total);
        put64(&mut d, 160, 1_000_000);
        put64(&mut d, 200, 77);
        put64(&mut d, 264, DELAY);
        put64(&mut d, 296, tpend);
        d
    }
    fn receipt(&self, shares: u64, pending: u64, unlock: u64, cap: u64) -> Vec<u8> {
        let mut d = vec![0u8; 152];
        d[0..4].copy_from_slice(&0x524C5650u32.to_le_bytes());
        putk(&mut d, 8, &self.vault);
        putk(&mut d, 40, &self.owner.pubkey());
        put64(&mut d, 72, shares);
        put64(&mut d, 80, 500);
        put64(&mut d, 88, pending);
        put64(&mut d, 96, unlock);
        put64(&mut d, 104, 500);
        put64(&mut d, 120, cap);
        put64(&mut d, 128, shares);
        put64(&mut d, 144, 500);
        d
    }
    fn request_ix(&self, shares: u64) -> Instruction {
        let mut data = vec![5u8];
        data.extend_from_slice(&u64le(shares));
        Instruction { program_id: self.vp, accounts: vec![w(self.vault), w(self.rec), rs(self.owner.pubkey()), r(self.pfl), r(self.core)], data }
    }
    fn cancel_ix(&self) -> Instruction {
        Instruction { program_id: self.vp, accounts: vec![w(self.vault), w(self.rec), rs(self.owner.pubkey())], data: vec![6] }
    }
    fn settle_ix(&self) -> Instruction {
        Instruction {
            program_id: self.vp,
            accounts: vec![w(self.vault), w(self.rec), w(self.owner.pubkey()), w(self.dest), w(self.dex), w(self.pfl),
                           r(self.auth), r(self.mint), w(self.dvault), r(tok()), r(self.core)],
            data: vec![9],
        }
    }
}

/// Core market with a leg: oi = rawBasis = 1e6, mark 50e6, mmBps 500 => margin 2 500 000.
fn leg_market(x: &mut W, last_oracle: u64, status: u8) -> Address {
    let m = Keypair::new().pubkey();
    let mut d = vec![0u8; 464];
    d[0..4].copy_from_slice(&0x50544B4Du32.to_le_bytes());
    d[4] = status;
    put64(&mut d, 8, 78);
    putk(&mut d, 16, &x.dex);
    put64(&mut d, 80, 50_000_000); // markPrice
    put64(&mut d, 88, last_oracle); // lastOracleSlot
    put64(&mut d, 136, 500); // mmBps
    put64(&mut d, 208, 1_000_000); // oiLong
    put64(&mut d, 224, 1_000_000); // rawBasisLong
    put64(&mut d, 256, 42); // kLong
    put64(&mut d, 264, 99); // kShort (the other side)
    let core = x.core;
    x.put(m, core, d);
    m
}
fn set_leg(x: &mut W, mkt: &Address, refresh: u64, bankrupt: u8, entry_k: u64, post_oracle: u8, cached_mm: u64) {
    let mk = *mkt;
    x.edit(x.pfl, |d| {
        let l = 144;
        d[l] = 1; // active
        d[l + 1] = 1; // long
        d[l + 2] = bankrupt;
        d[l + 3] = post_oracle;
        put64(d, l + 8, 78);
        putk(d, l + 16, &mk);
        put64(d, l + 48, 1_000_000); // rawBasis
        put64(d, l + 56, entry_k);
        put64(d, l + 64, 7); // posPnl
        put64(d, l + 72, cached_mm);
        put64(d, l + 88, refresh);
    });
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let vault_so = std::fs::read(&args[1]).unwrap();
    let core_so = std::fs::read(&args[2]).unwrap();
    let mut rep = Report { ok: 0, bad: 0 };

    println!("== op 5 RequestWithdrawVault: checks in order");
    {
        let mut x = W::new(&vault_so, &core_so);
        let o = x.owner.insecure_clone();
        let mut ix = x.request_ix(2500); ix.accounts.truncate(4);
        expect_err(&mut rep, "op5: 4 accounts = InvalidInstructionData", x.send(vec![ix], &[&o]), E_IXDATA);
        let mut ix = x.request_ix(2500); ix.accounts[3] = r(x.vault);
        expect_err(&mut rep, "op5: duplicate = 109", x.send(vec![ix], &[&o]), 109);
        let mut ix = x.request_ix(2500); ix.data.truncate(8);
        expect_err(&mut rep, "op5: 8 bytes of data = InvalidInstructionData", x.send(vec![ix], &[&o]), E_IXDATA);
        let mut ix = x.request_ix(2500); ix.accounts[0] = r(x.vault);
        expect_err(&mut rep, "op5: vault not writable = InvalidAccountData", x.send(vec![ix], &[&o]), E_ACCDATA);
        let mut ix = x.request_ix(2500); ix.accounts[1] = r(x.rec);
        expect_err(&mut rep, "op5: receipt not writable = InvalidAccountData", x.send(vec![ix], &[&o]), E_ACCDATA);
        let mut ix = x.request_ix(2500); ix.accounts[2] = r(o.pubkey());
        expect_err(&mut rep, "op5: owner not signing = MissingRequiredSignature", x.send(vec![ix], &[]), E_SIG);
        let (v, vp, core) = (x.vault, x.vp, x.core);
        let vd = x.data(&v);
        x.put(v, core, vd.clone());
        expect_err(&mut rep, "op5: vault of another program = IllegalOwner", x.send(vec![x.request_ix(2500)], &[&o]), E_OWNER);
        x.put(v, vp, vd[..296].to_vec());
        expect_err(&mut rep, "op5: vault 296 bytes = InvalidAccountData", x.send(vec![x.request_ix(2500)], &[&o]), E_ACCDATA);
        let mut bad = vd.clone(); bad[0] = 0; x.put(v, vp, bad);
        expect_err(&mut rep, "op5: vault magic = 100", x.send(vec![x.request_ix(2500)], &[&o]), 100);
        x.put(v, vp, vd.clone());
        let mut ix = x.request_ix(2500); ix.accounts[4] = r(tok());
        expect_err(&mut rep, "op5: percProg != vault.percProg = 503", x.send(vec![ix], &[&o]), 503);
        let rd = x.data(&x.rec);
        let mut bad = rd.clone(); bad[8] ^= 1; x.set_data(x.rec, bad);
        expect_err(&mut rep, "op5: receipt.vault foreign = 506", x.send(vec![x.request_ix(2500)], &[&o]), 506);
        let mut bad = rd.clone(); bad[40] ^= 1; x.set_data(x.rec, bad);
        expect_err(&mut rep, "op5: receipt.owner foreign = 111", x.send(vec![x.request_ix(2500)], &[&o]), 111);
        x.set_data(x.rec, rd.clone());
        expect_err(&mut rep, "op5: reqShares 0 = 108", x.send(vec![x.request_ix(0)], &[&o]), 108);
        expect_err(&mut rep, "op5: reqShares > shares = 108", x.send(vec![x.request_ix(10_001)], &[&o]), 108);
        x.edit(v, |d| put64(d, 152, 10_500));
        expect_err(&mut rep, "op5: remaining totalShares < 1000 dead shares = 108", x.send(vec![x.request_ix(10_000)], &[&o]), 108);
        x.set_data(v, vd.clone());
        let mut ix = x.request_ix(2500); ix.accounts[3] = r(x.mkt);
        expect_err(&mut rep, "op5: vaultPfl != vault.vaultPortfolio = 504", x.send(vec![ix], &[&o]), 504);
        let pd = x.data(&x.pfl);
        let mut bad = pd.clone(); bad[0] = 0; x.set_data(x.pfl, bad);
        expect_err(&mut rep, "op5: portfolio magic = 100", x.send(vec![x.request_ix(2500)], &[&o]), 100);
        x.set_data(x.pfl, pd.clone());

        // loadFreshPvNav (liveMarkMode 2)
        let m = leg_market(&mut x, SLOT0, 0);
        set_leg(&mut x, &m, SLOT0 - 1, 0, 42, 1, 2_500_000);
        expect_err(&mut rep, "op5 NAV: leg not refreshed in this slot = 122", x.send(vec![x.request_ix(2500)], &[&o]), 122);
        set_leg(&mut x, &m, SLOT0, 1, 42, 1, 2_500_000);
        expect_err(&mut rep, "op5 NAV: bankrupt leg = 107", x.send(vec![x.request_ix(2500)], &[&o]), 107);
        set_leg(&mut x, &m, SLOT0, 0, 42, 1, 2_500_000);
        expect_err(&mut rep, "op5 NAV: leg market not passed = 122", x.send(vec![x.request_ix(2500)], &[&o]), 122);
        let with_m = |x: &W| { let mut ix = x.request_ix(2500); ix.accounts.push(r(m)); ix };
        set_leg(&mut x, &m, SLOT0, 0, 41, 1, 2_500_000);
        expect_err(&mut rep, "op5 NAV: entryK != kLong = 122", x.send(vec![with_m(&x)], &[&o]), 122);
        set_leg(&mut x, &m, SLOT0, 0, 42, 1, 2_499_999);
        expect_err(&mut rep, "op5 NAV: cachedMm != market margin (2 500 000) = 122", x.send(vec![with_m(&x)], &[&o]), 122);
        set_leg(&mut x, &m, SLOT0, 0, 42, 0, 2_500_000);
        expect_err(&mut rep, "op5 NAV: strict mode, leg without postOracle = 122", x.send(vec![with_m(&x)], &[&o]), 122);
        set_leg(&mut x, &m, SLOT0, 0, 42, 1, 2_500_000);
        x.edit(m, |d| put64(d, 88, SLOT0 - 1));
        expect_err(&mut rep, "op5 NAV: active market, oracle not in this slot = 106", x.send(vec![with_m(&x)], &[&o]), 106);
        x.edit(m, |d| d[4] = 1); // winddown: strict mode applies to the active market only
        set_leg(&mut x, &m, SLOT0, 0, 42, 0, 2_500_000);
        let l = expect_ok(&mut rep, "op5 NAV: winddown market, lax mode, a fresh leg passes", x.send(vec![with_m(&x)], &[&o]));
        let cap = 2500 * 40_000 / 50_000;
        rep.check("op5: event 65 (req, unlock, cap, slot)", has(&l, &log64(65, 2500, SLOT0 + DELAY, cap, SLOT0)), format!("{l:?}"));
        let rd2 = x.data(&x.rec);
        rep.check("op5: receipt pending 2500, unlock, cap 2000, requestSlot, cumShareSlots accrued",
            rd64(&rd2, 88) == 2500 && rd64(&rd2, 96) == SLOT0 + DELAY && rd64(&rd2, 120) == cap && rd64(&rd2, 112) == SLOT0
            && rd64(&rd2, 136) == 10_000 * (SLOT0 - 500) && rd64(&rd2, 144) == SLOT0, format!("{:?}", &rd2[72..152]));
        rep.check("op5: vault.totalPendingShares = 2500", rd64(&x.data(&x.vault), 296) == 2500, String::new());
        expect_err(&mut rep, "op5: second request while one is active = 515", x.send(vec![with_m(&x)], &[&o]), 515);
    }

    println!("== op 6 CancelWithdrawVault");
    {
        let mut x = W::new(&vault_so, &core_so);
        let o = x.owner.insecure_clone();
        let mut ix = x.cancel_ix(); ix.accounts.truncate(2);
        expect_err(&mut rep, "op6: 2 accounts = NotEnoughAccountKeys", x.send(vec![ix], &[]), E_KEYS);
        let mut ix = x.cancel_ix(); ix.accounts[2] = r(x.rec);
        expect_err(&mut rep, "op6: duplicate = 109", x.send(vec![ix], &[]), 109);
        let mut ix = x.cancel_ix(); ix.accounts[2] = r(o.pubkey());
        expect_err(&mut rep, "op6: owner not signing = MissingRequiredSignature", x.send(vec![ix], &[]), E_SIG);
        let rd = x.data(&x.rec);
        let mut bad = rd.clone(); bad[0] = 0; x.set_data(x.rec, bad);
        expect_err(&mut rep, "op6: receipt magic = 100", x.send(vec![x.cancel_ix()], &[&o]), 100);
        let mut bad = rd.clone(); put64(&mut bad, 88, 2500); x.set_data(x.rec, bad);
        expect_err(&mut rep, "op6: totalPendingShares < pending = ArithmeticOverflow", x.send(vec![x.cancel_ix()], &[&o]), 0x18 << 32);
        x.set_data(x.rec, rd.clone());
        expect_ok(&mut rep, "op5: request 2500", x.send(vec![x.request_ix(2500)], &[&o]));
        x.set_slot(SLOT0 + 5);
        let l = expect_ok(&mut rep, "op6: cancel", x.send(vec![x.cancel_ix()], &[&o]));
        rep.check("op6: event 66 (oldPend 2500, newPend 0, slot, 0)", has(&l, &log64(66, 2500, 0, SLOT0 + 5, 0)), format!("{l:?}"));
        let rd2 = x.data(&x.rec);
        rep.check("op6: receipt cleared, startSlot = slot, only active shares accrued",
            rd64(&rd2, 88) == 0 && rd64(&rd2, 96) == 0 && rd64(&rd2, 112) == 0 && rd64(&rd2, 120) == 0 && rd64(&rd2, 104) == SLOT0 + 5
            && rd64(&rd2, 136) == 10_000 * (SLOT0 - 500) + 7_500 * 5, format!("{:?}", &rd2[72..152]));
        rep.check("op6: vault.totalPendingShares = 0", rd64(&x.data(&x.vault), 296) == 0, String::new());
    }

    println!("== op 9 SettleMaturedWithdrawVault: checks in order and payout via Core op 7 + SPL");
    {
        let mut x = W::new(&vault_so, &core_so);
        let o = x.owner.insecure_clone();
        expect_ok(&mut rep, "op5: request 2500", x.send(vec![x.request_ix(2500)], &[&o]));
        let mut ix = x.settle_ix(); ix.accounts.truncate(10);
        expect_err(&mut rep, "op9: 10 accounts = InvalidInstructionData", x.send(vec![ix], &[]), E_IXDATA);
        let mut ix = x.settle_ix(); ix.accounts[6] = r(x.mint);
        expect_err(&mut rep, "op9: duplicate = 109", x.send(vec![ix], &[]), 109);
        let mut ix = x.settle_ix(); ix.accounts[2] = r(o.pubkey());
        expect_err(&mut rep, "op9: owner not writable = InvalidAccountData", x.send(vec![ix], &[]), E_ACCDATA);
        let mut ix = x.settle_ix(); ix.accounts[10] = r(tok());  ix.accounts[9] = r(tok22());
        expect_err(&mut rep, "op9: percProg != vault.percProg = 503", x.send(vec![ix], &[]), 503);
        let mut ix = x.settle_ix(); ix.accounts[4] = w(x.mkt);
        expect_err(&mut rep, "op9: dex != vault.dex = 127", x.send(vec![ix], &[]), 127);
        let mut ix = x.settle_ix(); ix.accounts[9] = r(tok22());
        expect_err(&mut rep, "op9: tokProg Token-2022 = 120 (SPL Token only)", x.send(vec![ix], &[]), 120);
        let dd = x.data(&x.dest);
        let (dest, mint) = (x.dest, x.mint);
        x.put(dest, tok22(), dd.clone());
        expect_err(&mut rep, "op9: Token-2022 destination = 505 (SPL Token only)", x.send(vec![x.settle_ix()], &[]), 505);
        let mut bad = dd.clone(); bad[108] = 0; x.put(dest, tok(), bad);
        expect_err(&mut rep, "op9: destination not initialised = 505", x.send(vec![x.settle_ix()], &[]), 505);
        let stranger = Keypair::new().pubkey();
        x.put(dest, tok(), tok_acc(&mint, &stranger, 0));
        expect_err(&mut rep, "op9: destination not owned by the receipt owner = 111", x.send(vec![x.settle_ix()], &[]), 111);
        let op = o.pubkey();
        x.put(dest, tok(), tok_acc(&stranger, &op, 0));
        expect_err(&mut rep, "op9: destination mint != dex.quoteMint = 112", x.send(vec![x.settle_ix()], &[]), 112);
        x.put(dest, tok(), dd.clone());
        let vd = x.data(&x.vault);
        x.edit(x.vault, |d| put64(d, 136, 10_000));
        expect_err(&mut rep, "op9: lockup (lastDeposit 500 + 10000 > slot) = 501", x.send(vec![x.settle_ix()], &[]), 501);
        x.set_data(x.vault, vd.clone());
        expect_err(&mut rep, "op9: before withdrawUnlockSlot = 514", x.send(vec![x.settle_ix()], &[]), 514);
        x.set_slot(SLOT0 + DELAY);
        let pd = x.data(&x.pfl);
        x.edit(x.pfl, |d| put64(d, 104, 1));
        expect_err(&mut rep, "op9: totalIm != 0 and 11 accounts = NotEnoughAccountKeys (pvDepositMktCount)", x.send(vec![x.settle_ix()], &[]), E_KEYS);
        let mut ix = x.settle_ix();
        for _ in 0..3 { ix.accounts.push(r(Keypair::new().pubkey())); }
        expect_err(&mut rep, "op9: totalIm != 0, 1 market + ammCtx + feed = 507 (spot check not ported)", x.send(vec![ix], &[]), 507);
        x.set_data(x.pfl, pd.clone());
        let mut ix = x.settle_ix(); ix.accounts[8] = w(x.mkt);
        expect_err(&mut rep, "op9: payout, Core op 7 with a foreign vault = 113 (Core error)", x.send(vec![ix], &[]), 113);
        let mut ix = x.settle_ix();
        for _ in 0..9 { ix.accounts.push(r(Keypair::new().pubkey())); }
        expect_err(&mut rep, "op9: 9 trailing markets on payout = 103", x.send(vec![ix], &[]), 103);

        let l = expect_ok(&mut rep, "op9: settle after the timer, payout via Core op 7 and SPL", x.send(vec![x.settle_ix()], &[]));
        rep.check("op9: no sol_log_64 event (as in Lean)", !l.iter().any(|s| s.starts_with("Program log: 0x")), format!("{l:?}"));
        // payout = min(live 2500*40000/50000 = 2000, exitCap 2000 * 2500/2500 = 2000)
        let dest_amt = rd64(&x.data(&x.dest), 64);
        rep.check("op9: destination received 2000 tokens", dest_amt == 2000, format!("{dest_amt}"));
        let vd2 = x.data(&x.vault); let rd2 = x.data(&x.rec); let pd2 = x.data(&x.pfl); let dx = x.data(&x.dex);
        rep.check("op9: vault totalShares 47500, totalPending 0", rd64(&vd2, 152) == 47_500 && rd64(&vd2, 296) == 0, String::new());
        rep.check("op9: receipt shares 7500, minShares 7500, queue empty",
            rd64(&rd2, 72) == 7500 && rd64(&rd2, 128) == 7500 && rd64(&rd2, 88) == 0 && rd64(&rd2, 120) == 0 && rd64(&rd2, 96) == 0,
            format!("{:?}", &rd2[72..152]));
        rep.check("op9: portfolio capital 38000, Dex vaultBalance and totalCapital -2000",
            rd64(&pd2, 88) == 38_000 && rd64(&dx, 88) == 998_000 && rd64(&dx, 96) == 998_000, String::new());
        rep.check("op9: vault -2000", rd64(&x.data(&x.dvault), 64) == 998_000, String::new());
        expect_err(&mut rep, "op9: repeated settle = 512", x.send(vec![x.settle_ix()], &[]), 512);
    }

    println!("== op 9: the whole receipt queued, the receipt closes, rent to the owner");
    {
        let mut x = W::new(&vault_so, &core_so);
        let o = x.owner.insecure_clone();
        expect_ok(&mut rep, "op5: request all 10000 shares", x.send(vec![x.request_ix(10_000)], &[&o]));
        x.set_slot(SLOT0 + DELAY + 7);
        let (own0, rec0) = (x.lam(&o.pubkey()), x.lam(&x.rec));
        expect_ok(&mut rep, "op9: settle of the whole receipt (only the payer signs)", x.send(vec![x.settle_ix()], &[]));
        let rd = x.svm.get_account(&x.rec);
        rep.check("op9: receipt closed (0 lamports, deleted by the runtime)", rd.map(|a| a.lamports).unwrap_or(0) == 0, String::new());
        rep.check("op9: receipt rent went to the owner", x.lam(&o.pubkey()) == own0 + rec0, format!("{} vs {}", x.lam(&o.pubkey()), own0 + rec0));
        rep.check("op9: payout 8000 = min(10000*40000/50000, exitCap 8000)", rd64(&x.data(&x.dest), 64) == 8000, String::new());
    }

    println!("== other");
    {
        let mut x = W::new(&vault_so, &core_so);
        let ix = Instruction { program_id: x.vp, accounts: vec![w(x.vault)], data: vec![3] };
        expect_err(&mut rep, "op 3 (not written) = 123 invalidInstruction", x.send(vec![ix], &[]), 123);
        let ix = Instruction { program_id: x.vp, accounts: vec![w(x.vault)], data: vec![] };
        expect_err(&mut rep, "empty data = InvalidInstructionData", x.send(vec![ix], &[]), E_IXDATA);
    }

    println!("TOTAL: passed {}, failed {}", rep.ok, rep.bad);
    if rep.bad > 0 { std::process::exit(1); }
}
