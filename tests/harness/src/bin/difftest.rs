//! Diff-test of the insurance module on random inputs.
//!
//! The same vector (accounts before, instruction, slot) is run three ways:
//!   A  our rattlec program (build/ins.so) in LiteSVM;
//!   B  toly's certified ELF (insFullElf, insFull.so built from his AnTT model) in LiteSVM;
//!   M  toly's model `perc.Ins.Module.dispatch` (percolator-rattle/src/Ins/Module.antt) via `antt nf`,
//!      with the svm-antt runtime wrapper `svm.Runtime.Tx.run` (rent check and commit), following
//!      svm-antt tools/difftest.
//! Core in both LiteSVMs is coreEcho (tests/difftest/core_echo.rt), in the model its copy
//! `dt.Echo.coreEcho`: it accepts any CPI and writes what it was given into the market (op, amount, keys,
//! flags), so the CPI is compared by content, not only by return code.
//!
//! A vs M: outcome (success / error code / InsufficientFundsForRent) and for every account
//! of the instruction (except executables) lamports, owner, length and a data checksum.
//! A vs B: outcome, full bytes of all accounts and logs (sol_log_64_ events), without CU lines.
//! Op 0 InitPool is not ported in toly's model; those vectors are compared with B only.
//!
//! CHECKED BY TESTS, NOT PROVEN: agreement on the vectors says nothing about inputs
//! the vectors did not reach.
//!
//! difftest --n N --seed S --ins ins.so --elf insFull.so --echo core_echo.so --model DIR --antt PATH
//!          [--jobs J] [--chunk C] [--keep]
use litesvm::LiteSVM;
use solana_account::Account;
use solana_address::Address;
use solana_clock::Clock;
use solana_instruction::{error::InstructionError, AccountMeta, Instruction};
use solana_message::Message;
use solana_signature::Signature;
use solana_transaction::{Transaction, TransactionError};
use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::path::PathBuf;
use std::process::Command;
use std::sync::{Arc, Mutex};

const TOKEN: [u8; 32] = [
    0x06, 0xdd, 0xf6, 0xe1, 0xd7, 0x65, 0xa1, 0x93, 0xd9, 0xcb, 0xe1, 0x46, 0xce, 0xeb, 0x79, 0xac, 0x1c, 0xb4, 0x85,
    0xed, 0x5f, 0x5b, 0x37, 0x91, 0x3a, 0x8c, 0xf5, 0x85, 0x7e, 0xff, 0x00, 0xa9,
];
const TOKEN22: [u8; 32] = [
    0x06, 0xdd, 0xf6, 0xe1, 0xee, 0x75, 0x8f, 0xde, 0x18, 0x42, 0x5d, 0xbc, 0xe4, 0x6c, 0xcd, 0xda, 0xb6, 0x1a, 0xfc,
    0x4d, 0x83, 0xb9, 0x0d, 0x27, 0xfe, 0xbd, 0xf9, 0x28, 0xd8, 0xa1, 0x8b, 0xfc,
];
const INS: [u8; 32] = [0x17; 32];
const CORE: [u8; 32] = [0x29; 32];
const FEE: [u8; 32] = [0x3b; 32];

const MAGIC_POOL: u32 = 0x50534E49;
const MAGIC_REC: u32 = 0x52534E49;
const MAGIC_MKT: u32 = 0x50544B4D;
const MAGIC_DEX: u32 = 0x58454450;
const POOL_RENT: u64 = 2_060_160;
const P61: u64 = 2305843009213693951;

fn a(b: [u8; 32]) -> Address { Address::new_from_array(b) }

// ---------------------------------------------------------------- randomness (deterministic)
struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E3779B97F4A7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58476D1CE4E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D049BB133111EB);
        z ^ (z >> 31)
    }
    fn below(&mut self, n: u64) -> u64 { if n == 0 { 0 } else { self.next() % n } }
    fn range(&mut self, lo: u64, hi: u64) -> u64 { lo + self.below(hi - lo + 1) }
    fn chance(&mut self, p: f64) -> bool { ((self.next() >> 11) as f64) / ((1u64 << 53) as f64) < p }
    fn key(&mut self) -> Address {
        let mut b = [0u8; 32];
        for c in b.chunks_mut(8) { c.copy_from_slice(&self.next().to_le_bytes()); }
        a(b)
    }
    /// an "interesting" u64: bounds, small, typical, huge
    fn val(&mut self) -> u64 {
        match self.below(14) {
            0 => 0,
            1 => 1,
            2 => self.range(2, 10),
            3 => 999,
            4 => 1000,
            5 => 1001,
            6 => self.range(1, 1_000_000),
            7 => self.range(1_000_000, 1_000_000_000_000),
            8 => self.range(1 << 50, 1 << 62),
            9 => u64::MAX,
            10 => u64::MAX - self.below(3),
            11 => 1 << 63,
            12 => (1 << 32) + self.below(2) - 1,
            _ => self.next(),
        }
    }
}

// ---------------------------------------------------------------- vector
#[derive(Clone)]
struct Acc { name: &'static str, key: Address, lamports: u64, owner: Address, data: Vec<u8> }

#[derive(Clone)]
struct Vector {
    id: usize,
    label: String,
    accs: Vec<Acc>,
    metas: Vec<AccountMeta>,
    data: Vec<u8>,
    slot: u64,
    muts: Vec<String>,
}
impl Vector {
    fn acc(&mut self, name: &str) -> Option<&mut Acc> { self.accs.iter_mut().find(|x| x.name == name) }
    fn op(&self) -> Option<u8> { self.data.first().copied() }
    /// every vector goes to the model except insurance op 0 (InitPool is not ported in toly's model)
    fn model_ok(&self) -> bool { self.label.starts_with('v') || self.op() != Some(0) }
}

fn put(d: &mut [u8], o: usize, w: usize, v: &[u8]) { if o + w <= d.len() { d[o..o + w].copy_from_slice(&v[..w]); } }
fn p64(d: &mut [u8], o: usize, v: u64) { put(d, o, 8, &v.to_le_bytes()); }
fn p32(d: &mut [u8], o: usize, v: u32) { put(d, o, 4, &v.to_le_bytes()); }
fn pk(d: &mut [u8], o: usize, k: &Address) { put(d, o, 32, k.as_ref()); }
/// lamports per byte of rent in LiteSVM 0.18.4 (checked in main)
const LPB: u64 = 2575;
fn rent(len: usize) -> u64 { (128 + len as u64) * LPB }

fn pool_pda(kind: u8, mkt: &Address, cooldown: u64, delay: u64) -> (Address, u8) {
    let tag: &[u8] = if kind == 0 { b"ins_pool" } else { b"buf_pool" };
    let c = cooldown.to_le_bytes();
    let d = delay.to_le_bytes();
    if delay == 0 {
        Address::find_program_address(&[tag, mkt.as_ref(), &c], &a(INS))
    } else {
        Address::find_program_address(&[tag, mkt.as_ref(), &c, &d], &a(INS))
    }
}

fn w(k: Address) -> AccountMeta { AccountMeta::new(k, false) }
fn ws(k: Address) -> AccountMeta { AccountMeta::new(k, true) }
fn r(k: Address) -> AccountMeta { AccountMeta::new_readonly(k, false) }
fn rs(k: Address) -> AccountMeta { AccountMeta::new_readonly(k, true) }

const POOL_FIELDS: &[(usize, usize)] = &[(0, 4), (4, 1), (5, 1), (8, 8), (16, 8), (24, 32), (56, 32), (88, 32), (120, 32), (152, 8), (160, 8)];
const REC_FIELDS: &[(usize, usize)] = &[(0, 4), (4, 4), (8, 8), (16, 32), (48, 32), (80, 8), (88, 8), (96, 8), (104, 8), (112, 8), (120, 8), (128, 8)];
const MKT_FIELDS: &[(usize, usize)] = &[(0, 4), (4, 1), (6, 2), (8, 8), (16, 32), (184, 8), (360, 8), (368, 32), (400, 8), (408, 32)];
const DEX_FIELDS: &[(usize, usize)] = &[(0, 4), (8, 32)];

fn shares(rng: &mut Rng) -> u64 {
    match rng.below(10) {
        0 => rng.range(1, 2000),
        1..=6 => rng.range(1000, 1_000_000_000_000),
        7 | 8 => rng.range(1_000_000_000_000, 1 << 60),
        _ => rng.val().max(1),
    }
}

/// a base "almost valid" vector for op 1..5, then mutations
fn gen_pool_op(rng: &mut Rng, id: usize, op: u8) -> Vector {
    let kind = if rng.chance(0.5) { 0u8 } else { 1 };
    let cooldown = match rng.below(4) { 0 | 1 => 0, 2 => rng.range(1, 1000), _ => rng.range(1, 1_512_000) };
    let want_delay = op == 4 || ((op == 2 || op == 5) && rng.chance(0.6)) || rng.chance(0.3);
    let delay = if want_delay { match rng.below(3) { 0 => 100, 1 => rng.range(1, 10_000), _ => rng.range(1, 1_512_000) } } else { 0 };
    let mid = rng.next();
    let (mkt, dex, mint, receipt, owner, tok, vault) = (rng.key(), rng.key(), rng.key(), rng.key(), rng.key(), rng.key(), rng.key());
    let (pool, bump) = pool_pda(kind, &mkt, cooldown, delay);
    let slot = rng.range(2_000_000, 50_000_000);
    let s_total = if op == 1 && rng.chance(0.3) { 0 } else { shares(rng) };
    let nav = match rng.below(20) {
        0 => 0,
        1 => u64::MAX - rng.below(1000),
        2 => rng.range(1 << 63, u64::MAX),
        _ => (s_total as u128 * rng.range(1, 3000) as u128 / 1000).min(u64::MAX as u128) as u64,
    };
    let bps: u16 = if rng.chance(0.1) { rng.next() as u16 } else { rng.below(10001) as u16 };
    let fronted = if kind == 0 && rng.chance(0.4) { rng.below((nav as u128 * bps as u128 / 10000) as u64 + 1) } else { 0 };
    let (ins_cash, buf_cash) = if kind == 0 { (nav.saturating_sub(fronted), shares(rng)) } else { (shares(rng), nav) };

    let mut pd = vec![0u8; 168];
    p32(&mut pd, 0, MAGIC_POOL);
    pd[4] = bump;
    pd[5] = kind;
    p64(&mut pd, 8, cooldown);
    p64(&mut pd, 16, s_total);
    pk(&mut pd, 24, &a(CORE));
    pk(&mut pd, 56, &dex);
    pk(&mut pd, 88, &mkt);
    pk(&mut pd, 120, &mint);
    p64(&mut pd, 152, delay);
    p64(&mut pd, 160, mid);

    let mut md = vec![0u8; 548];
    p32(&mut md, 0, MAGIC_MKT);
    put(&mut md, 6, 2, &bps.to_le_bytes());
    p64(&mut md, 8, mid);
    pk(&mut md, 16, &dex);
    p64(&mut md, 184, ins_cash);
    p64(&mut md, 360, fronted);
    pk(&mut md, 368, &if kind == 0 { pool } else { rng.key() });
    p64(&mut md, 400, buf_cash);
    pk(&mut md, 408, &if kind == 1 { pool } else { rng.key() });

    let mut dd = vec![0u8; 136];
    p32(&mut dd, 0, MAGIC_DEX);
    pk(&mut dd, 8, &mint);

    let mut rd = vec![0u8; 136];
    let mut fresh = false;
    let mut amount: u64;
    let mut extra: Option<u64> = None;
    let rec_common = |rd: &mut Vec<u8>, sh: u64| {
        p32(rd, 0, MAGIC_REC);
        p64(rd, 8, sh);
        pk(rd, 16, &pool);
        pk(rd, 48, &owner);
    };
    match op {
        1 => {
            fresh = rng.chance(0.5);
            if !fresh {
                let sh = rng.below(s_total.max(1));
                rec_common(&mut rd, sh);
                p32(&mut rd, 4, rng.next() as u32);
                p64(&mut rd, 80, slot - rng.below(1000));
                p64(&mut rd, 104, slot - rng.below(1000));
                p64(&mut rd, 128, if rng.chance(0.7) { sh } else { rng.below(sh + 1) });
            }
            amount = if s_total == 0 { rng.range(1001, 1_000_000_000_000) } else { rng.range(1, 1_000_000_000_000) };
            if rng.chance(0.3) { extra = Some(if rng.chance(0.5) { 0 } else { rng.val() }); }
            // targeted violations (check order is visible only when several break at once)
            if rng.chance(0.1) { amount = if rng.chance(0.5) { 0 } else { rng.range(1, 1000) }; }
            if rng.chance(0.1) { extra = Some(rng.val()); }
        }
        2 => {
            let sh = if rng.chance(0.05) { s_total + rng.range(1, 100) } else { rng.range(1, s_total.max(1)) };
            let burn = if rng.chance(0.1) { sh + rng.range(1, 100) } else if rng.chance(0.05) { 0 } else { rng.range(1, sh) };
            rec_common(&mut rd, sh);
            let last = if cooldown > 0 && rng.chance(0.15) { slot - rng.below(cooldown) } else { slot.saturating_sub(cooldown).saturating_sub(rng.below(100)) };
            p64(&mut rd, 80, last);
            if delay > 0 {
                let pending = if rng.chance(0.1) { rng.below(burn) } else if rng.chance(0.05) { 0 } else { rng.range(burn.min(sh), sh) };
                let unlock = if rng.chance(0.15) { slot + rng.range(1, 1000) } else { slot - rng.below(100) };
                p64(&mut rd, 88, pending);
                p64(&mut rd, 96, unlock);
                p64(&mut rd, 112, unlock.saturating_sub(delay));
                let cap = (pending as u128 * nav as u128 / s_total.max(1) as u128).min(u64::MAX as u128) as u64;
                p64(&mut rd, 120, cap);
            }
            p64(&mut rd, 104, slot - rng.below(100000).min(slot));
            p64(&mut rd, 128, rng.below(sh + 1));
            amount = burn;
            if rng.chance(0.3) { extra = Some(if rng.chance(0.5) { 0 } else { rng.below(nav / 2 + 1) }); }
        }
        3 => {
            rec_common(&mut rd, if rng.chance(0.2) { rng.range(1, 1000) } else { 0 });
            amount = 0;
        }
        4 => {
            let sh = rng.range(1, s_total.max(1));
            rec_common(&mut rd, sh);
            p64(&mut rd, 80, slot - rng.below(1000));
            p64(&mut rd, 128, sh);
            amount = rng.range(1, sh);
            if rng.chance(0.2) { p64(&mut rd, 88, rng.range(1, sh)); }
            if rng.chance(0.2) { amount = sh + rng.range(1, 1000); }
            if rng.chance(0.05) { amount = 0; }
        }
        _ => {
            let sh = rng.below(s_total.max(1));
            rec_common(&mut rd, sh);
            if rng.chance(0.6) {
                p64(&mut rd, 88, rng.range(1, sh.max(1)));
                p64(&mut rd, 96, slot + rng.below(1000));
                p64(&mut rd, 112, slot - rng.below(1000));
                p64(&mut rd, 120, rng.val());
            }
            amount = 0;
        }
    }
    let mut data = vec![op];
    if op == 1 || op == 2 || op == 4 {
        data.extend_from_slice(&amount.to_le_bytes());
        if let Some(x) = extra { data.extend_from_slice(&x.to_le_bytes()); }
    }
    let _ = &mut amount;

    let mut accs = vec![
        Acc { name: "pool", key: pool, lamports: rent(168), owner: a(INS), data: pd },
        Acc { name: "receipt", key: receipt, lamports: rent(136), owner: a(INS), data: rd },
        Acc { name: "owner", key: owner, lamports: 1_000_000_000, owner: Address::default(), data: vec![] },
        Acc { name: "mkt", key: mkt, lamports: rent(548), owner: a(CORE), data: md },
    ];
    if op == 1 || op == 2 {
        accs.push(Acc { name: "dex", key: dex, lamports: rent(136), owner: a(CORE), data: dd });
        accs.push(Acc { name: "tok", key: tok, lamports: rent(165), owner: a(TOKEN), data: vec![0u8; 165] });
        accs.push(Acc { name: "mint", key: mint, lamports: rent(82), owner: a(TOKEN), data: vec![0u8; 82] });
        accs.push(Acc { name: "vault", key: vault, lamports: rent(165), owner: a(TOKEN), data: vec![0u8; 165] });
    }
    let metas = match op {
        1 | 2 => vec![
            w(pool), if op == 1 && fresh { ws(receipt) } else { w(receipt) }, rs(owner), w(dex), w(mkt), w(tok), r(mint), w(vault),
            r(a(TOKEN)), r(a(CORE)),
        ],
        3 => vec![w(receipt), ws(owner)],
        4 => vec![r(pool), w(receipt), rs(owner), r(mkt)],
        _ => vec![w(receipt), rs(owner)],
    };
    let label = format!("op{op}{}", if kind == 1 { "b" } else { "" });
    Vector { id, label, accs, metas, data, slot, muts: vec![] }
}

/// op 0 InitPool (A vs B only: op 0 is not ported in toly's model)
fn gen_init(rng: &mut Rng, id: usize) -> Vector {
    let kind = if rng.chance(0.5) { 0u8 } else { 1 };
    let cooldown = if rng.chance(0.5) { 0 } else { rng.range(1, 1_512_000) };
    let delay = if rng.chance(0.5) { 0 } else { rng.range(1, 1_512_000) };
    let (mkt, dex, mint, payer) = (rng.key(), rng.key(), rng.key(), rng.key());
    let (pool, bump) = pool_pda(kind, &mkt, cooldown, delay);
    let mut md = vec![0u8; 548];
    p32(&mut md, 0, MAGIC_MKT);
    p64(&mut md, 8, rng.next());
    pk(&mut md, 16, &dex);
    pk(&mut md, 368, &if kind == 0 { pool } else { rng.key() });
    pk(&mut md, 408, &if kind == 1 { pool } else { rng.key() });
    let mut dd = vec![0u8; 136];
    p32(&mut dd, 0, MAGIC_DEX);
    pk(&mut dd, 8, &mint);
    let rent_arg = if rng.chance(0.8) { POOL_RENT + rng.below(3) * rng.below(1_000_000) } else { rng.val() };
    let mut data = vec![0u8, bump];
    data.extend_from_slice(&cooldown.to_le_bytes());
    data.extend_from_slice(&rent_arg.to_le_bytes());
    match rng.below(4) {
        0 => { if delay != 0 { data.extend_from_slice(&delay.to_le_bytes()); data.push(kind); } }
        _ => { data.extend_from_slice(&delay.to_le_bytes()); data.push(kind); }
    }
    let mut accs = vec![
        Acc { name: "payer", key: payer, lamports: 10_000_000_000, owner: Address::default(), data: vec![] },
        Acc { name: "mkt", key: mkt, lamports: rent(548), owner: a(CORE), data: md },
        Acc { name: "dex", key: dex, lamports: rent(136), owner: a(CORE), data: dd },
        Acc { name: "mint", key: mint, lamports: rent(82), owner: a(TOKEN), data: vec![0u8; 82] },
    ];
    if rng.chance(0.2) {
        // pool with lamports before init (the rent top-up Transfer is smaller or not needed)
        accs.push(Acc { name: "pool", key: pool, lamports: rng.range(1, 3_000_000), owner: Address::default(), data: vec![] });
    }
    let metas = vec![w(pool), ws(payer), r(mkt), r(dex), r(mint), r(a(CORE)), r(Address::default())];
    let label = format!("op0{}", if kind == 1 { "b" } else { "" });
    Vector { id, label, accs, metas, data, slot: rng.range(2_000_000, 50_000_000), muts: vec![] }
}

/// Vault: explained differences from toly's model. toly's model (perc.Vault.Module) was ported from
/// percolator-lean f216be7 (Dec 18), vault.rt from percolator-lean 2899161 (Dec 20): Lean itself changed
/// these checks in between. Each condition is exact: A failed exactly on a check the model does not have.
fn vault_known(v: &Vector, oa: &Out) -> Option<String> {
    let op = v.op()?;
    let st = &oa.status;
    let is = |e: InstructionError| *st == Status::IxErr(0, e);
    let len_of = |i: usize| v.metas.get(i).and_then(|m| v.accs.iter().find(|x| x.key == m.pubkey)).map_or(0, |x| x.data.len());
    let nmin = if op == 5 { 5 } else { 3 };
    if (op == 5 || op == 6) && v.metas.len() >= nmin && !v.metas[0].is_writable && v.metas[0].pubkey != v.metas[1].pubkey && is(InstructionError::InvalidAccountData) {
        return Some(format!("Vault op {op}: writable(vault) is checked right after alias (Lean e37bfd9, Query.Update2), later in toly's model (f216be7)"));
    }
    if op == 9 && is(InstructionError::Custom(109)) && v.metas.len() > 11
        && (11..v.metas.len()).any(|i| v.metas[..i].iter().any(|m| m.pubkey == v.metas[i].pubkey)) {
        return Some("Vault op 9: a trailing market account duplicates an earlier one, 109: Lean appendTrailReadonlyLoop does requireNonDup (in both f216be7 and 2899161), toly's model takes the trail from env.trail without this check (model gap)".into());
    }
    if op == 5 && v.data.len() < 9 && v.metas.len() >= 5 && is(InstructionError::Custom(109)) {
        return Some("Vault op 5: account duplicates before the data length (Lean e37bfd9 Update2), data length first in toly's model (f216be7)".into());
    }
    if op == 9 && is(InstructionError::InvalidAccountData) && v.metas.len() >= 11 && (len_of(4) != 136 || len_of(5) != 976) {
        return Some("Vault op 9: exact Dex (136) and portfolio (976) sizes, InvalidAccountData (Lean 38314b3 \"Guard short-account reads\"); absent in toly's model (f216be7), a short account = AccountDataTooSmall".into());
    }
    if op == 9 && v.metas.len() >= 11 && matches!(st, Status::IxErr(_, InstructionError::PrivilegeEscalation) | Status::IxErr(_, InstructionError::ProgramFailedToComplete)) {
        let vk = v.metas[0].pubkey;
        let bump = v.accs.iter().find(|x| x.key == vk).and_then(|x| x.data.get(4).copied());
        let pda_ok = bump.map_or(false, |b| Address::create_program_address(&[b"pvlt", vk.as_ref(), &[b]], &a(INS)).map_or(false, |x| x == v.metas[6].pubkey));
        let w_bad = [3usize, 4, 5, 8].iter().any(|&i| !v.metas[i].is_writable);
        if !pda_ok || w_bad {
            return Some(format!("Vault op 9: the runtime rejects the CPI into Core op 7 ({}): a CPI account not writable or vaultAuthPda not the PDA [\"pvlt\", vault, bump]; svm.Cpi.invoke in the model does not check privileges", status_str(st)));
        }
    }
    None
}

/// Withdraw: PDA seeds from the pool data (as the program takes them) do not give the key of account 0
fn pool_seeds_bad(v: &Vector) -> bool {
    let Some(pk) = v.metas.first().map(|m| m.pubkey) else { return false };
    let Some(pool) = v.accs.iter().find(|x| x.key == pk) else { return true };
    let d = &pool.data;
    if d.len() < 168 { return true; }
    let tag: &[u8] = if d[5] == 0 { b"ins_pool" } else { b"buf_pool" };
    let (bump, cd, dl, mkt) = ([d[4]], &d[8..16], &d[152..160], &d[88..120]);
    let delay = u64::from_le_bytes(dl.try_into().unwrap());
    let r = if delay == 0 {
        Address::create_program_address(&[tag, mkt, cd, &bump], &a(INS))
    } else {
        Address::create_program_address(&[tag, mkt, cd, dl, &bump], &a(INS))
    };
    r.map_or(true, |x| x != pk)
}

fn is_prog(k: &Address) -> bool { *k == a(INS) || *k == a(CORE) || *k == a(TOKEN) || *k == a(TOKEN22) || *k == Address::default() }

fn mutate(rng: &mut Rng, v: &mut Vector) {
    let n = match rng.below(20) { 0..=6 => 0, 7..=13 => 1, 14..=16 => 2, 17 | 18 => 3, _ => 4 + rng.below(4) };
    for _ in 0..n {
        let kind = rng.below(15);
        if v.metas.is_empty() && matches!(kind, 5 | 6 | 7 | 14) { continue; }
        let m = match kind {
            0..=4 => {
                // account field
                let names: Vec<&'static str> = v.accs.iter().filter(|x| !x.data.is_empty()).map(|x| x.name).collect();
                if names.is_empty() { continue; }
                let name = names[rng.below(names.len() as u64) as usize];
                let fields = match name {
                    "pool" => POOL_FIELDS, "receipt" => REC_FIELDS, "mkt" => MKT_FIELDS, "dex" => DEX_FIELDS,
                    "vault" => VAULT_FIELDS, "vreceipt" => VREC_FIELDS, "pfl" => PFL_FIELDS, "dest" => TOK_FIELDS,
                    _ => &[(0usize, 8usize)][..],
                };
                let (o, wd) = fields[rng.below(fields.len() as u64) as usize];
                let other_keys: Vec<Address> = v.accs.iter().map(|x| x.key).chain([a(INS), a(CORE), Address::default()]).collect();
                let val: Vec<u8> = if wd == 32 {
                    if rng.chance(0.6) { other_keys[rng.below(other_keys.len() as u64) as usize].as_ref().to_vec() } else { rng.key().as_ref().to_vec() }
                } else {
                    rng.val().to_le_bytes().to_vec()
                };
                let acc = v.acc(name).unwrap();
                put(&mut acc.data, o, wd, &val);
                format!("{name}[{o}..{}]", o + wd)
            }
            5 => {
                // signer / writable flag (except programs)
                let i = rng.below(v.metas.len() as u64) as usize;
                if is_prog(&v.metas[i].pubkey) { continue; }
                if rng.chance(0.5) { v.metas[i].is_signer ^= true; format!("meta{i}.signer") } else { v.metas[i].is_writable ^= true; format!("meta{i}.writable") }
            }
            6 => {
                // duplicate: replace account i with the key of account j
                if v.metas.len() < 2 { continue; }
                let i = rng.below(v.metas.len() as u64) as usize;
                let j = rng.below(v.metas.len() as u64) as usize;
                if i == j || is_prog(&v.metas[i].pubkey) || is_prog(&v.metas[j].pubkey) { continue; }
                v.metas[i].pubkey = v.metas[j].pubkey;
                format!("meta{i}=meta{j}")
            }
            7 => {
                let n = rng.below(v.metas.len() as u64) as usize;
                v.metas.truncate(n);
                format!("accounts={n}")
            }
            8 => {
                let k = rng.key();
                v.metas.push(if rng.chance(0.5) { w(k) } else { r(k) });
                "extra account".into()
            }
            9 => {
                // instruction data: length
                let n = rng.below(28) as usize;
                v.data.resize(n, rng.next() as u8);
                format!("ixlen={n}")
            }
            10 => {
                if v.data.len() >= 9 { let x = rng.val(); v.data[1..9].copy_from_slice(&x.to_le_bytes()); "amount".into() } else { continue; }
            }
            11 => {
                // account owner / size / lamports
                let i = rng.below(v.accs.len() as u64) as usize;
                let acc = &mut v.accs[i];
                match rng.below(3) {
                    0 => { acc.owner = [a(INS), a(CORE), Address::default(), a(TOKEN), rng.key()][rng.below(5) as usize]; format!("{}.owner", acc.name) }
                    1 => {
                        let l = acc.data.len() as u64;
                        let nl = if rng.chance(0.5) { rng.below(l + 1) } else { l + rng.range(1, 64) } as usize;
                        acc.data.resize(nl, 0);
                        acc.lamports = rent(nl);
                        format!("{}.len={nl}", acc.name)
                    }
                    _ => { acc.lamports = rng.range(1, rent(acc.data.len())); format!("{}.lamports", acc.name) }
                }
            }
            12 => {
                v.slot = match rng.below(3) { 0 => rng.below(1_000_000), 1 => v.slot + rng.range(1, 2_000_000), _ => rng.val() >> 1 };
                format!("slot={}", v.slot)
            }
            13 => {
                // token program
                if v.metas.len() > 8 && v.data.first().map_or(false, |o| *o == 1 || *o == 2) {
                    v.metas[8].pubkey = if rng.chance(0.6) { a(TOKEN22) } else { rng.key() };
                    "tokProg".into()
                } else { continue; }
            }
            _ => {
                // replace a key with a new one (no such account)
                let i = rng.below(v.metas.len().max(1) as u64) as usize;
                if i >= v.metas.len() || is_prog(&v.metas[i].pubkey) { continue; }
                v.metas[i].pubkey = rng.key();
                format!("meta{i}=new key")
            }
        };
        v.muts.push(m);
    }
}

// ---------------------------------------------------------------- Vault (ops 5, 6, 9): against the model only
const MAGIC_PVAULT: u32 = 0x544C5650;
const MAGIC_PVREC: u32 = 0x524C5650;
const MAGIC_PFL: u32 = 0x4F4C4650;
const VAULT_FIELDS: &[(usize, usize)] = &[(0, 4), (4, 1), (8, 32), (40, 32), (72, 32), (136, 8), (152, 8), (264, 8), (296, 8)];
const VREC_FIELDS: &[(usize, usize)] = &[(0, 4), (8, 32), (40, 32), (72, 8), (80, 8), (88, 8), (96, 8), (104, 8), (112, 8), (120, 8), (128, 8), (136, 8), (144, 8)];
const PFL_FIELDS: &[(usize, usize)] = &[(0, 4), (16, 8), (88, 8), (104, 8)];
const TOK_FIELDS: &[(usize, usize)] = &[(0, 32), (32, 32), (108, 1)];

fn gen_vault(rng: &mut Rng, id: usize, op: u8) -> Vector {
    let (vault, receipt, owner, pfl, dex, mint, dest, dexv) = (rng.key(), rng.key(), rng.key(), rng.key(), rng.key(), rng.key(), rng.key(), rng.key());
    let (auth, bump) = Address::find_program_address(&[b"pvlt", vault.as_ref()], &a(INS));
    let slot = rng.range(2_000_000, 50_000_000);
    let s_total = shares(rng).max(1001) + 1000;
    let lockup = [0, 0, rng.range(1, 1000), rng.range(1, 1_000_000)][rng.below(4) as usize];
    let delay = [0, rng.range(1, 1000), rng.range(1, 1_000_000)][rng.below(3) as usize];
    let sh = if rng.chance(0.05) { s_total + rng.range(1, 100) } else { rng.range(1, s_total - 1000) };
    let pending = match op {
        5 => if rng.chance(0.15) { rng.range(1, sh) } else { 0 },
        _ => if rng.chance(0.1) { 0 } else if rng.chance(0.1) { sh + rng.range(1, 100) } else { rng.range(1, sh) },
    };
    let tot_pend = if rng.chance(0.1) { rng.below(pending + 1) } else { pending + rng.below(1_000_000) };
    let cap = rng.below(1_000_000_000_000) + rng.below(2) * rng.val();
    let locked = if rng.chance(0.7) { 0 } else { rng.below(1_000_000_000_000) };
    let nav_cap = if rng.chance(0.1) { 0 } else { rng.below(1 << 50) };
    let mut vd = vec![0u8; 304];
    p32(&mut vd, 0, MAGIC_PVAULT);
    vd[4] = bump;
    pk(&mut vd, 8, &a(CORE));
    pk(&mut vd, 40, &dex);
    pk(&mut vd, 72, &pfl);
    p64(&mut vd, 136, lockup);
    p64(&mut vd, 152, s_total);
    p64(&mut vd, 264, delay);
    p64(&mut vd, 296, tot_pend);
    let mut rd = vec![0u8; 152];
    p32(&mut rd, 0, MAGIC_PVREC);
    pk(&mut rd, 8, &vault);
    pk(&mut rd, 40, &owner);
    p64(&mut rd, 72, sh);
    let last_dep = if lockup > 0 && rng.chance(0.15) { slot - rng.below(lockup.min(slot)) } else { slot.saturating_sub(lockup).saturating_sub(rng.below(1000)) };
    p64(&mut rd, 80, last_dep);
    p64(&mut rd, 88, pending);
    if pending > 0 {
        let unlock = if rng.chance(0.15) { slot + rng.range(1, 1000) } else { slot - rng.below(1000) };
        p64(&mut rd, 96, unlock);
        p64(&mut rd, 112, unlock.saturating_sub(delay));
        p64(&mut rd, 120, (pending as u128 * nav_cap as u128 / s_total as u128) as u64 + rng.below(3));
    }
    p64(&mut rd, 104, slot - rng.below(100_000));
    p64(&mut rd, 128, rng.below(sh + 1));
    p64(&mut rd, 136, rng.below(1 << 40));
    p64(&mut rd, 144, if rng.chance(0.1) { slot + rng.below(100) } else { slot - rng.below(100_000) });
    let mut fd = vec![0u8; 976];
    p32(&mut fd, 0, MAGIC_PFL);
    p64(&mut fd, 16, locked);
    pk(&mut fd, 24, &dex);
    pk(&mut fd, 56, &auth);
    p64(&mut fd, 88, nav_cap.saturating_sub(locked));
    let mut dd = vec![0u8; 136];
    p32(&mut dd, 0, MAGIC_DEX);
    pk(&mut dd, 8, &mint);
    let mut td = vec![0u8; 165];
    pk(&mut td, 0, &mint);
    pk(&mut td, 32, &owner);
    td[108] = 1;
    let _ = cap;
    let mut accs = vec![
        Acc { name: "vault", key: vault, lamports: rent(304), owner: a(INS), data: vd },
        Acc { name: "vreceipt", key: receipt, lamports: rent(152), owner: a(INS), data: rd },
        Acc { name: "owner", key: owner, lamports: 1_000_000_000, owner: Address::default(), data: vec![] },
        Acc { name: "pfl", key: pfl, lamports: rent(976), owner: a(CORE), data: fd },
    ];
    let mut data = vec![op];
    let metas = match op {
        5 => {
            let req = if rng.chance(0.1) { 0 } else if rng.chance(0.1) { sh + rng.range(1, 100) } else { rng.range(1, sh) };
            data.extend_from_slice(&req.to_le_bytes());
            let mut m = vec![w(vault), w(receipt), rs(owner), r(pfl), r(a(CORE))];
            if rng.chance(0.1) { m.push(r(rng.key())); }
            m
        }
        6 => vec![w(vault), w(receipt), rs(owner)],
        _ => {
            accs.push(Acc { name: "dest", key: dest, lamports: rent(165), owner: a(TOKEN), data: td });
            accs.push(Acc { name: "dex", key: dex, lamports: rent(136), owner: a(CORE), data: dd });
            accs.push(Acc { name: "mint", key: mint, lamports: rent(82), owner: a(TOKEN), data: vec![0u8; 82] });
            accs.push(Acc { name: "dexv", key: dexv, lamports: rent(165), owner: a(TOKEN), data: vec![0u8; 165] });
            let mut m = vec![w(vault), w(receipt), w(owner), w(dest), w(dex), w(pfl), r(auth), r(mint), w(dexv), r(a(TOKEN)), r(a(CORE))];
            if rng.chance(0.1) { m.push(r(rng.key())); }
            m
        }
    };
    Vector { id, label: format!("vop{op}"), accs, metas, data, slot, muts: vec![] }
}

fn gen_vault_any(rng: &mut Rng, id: usize) -> Vector {
    let mut v = match rng.below(100) {
        0..=34 => gen_vault(rng, id, 5),
        35..=54 => gen_vault(rng, id, 6),
        55..=96 => gen_vault(rng, id, 9),
        _ => {
            let op = [5u8, 6, 9][rng.below(3) as usize];
            let mut v = gen_vault(rng, id, op);
            if rng.chance(0.2) { v.data.clear() } else { v.data[0] = [0u8, 1, 2, 3, 4, 7, 8, 10, 255][rng.below(9) as usize]; }
            v.label = "vop?".into();
            v
        }
    };
    mutate(rng, &mut v);
    v
}

fn gen(rng: &mut Rng, id: usize) -> Vector {
    let mut v = match rng.below(100) {
        0..=5 => gen_init(rng, id),
        6..=30 => gen_pool_op(rng, id, 1),
        31..=60 => gen_pool_op(rng, id, 2),
        61..=72 => gen_pool_op(rng, id, 3),
        73..=86 => gen_pool_op(rng, id, 4),
        87..=96 => gen_pool_op(rng, id, 5),
        _ => {
            let op = 1 + rng.below(5) as u8;
            let mut v = gen_pool_op(rng, id, op);
            if rng.chance(0.2) { v.data.clear() } else { v.data[0] = rng.range(6, 255) as u8; }
            v.label = "op?".into();
            v
        }
    };
    mutate(rng, &mut v);
    v
}

// ---------------------------------------------------------------- LiteSVM run
#[derive(Clone, Debug, PartialEq)]
enum Status { Ok, IxErr(u8, InstructionError), Rent(Address), Other(String) }

struct Out {
    status: Status,
    /// instruction keys without executables (in order, no repeats) and their state after
    keys: Vec<Address>,
    post: Vec<Option<Account>>,
    pre: Vec<Option<Account>>,
    logs: Vec<String>,
}

fn run_svm(ins_so: &[u8], echo_so: &[u8], v: &Vector) -> Out {
    let mut svm = LiteSVM::new().with_sigverify(false);
    svm.add_program(a(INS), ins_so).unwrap();
    svm.add_program(a(CORE), echo_so).unwrap();
    let mut clock: Clock = svm.get_sysvar();
    clock.slot = v.slot;
    svm.set_sysvar(&clock);
    for x in &v.accs {
        svm.set_account(x.key, Account { lamports: x.lamports, data: x.data.clone(), owner: x.owner, executable: false, rent_epoch: u64::MAX }).unwrap();
    }
    svm.airdrop(&a(FEE), 10_000_000_000).unwrap();
    let mut keys: Vec<Address> = vec![];
    for m in &v.metas {
        if keys.contains(&m.pubkey) { continue; }
        if svm.get_account(&m.pubkey).map_or(false, |x| x.executable) { continue; }
        keys.push(m.pubkey);
    }
    let pre: Vec<Option<Account>> = keys.iter().map(|k| svm.get_account(k)).collect();
    let ix = Instruction { program_id: a(INS), accounts: v.metas.clone(), data: v.data.clone() };
    let msg = Message::new_with_blockhash(&[ix], Some(&a(FEE)), &svm.latest_blockhash());
    let n = msg.header.num_required_signatures as usize;
    let mkeys = msg.account_keys.clone();
    let tx = Transaction { signatures: vec![Signature::default(); n], message: msg };
    let (status, logs) = match svm.send_transaction(tx) {
        Ok(m) => (Status::Ok, m.logs),
        Err(f) => {
            let st = match &f.err {
                TransactionError::InstructionError(i, e) => Status::IxErr(*i, e.clone()),
                TransactionError::InsufficientFundsForRent { account_index } => Status::Rent(mkeys[*account_index as usize]),
                e => Status::Other(format!("{e:?}")),
            };
            (st, f.meta.logs)
        }
    };
    let logs = logs.into_iter().filter(|l| !l.contains(" consumed ")).collect();
    let post = keys.iter().map(|k| svm.get_account(k).filter(|x| x.lamports > 0)).collect();
    Out { status, keys, post, pre, logs }
}

// ---------------------------------------------------------------- numbers in the model's encoding
fn le_decimal(bytes: &[u8]) -> String {
    let mut digits = vec![0u32];
    for &b in bytes.iter().rev() {
        let mut carry = b as u64;
        for d in digits.iter_mut() {
            let v = (*d as u64) * 256 + carry;
            *d = (v % 1_000_000_000) as u32;
            carry = v / 1_000_000_000;
        }
        while carry > 0 {
            digits.push((carry % 1_000_000_000) as u32);
            carry /= 1_000_000_000;
        }
    }
    let mut s = format!("{}", digits.last().unwrap());
    for d in digits.iter().rev().skip(1) { write!(s, "{d:09}").unwrap(); }
    s
}
fn kn(k: &Address) -> String { le_decimal(k.as_ref()) }
fn ck(data: &[u8]) -> u64 { data.iter().fold(0u64, |h, &b| ((h as u128 * 257 + b as u128 + 1) % P61 as u128) as u64) }

/// InstructionError in the svm.Runtime.Err encoding (as in svm-antt tools/difftest)
fn ie_code(e: &InstructionError) -> String {
    const ORDER: [&str; 55] = [
        "GenericError", "InvalidArgument", "InvalidInstructionData", "InvalidAccountData", "AccountDataTooSmall", "InsufficientFunds",
        "IncorrectProgramId", "MissingRequiredSignature", "AccountAlreadyInitialized", "UninitializedAccount", "UnbalancedInstruction",
        "ModifiedProgramId", "ExternalAccountLamportSpend", "ExternalAccountDataModified", "ReadonlyLamportChange", "ReadonlyDataModified",
        "DuplicateAccountIndex", "ExecutableModified", "RentEpochModified", "NotEnoughAccountKeys", "AccountDataSizeChanged",
        "AccountNotExecutable", "AccountBorrowFailed", "AccountBorrowOutstanding", "DuplicateAccountOutOfSync", "Custom", "InvalidError",
        "ExecutableDataModified", "ExecutableLamportChange", "ExecutableAccountNotRentExempt", "UnsupportedProgramId", "CallDepth",
        "MissingAccount", "ReentrancyNotAllowed", "MaxSeedLengthExceeded", "InvalidSeeds", "InvalidRealloc", "ComputationalBudgetExceeded",
        "PrivilegeEscalation", "ProgramEnvironmentSetupFailure", "ProgramFailedToComplete", "ProgramFailedToCompile", "Immutable",
        "IncorrectAuthority", "BorshIoError", "AccountNotRentExempt", "InvalidAccountOwner", "ArithmeticOverflow", "UnsupportedSysvar",
        "IllegalOwner", "MaxAccountsDataAllocationsExceeded", "MaxAccountsExceeded", "MaxInstructionTraceLengthExceeded",
        "BuiltinProgramsMustConsumeComputeUnits", "BailOut",
    ];
    if let InstructionError::Custom(n) = e { return n.to_string(); }
    let builtin: &[(&str, u64)] = &[
        ("InvalidArgument", 2), ("InvalidInstructionData", 3), ("InvalidAccountData", 4), ("AccountDataTooSmall", 5),
        ("InsufficientFunds", 6), ("IncorrectProgramId", 7), ("MissingRequiredSignature", 8), ("AccountAlreadyInitialized", 9),
        ("UninitializedAccount", 10), ("NotEnoughAccountKeys", 11), ("AccountBorrowFailed", 12), ("MaxSeedLengthExceeded", 13),
        ("InvalidSeeds", 14), ("BorshIoError", 15), ("AccountNotRentExempt", 16), ("UnsupportedSysvar", 17), ("IllegalOwner", 18),
        ("MaxAccountsDataAllocationsExceeded", 19), ("InvalidRealloc", 20), ("MaxInstructionTraceLengthExceeded", 21),
        ("BuiltinProgramsMustConsumeComputeUnits", 22), ("InvalidAccountOwner", 23), ("ArithmeticOverflow", 24), ("Immutable", 25),
        ("IncorrectAuthority", 26),
    ];
    let name = format!("{e:?}");
    let name = name.split(['(', ' ']).next().unwrap().to_string();
    if let Some((_, k)) = builtin.iter().find(|(n, _)| *n == name) { return ((*k as u128) << 32).to_string(); }
    let d = ORDER.iter().position(|n| *n == name).unwrap_or_else(|| panic!("unknown InstructionError {name}"));
    (((64 + d) as u128) << 32).to_string()
}

fn report(o: &Out) -> Vec<String> {
    match &o.status {
        Status::Ok => {
            let mut v = vec!["0".to_string()];
            for x in &o.post {
                match x {
                    Some(acc) => { v.push(acc.lamports.to_string()); v.push(kn(&acc.owner)); v.push(acc.data.len().to_string()); v.push(ck(&acc.data).to_string()); }
                    None => { v.extend(["0", "0", "0", "0"].iter().map(|s| s.to_string())); }
                }
            }
            v
        }
        Status::IxErr(i, e) => vec!["1".into(), i.to_string(), ie_code(e)],
        Status::Rent(k) => vec!["2".into(), kn(k)],
        Status::Other(s) => vec!["X".into(), s.clone()],
    }
}

fn status_str(s: &Status) -> String {
    match s {
        Status::Ok => "ok".into(),
        Status::IxErr(_, InstructionError::Custom(n)) => format!("Custom({n})"),
        Status::IxErr(_, e) => format!("{e:?}"),
        Status::Rent(_) => "InsufficientFundsForRent".into(),
        Status::Other(s) => s.clone(),
    }
}

// ---------------------------------------------------------------- model terms
fn list(xs: impl IntoIterator<Item = String>) -> String {
    let v: Vec<String> = xs.into_iter().collect();
    if v.is_empty() { "[]".into() } else { format!("[ {} ]", v.join(", ")) }
}

fn model_term(v: &Vector, o: &Out, i: usize, lpb: u64, h: &str, out: &mut String) {
    // db: instruction keys in the BEFORE state (the model needs no executable accounts: nobody reads their bytes)
    let mut db = "(λ (k : ℕ). empty)".to_string();
    for (k, acc) in o.keys.iter().zip(o.pre.iter()) {
        if let Some(acc) = acc {
            db = format!(
                "(upd {db} {} (record {{ lamports = {}; owner = {}; executable = false; bytes = {} }}))",
                kn(k), acc.lamports, kn(&acc.owner), list(acc.data.iter().map(|b| b.to_string()))
            );
        }
    }
    let mut signers: Vec<Address> = vec![];
    let mut writable: Vec<Address> = vec![];
    for m in &v.metas {
        if m.is_signer && !signers.contains(&m.pubkey) { signers.push(m.pubkey); }
        if m.is_writable && !writable.contains(&m.pubkey) { writable.push(m.pubkey); }
    }
    writeln!(out, "abbrev d{i} : Db\nd{i} = {db}\n").unwrap();
    writeln!(
        out,
        "abbrev x{i} : Ix\nx{i} = record {{ prog = {}; accs = {}; signers = {}; writable = {}; ixd = {}; slot = {}; slot_ok = omega }}\n",
        kn(&a(INS)),
        list(v.metas.iter().map(|m| kn(&m.pubkey))),
        list(signers.iter().map(kn)),
        list(writable.iter().map(kn)),
        list(v.data.iter().map(|b| b.to_string())),
        v.slot
    )
    .unwrap();
    writeln!(
        out,
        "abbrev v{i} : List ℕ\nv{i} = report {} (run {lpb} {h} {} (x{i} ∷ []) d{i})\n",
        list(o.keys.iter().map(kn)),
        list(writable.iter().map(kn))
    )
    .unwrap();
}

const HEADER: &str = "-- GENERATED by tests/harness/src/bin/difftest.rs: diff-test vectors as inputs to toly's model.
from Prim.Native.Nat use ℕ
from std.Bool use true, false
from std.List use List, [], ◌∷◌
from svm.Account use Db, Ix, upd, empty
from svm.Runtime.Tx use run
from dt.Report use report, cat
from dt.Echo use insH
from dt.VaultH use vaultH
";

fn parse_nums(s: &str) -> Vec<String> {
    let mut v = vec![];
    let mut cur = String::new();
    for c in s.chars() {
        if c.is_ascii_digit() { cur.push(c); } else if !cur.is_empty() { v.push(std::mem::take(&mut cur)); }
    }
    if !cur.is_empty() { v.push(cur); }
    v
}

// ---------------------------------------------------------------- main
fn main() {
    let mut args = std::env::args().skip(1);
    let (mut n, mut seed, mut jobs, mut chunk) = (1000usize, 1u64, 8usize, 40usize);
    let (mut ins, mut elf, mut echo, mut model, mut antt) = (PathBuf::new(), PathBuf::new(), PathBuf::new(), PathBuf::new(), PathBuf::new());
    let mut keep = false;
    let mut vault = false;
    while let Some(x) = args.next() {
        match x.as_str() {
            "--n" => n = args.next().unwrap().parse().unwrap(),
            "--seed" => seed = args.next().unwrap().parse().unwrap(),
            "--jobs" => jobs = args.next().unwrap().parse().unwrap(),
            "--chunk" => chunk = args.next().unwrap().parse().unwrap(),
            "--ins" => ins = args.next().unwrap().into(),
            "--elf" => elf = args.next().unwrap().into(),
            "--echo" => echo = args.next().unwrap().into(),
            "--model" => model = args.next().unwrap().into(),
            "--antt" => antt = args.next().unwrap().into(),
            "--keep" => keep = true,
            "--vault" => vault = true,
            o => panic!("unknown arg {o}"),
        }
    }
    let antt = std::fs::canonicalize(&antt).expect("antt");
    let model = std::fs::canonicalize(&model).expect("model dir");
    let ins_so = std::fs::read(&ins).expect("ins.so");
    // Vault: toly has no ELF for the Vault; the A=B column is then a repeat run of A (determinism), not a reference
    if vault { elf = ins.clone(); }
    let elf_so = std::fs::read(&elf).expect("insFull.so");
    let handler = if vault { "vaultH" } else { "insH" };
    let echo_so = std::fs::read(&echo).expect("core_echo.so");
    let lpb = LiteSVM::new().minimum_balance_for_rent_exemption(0) / 128;
    assert_eq!(lpb, LPB, "LiteSVM rent changed");
    println!("# difftest: n={n} seed={seed} lamports_per_byte={lpb}");
    println!("# A = {} (sha256 in the results/logs/difftest.log header), B = {}, coreEcho = {}", ins.display(), elf.display(), echo.display());

    let mut rng = Rng(seed);
    if vault { println!("# Vault mode: A = vault.so vs model perc.Vault.Module (B = repeat of A, no toly ELF for the Vault)"); }
    let vecs: Vec<Vector> = (0..n).map(|i| if vault { gen_vault_any(&mut rng, i) } else { gen(&mut rng, i) }).collect();
    let t0 = std::time::Instant::now();
    let outs: Vec<(Out, Out)> = vecs.iter().map(|v| (run_svm(&ins_so, &echo_so, v), run_svm(&elf_so, &echo_so, v))).collect();
    println!("# LiteSVM: {} runs in {:.1} s", 2 * n, t0.elapsed().as_secs_f64());

    // ---- model: files of `chunk` vectors, `antt nf` in parallel
    let gen_dir = model.join("src/Gen");
    let _ = std::fs::remove_dir_all(&gen_dir);
    std::fs::create_dir_all(&gen_dir).unwrap();
    let midx: Vec<usize> = (0..n).filter(|&i| vecs[i].model_ok()).collect();
    let chunks: Vec<Vec<usize>> = midx.chunks(chunk).map(|c| c.to_vec()).collect();
    let mut libs = String::new();
    for (c, idxs) in chunks.iter().enumerate() {
        let mut s = HEADER.to_string();
        for &i in idxs { model_term(&vecs[i], &outs[i].0, i, lpb, handler, &mut s); }
        writeln!(s, "out : List ℕ\nout = cat {}", list(idxs.iter().map(|i| format!("v{i}")))).unwrap();
        std::fs::write(gen_dir.join(format!("C{c}.antt")), s).unwrap();
        writeln!(libs, "pub mod C{c}").unwrap();
    }
    std::fs::write(model.join("src/Gen.antt"), &libs).unwrap();
    let t1 = std::time::Instant::now();
    let results: Arc<Mutex<BTreeMap<usize, Result<Vec<String>, String>>>> = Arc::new(Mutex::new(BTreeMap::new()));
    let next = Arc::new(Mutex::new(0usize));
    let mut hs = vec![];
    for _ in 0..jobs {
        let (results, next, model, antt, gen_dir) = (results.clone(), next.clone(), model.clone(), antt.clone(), gen_dir.clone());
        let nch = chunks.len();
        hs.push(std::thread::spawn(move || loop {
            let c = { let mut g = next.lock().unwrap(); let c = *g; *g += 1; c };
            if c >= nch { break; }
            let file = gen_dir.join(format!("C{c}.antt"));
            let o = Command::new(&antt).current_dir(&model)
                .args(["nf", "--step-limit", "40000000000", "--memory-limit", "8GiB", file.to_str().unwrap(), "out"])
                .output().expect("antt nf");
            let r = if o.status.success() { Ok(parse_nums(&String::from_utf8_lossy(&o.stdout))) } else {
                Err(format!("{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr)))
            };
            results.lock().unwrap().insert(c, r);
        }));
    }
    for h in hs { h.join().unwrap(); }
    println!("# model: {} vectors in {} files, antt nf in {:.1} s", midx.len(), chunks.len(), t1.elapsed().as_secs_f64());
    let mut mrep: BTreeMap<usize, Vec<String>> = BTreeMap::new();
    let mut model_fail = 0;
    for (c, r) in results.lock().unwrap().iter() {
        match r {
            Ok(nums) => {
                let mut at = 0;
                for &i in &chunks[*c] {
                    let l: usize = nums[at].parse().unwrap();
                    mrep.insert(i, nums[at + 1..at + 1 + l].to_vec());
                    at += 1 + l;
                }
            }
            Err(e) => { model_fail += 1; println!("MODEL-FAIL C{c}: {}", e.chars().take(2000).collect::<String>()); }
        }
    }

    // ---- comparison
    #[derive(Default)]
    struct Cnt { n: usize, am: usize, am_known: usize, am_bad: usize, ab: usize, ab_known: usize, ab_bad: usize, ok: usize, model: usize }
    let mut cnt: BTreeMap<String, Cnt> = BTreeMap::new();
    let mut outcomes: BTreeMap<(String, String), usize> = BTreeMap::new();
    let mut bad_lines = vec![];
    let mut known_lines: BTreeMap<String, usize> = BTreeMap::new();
    let (mut bm_same, mut bm_n) = (0, 0);
    for (i, v) in vecs.iter().enumerate() {
        let (oa, ob) = &outs[i];
        let c = cnt.entry(v.label.clone()).or_default();
        c.n += 1;
        if oa.status == Status::Ok { c.ok += 1; }
        *outcomes.entry((v.label.clone(), status_str(&oa.status))).or_default() += 1;
        let tok22 = v.metas.get(8).map_or(false, |m| m.pubkey == a(TOKEN22)) && matches!(v.op(), Some(1) | Some(2));
        let a_is_120 = oa.status == Status::IxErr(0, InstructionError::Custom(120));
        // A vs B
        let same_state = oa.keys == ob.keys && oa.post.iter().zip(ob.post.iter()).all(|(x, y)| x == y);
        let ab_same = oa.status == ob.status && same_state && oa.logs == ob.logs;
        if ab_same { c.ab += 1; } else if tok22 && a_is_120 {
            c.ab_known += 1;
            *known_lines.entry("A/B: Token-2022 rejected with code 120 (deliberate, toly's ELF accepts it)".into()).or_default() += 1;
        } else {
            c.ab_bad += 1;
            bad_lines.push(format!(
                "DIFF A/B v{i} {} muts={:?}: A={} B={} state_same={} logs_same={}\n  A logs: {:?}\n  B logs: {:?}",
                v.label, v.muts, status_str(&oa.status), status_str(&ob.status), same_state, oa.logs == ob.logs, oa.logs, ob.logs
            ));
        }
        // A vs M
        if v.model_ok() {
            if let Some(m) = mrep.get(&i) {
                c.model += 1;
                let ra = report(oa);
                let rb = report(ob);
                bm_n += 1;
                if rb == *m { bm_same += 1; }
                if ra == *m { c.am += 1; } else if tok22 && a_is_120 {
                    c.am_known += 1;
                    *known_lines.entry("A/M: Token-2022 rejected with code 120 (deliberate, toly's model accepts it)".into()).or_default() += 1;
                } else if rb == ra && v.op() == Some(2) && pool_seeds_bad(v)
                    && matches!(oa.status, Status::IxErr(_, InstructionError::PrivilegeEscalation) | Status::IxErr(_, InstructionError::ProgramFailedToComplete)) {
                    c.am_known += 1;
                    *known_lines.entry(format!("A/M: Withdraw with payout, pool seeds (kind, mkt, cooldown, delay, bump from the pool data) do not give the pool key: the runtime rejects the PDA signature in the CPI ({}); svm.Cpi.invoke in the model does not check signatures; toly's ELF behaves like A", status_str(&oa.status))).or_default() += 1;
                } else if let Some(k) = if vault { vault_known(v, oa) } else { None } {
                    c.am_known += 1;
                    *known_lines.entry(format!("A/M: {k}")).or_default() += 1;
                } else {
                    c.am_bad += 1;
                    bad_lines.push(format!("DIFF A/M v{i} {} muts={:?}: A={:?} M={:?} (B={:?})", v.label, v.muts, ra, m, rb));
                }
            }
        }
    }
    println!("\n# per operation: vectors | ok at A | A=B (+known) / mism. | in model | A=M (+known) / mism.");
    let mut tot = Cnt::default();
    for (l, c) in &cnt {
        println!("{l:5} {:6} | ok {:5} | A=B {:6} (+{}) / {} | M {:6} | A=M {:6} (+{}) / {}", c.n, c.ok, c.ab, c.ab_known, c.ab_bad, c.model, c.am, c.am_known, c.am_bad);
        tot.n += c.n; tot.ok += c.ok; tot.ab += c.ab; tot.ab_known += c.ab_known; tot.ab_bad += c.ab_bad; tot.model += c.model; tot.am += c.am; tot.am_known += c.am_known; tot.am_bad += c.am_bad;
    }
    println!("TOTAL {:6} | ok {:5} | A=B {:6} (+{}) / {} | M {:6} | A=M {:6} (+{}) / {}", tot.n, tot.ok, tot.ab, tot.ab_known, tot.ab_bad, tot.model, tot.am, tot.am_known, tot.am_bad);
    println!("# for reference: toly's ELF vs toly's model agreed on {bm_same} of {bm_n}");
    println!("\n# known differences (explained, not bugs):");
    for (k, n) in &known_lines { println!("  {n:6}  {k}"); }
    println!("\n# outcomes at A (coverage): operation, outcome, count");
    for ((l, s), n) in &outcomes { println!("  {l:5} {s:40} {n}"); }
    println!("\n# mismatches: {}", bad_lines.len());
    for b in &bad_lines { println!("{b}"); }
    if model_fail > 0 { println!("# MODEL ERRORS: {model_fail} files"); }
    if !keep { let _ = std::fs::remove_dir_all(&gen_dir); let _ = std::fs::write(model.join("src/Gen.antt"), ""); }
    let ok = tot.ab_bad == 0 && tot.am_bad == 0 && model_fail == 0;
    println!("\nTOTAL: {} vectors, A/B mismatches {}, A/M mismatches {} (compared with the model {}), {}", n, tot.ab_bad, tot.am_bad, tot.model, if ok { "0 mismatches" } else { "MISMATCHES FOUND" });
    if !ok { std::process::exit(1); }
}
