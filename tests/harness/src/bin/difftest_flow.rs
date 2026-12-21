//! Дифф-тест сценариями (этап 1.3, вторая половина): случайные цепочки операций страхового модуля
//! с НАСТОЯЩЕЙ Core-заглушкой (app/build/core_stub.so) и SPL Token, в двух LiteSVM:
//!   A  наша rattlec-программа (app/build/ins.so);
//!   B  сертифицированный ELF toly (research/proto/toly/insFull.so).
//! Обе получают одни и те же транзакции в одном порядке; после КАЖДОГО шага сравниваются исход,
//! логи (события sol_log_64_, без строк CU) и полные байты всех аккаунтов мира (пулы, квитанции,
//! рынок, Dex, хранилище, токен-аккаунты, лампорты пользователей).
//! Модель toly здесь не участвует: Core в ней параметр, а модели Core-заглушки нет
//! (одиночные векторы против модели: difftest.rs).
//!
//! difftest_flow --flows F --steps S --seed X --ins ins.so --elf insFull.so --core core_stub.so
use litesvm::LiteSVM;
use solana_account::Account;
use solana_address::Address;
use solana_clock::Clock;
use solana_instruction::{AccountMeta, Instruction};
use solana_message::Message;
use solana_signature::Signature;
use solana_transaction::{Transaction, TransactionError};
use std::collections::BTreeMap;

const TOKEN: [u8; 32] = [
    0x06, 0xdd, 0xf6, 0xe1, 0xd7, 0x65, 0xa1, 0x93, 0xd9, 0xcb, 0xe1, 0x46, 0xce, 0xeb, 0x79, 0xac, 0x1c, 0xb4, 0x85,
    0xed, 0x5f, 0x5b, 0x37, 0x91, 0x3a, 0x8c, 0xf5, 0x85, 0x7e, 0xff, 0x00, 0xa9,
];
const INS: [u8; 32] = [0x17; 32];
const CORE: [u8; 32] = [0x29; 32];
const FEE: [u8; 32] = [0x3b; 32];
const POOL_RENT: u64 = 2_060_160;

fn a(b: [u8; 32]) -> Address { Address::new_from_array(b) }
fn tok() -> Address { a(TOKEN) }
fn sys() -> Address { Address::default() }
fn w(k: Address) -> AccountMeta { AccountMeta::new(k, false) }
fn ws(k: Address) -> AccountMeta { AccountMeta::new(k, true) }
fn r(k: Address) -> AccountMeta { AccountMeta::new_readonly(k, false) }
fn rs(k: Address) -> AccountMeta { AccountMeta::new_readonly(k, true) }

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
}

fn rd64(d: &[u8], o: usize) -> u64 { if d.len() >= o + 8 { u64::from_le_bytes(d[o..o + 8].try_into().unwrap()) } else { 0 } }

fn mint_data(auth: &Address) -> Vec<u8> {
    let mut d = vec![0u8; 82];
    d[0..4].copy_from_slice(&1u32.to_le_bytes());
    d[4..36].copy_from_slice(auth.as_ref());
    d[36..44].copy_from_slice(&u64::MAX.to_le_bytes());
    d[44] = 6;
    d[45] = 1;
    d
}
fn tok_acc(mint: &Address, owner: &Address, amount: u64) -> Vec<u8> {
    let mut d = vec![0u8; 165];
    d[0..32].copy_from_slice(mint.as_ref());
    d[32..64].copy_from_slice(owner.as_ref());
    d[64..72].copy_from_slice(&amount.to_le_bytes());
    d[108] = 1;
    d
}

struct Pair { a: LiteSVM, b: LiteSVM }
impl Pair {
    fn each(&mut self, f: impl Fn(&mut LiteSVM)) { f(&mut self.a); f(&mut self.b); }
    fn put(&mut self, k: Address, owner: Address, data: Vec<u8>, lamports: u64) {
        let acc = Account { lamports, data, owner, executable: false, rent_epoch: u64::MAX };
        self.a.set_account(k, acc.clone()).unwrap();
        self.b.set_account(k, acc).unwrap();
    }
    fn slot(&mut self, s: u64) {
        self.each(|svm| { let mut c: Clock = svm.get_sysvar(); c.slot = s; svm.set_sysvar(&c); });
    }
}

#[derive(Debug, PartialEq, Clone)]
struct StepRes { status: String, logs: Vec<String> }

fn send(svm: &mut LiteSVM, ix: &Instruction) -> StepRes {
    let msg = Message::new_with_blockhash(&[ix.clone()], Some(&a(FEE)), &svm.latest_blockhash());
    let n = msg.header.num_required_signatures as usize;
    let tx = Transaction { signatures: vec![Signature::default(); n], message: msg };
    let (status, logs) = match svm.send_transaction(tx) {
        Ok(m) => ("ok".to_string(), m.logs),
        Err(f) => (
            match &f.err {
                TransactionError::InstructionError(_, e) => format!("{e:?}"),
                e => format!("{e:?}"),
            },
            f.meta.logs,
        ),
    };
    StepRes { status, logs: logs.into_iter().filter(|l| !l.contains(" consumed ")).collect() }
}

fn main() {
    let mut args = std::env::args().skip(1);
    let (mut flows, mut steps, mut seed) = (100usize, 30usize, 1u64);
    let (mut ins, mut elf, mut core) = (String::new(), String::new(), String::new());
    while let Some(x) = args.next() {
        match x.as_str() {
            "--flows" => flows = args.next().unwrap().parse().unwrap(),
            "--steps" => steps = args.next().unwrap().parse().unwrap(),
            "--seed" => seed = args.next().unwrap().parse().unwrap(),
            "--ins" => ins = args.next().unwrap(),
            "--elf" => elf = args.next().unwrap(),
            "--core" => core = args.next().unwrap(),
            o => panic!("unknown arg {o}"),
        }
    }
    let ins_so = std::fs::read(&ins).unwrap();
    let elf_so = std::fs::read(&elf).unwrap();
    let core_so = std::fs::read(&core).unwrap();
    println!("# difftest_flow: flows={flows} steps={steps} seed={seed}; A={ins} B={elf} Core={core}");
    let mut rng = Rng(seed);
    let (mut total, mut same, mut known, mut bad) = (0usize, 0usize, 0usize, 0usize);
    let mut outcomes: BTreeMap<(String, String), usize> = BTreeMap::new();
    let mut bad_lines: Vec<String> = vec![];
    for f in 0..flows {
        let mk = |so: &[u8]| {
            let mut svm = LiteSVM::new().with_sigverify(false);
            svm.add_program(a(INS), so).unwrap();
            svm.add_program(a(CORE), &core_so).unwrap();
            svm.airdrop(&a(FEE), 1_000_000_000_000).unwrap();
            svm
        };
        let mut p = Pair { a: mk(&ins_so), b: mk(&elf_so) };
        let mut slot = rng.range(1_000_000, 10_000_000);
        p.slot(slot);
        // мир: рынок Core-заглушки, два пула (страховой и буферный), 3 пользователя
        let payer = rng.key();
        let (dex, mkt, mint) = (rng.key(), rng.key(), rng.key());
        let cooldown = [0, 0, rng.range(1, 50), rng.range(1, 2000)][rng.below(4) as usize];
        let delay = [0, rng.range(1, 50), rng.range(1, 3000)][rng.below(3) as usize];
        let tag = |k: u8| -> &'static [u8] { if k == 0 { b"ins_pool" } else { b"buf_pool" } };
        let pda = |k: u8| {
            let (c, d) = (cooldown.to_le_bytes(), delay.to_le_bytes());
            if delay == 0 { Address::find_program_address(&[tag(k), mkt.as_ref(), &c], &a(INS)) } else { Address::find_program_address(&[tag(k), mkt.as_ref(), &c, &d], &a(INS)) }
        };
        let pools = [pda(0), pda(1)];
        let (vault, _) = Address::find_program_address(&[b"dvlt", dex.as_ref()], &a(CORE));
        p.put(payer, sys(), vec![], 100_000_000_000);
        p.put(dex, a(CORE), vec![0u8; 136], 10_000_000);
        p.put(mkt, a(CORE), vec![0u8; 464], 10_000_000);
        p.put(mint, tok(), mint_data(&payer), 10_000_000);
        let mid = rng.next();
        let bps: u16 = [0u16, 500, 5000, 10000, rng.below(10001) as u16][rng.below(5) as usize];
        let mut d = vec![0u8];
        d.extend_from_slice(&mid.to_le_bytes());
        d.extend_from_slice(&bps.to_le_bytes());
        let init_mkt = Instruction {
            program_id: a(CORE),
            accounts: vec![ws(payer), w(dex), w(mkt), r(mint), w(vault), r(sys()), r(tok()), r(pools[0].0), r(pools[1].0)],
            data: d,
        };
        let ra = send(&mut p.a, &init_mkt);
        let rb = send(&mut p.b, &init_mkt);
        assert_eq!(ra.status, "ok", "StubInitMarket: {:?}", ra.logs);
        assert_eq!(rb.status, "ok");
        let users: Vec<(Address, Address)> = (0..3).map(|_| (rng.key(), rng.key())).collect();
        for (u, ut) in &users {
            p.put(*u, sys(), vec![], 10_000_000_000);
            let bal = [1_000_000, 1_000_000_000, 1_000_000_000_000, u64::MAX / 4][rng.below(4) as usize];
            p.put(*ut, tok(), tok_acc(&mint, u, bal), 2_039_280);
        }
        // квитанции: (пул, пользователь) заранее созданы клиентом (владелец ins, 136 нулей), как в Lean
        let mut receipts: BTreeMap<(usize, usize), Address> = BTreeMap::new();
        for k in 0..2 {
            for ui in 0..3 {
                let rk = rng.key();
                p.put(rk, a(INS), vec![0u8; 136], 1_837_440);
                receipts.insert((k, ui), rk);
            }
        }
        let mut world: Vec<Address> = vec![payer, dex, mkt, vault, pools[0].0, pools[1].0];
        for (u, ut) in &users { world.push(*u); world.push(*ut); }
        world.extend(receipts.values());

        let mut inited = [false, false];
        for s in 0..steps {
            let choice0 = rng.below(100);
            let (mut k, mut ui) = (rng.below(2) as usize, rng.below(3) as usize);
            if (31..=83).contains(&choice0) && rng.chance(0.85) {
                // операции над квитанцией: чаще брать уже живую (после депозита), для вывода с очередью
                // ещё и с запросом
                let live: Vec<(usize, usize)> = receipts.iter().filter(|(_, rk)| {
                    let d = p.a.get_account(rk).map(|x| x.data).unwrap_or_default();
                    rd64(&d, 0) & 0xffff_ffff == 0x52534E49 && (!(46..=70).contains(&choice0) || delay == 0 || rd64(&d, 88) > 0 || rng.chance(0.2))
                        && (!(78..=83).contains(&choice0) || rd64(&d, 8) == 0 || rng.chance(0.2))
                }).map(|(kk, _)| *kk).collect();
                if !live.is_empty() { let c = live[rng.below(live.len() as u64) as usize]; k = c.0; ui = c.1; }
            }
            let (u, ut) = users[ui];
            let rk = receipts[&(k, ui)];
            let pool = pools[k].0;
            let rec_data = p.a.get_account(&rk).map(|x| x.data).unwrap_or_default();
            let shares = rd64(&rec_data, 8);
            let pending = rd64(&rec_data, 88);
            if (46..=70).contains(&choice0) && rng.chance(0.6) {
                // дождаться разблокировки очереди и конца cooldown
                let unlock = rd64(&rec_data, 96);
                let ready = rd64(&rec_data, 80).saturating_add(cooldown);
                let target = unlock.max(ready);
                if target > slot && target < slot + 1_000_000 { slot = target; p.slot(slot); }
            }
            let bal = p.a.get_account(&ut).map(|x| rd64(&x.data, 64)).unwrap_or(0);
            let pool_ix = |op: u8, amount: u64, extra: Option<u64>, rsign: bool| {
                let mut data = vec![op];
                data.extend_from_slice(&amount.to_le_bytes());
                if let Some(x) = extra { data.extend_from_slice(&x.to_le_bytes()); }
                Instruction {
                    program_id: a(INS),
                    accounts: vec![w(pool), if rsign { ws(rk) } else { w(rk) }, rs(u), w(dex), w(mkt), w(ut), r(mint), w(vault), r(tok()), r(a(CORE))],
                    data,
                }
            };
            let choice = if !inited[k] && rng.chance(0.8) { 0 } else { choice0 };
            let (label, ix) = match choice {
                0 => {
                    let (pk, bump) = pools[k];
                    let mut data = vec![0u8, if rng.chance(0.95) { bump } else { rng.next() as u8 }];
                    data.extend_from_slice(&cooldown.to_le_bytes());
                    data.extend_from_slice(&(POOL_RENT + rng.below(2) * rng.below(1_000_000)).to_le_bytes());
                    data.extend_from_slice(&delay.to_le_bytes());
                    data.push(k as u8);
                    ("init", Instruction { program_id: a(INS), accounts: vec![w(pk), ws(payer), r(mkt), r(dex), r(mint), r(a(CORE)), r(sys())], data })
                }
                1..=30 => {
                    let amt = match rng.below(8) { 0 => rng.range(1, 2000), 1 => rng.range(1000, 1_000_000), 2..=4 => rng.range(1_000_000, 1_000_000_000), 5 | 6 => rng.range(1, bal.max(1)), _ => rng.next() };
                    let extra = if rng.chance(0.2) { Some(rng.below(amt.max(1))) } else { None };
                    ("deposit", pool_ix(1, amt, extra, rd64(&rec_data, 0) == 0 || rng.chance(0.3)))
                }
                31..=45 => {
                    let req = if shares > 0 && rng.chance(0.3) { shares } else if shares > 0 && rng.chance(0.8) { rng.range(1, shares) } else { rng.below(shares + 10) };
                    let mut data = vec![4u8];
                    data.extend_from_slice(&req.to_le_bytes());
                    ("request", Instruction { program_id: a(INS), accounts: vec![r(pool), w(rk), rs(u), r(mkt)], data })
                }
                46..=70 => {
                    let lim = if pending > 0 { pending.min(shares) } else { shares };
                    let burn = if lim > 0 && rng.chance(0.3) { lim } else if lim > 0 && rng.chance(0.8) { rng.range(1, lim) } else { rng.below(shares + 10) };
                    let extra = if rng.chance(0.2) { Some(rng.below(1_000_000)) } else { None };
                    ("withdraw", pool_ix(2, burn, extra, false))
                }
                71..=77 => ("cancel", Instruction { program_id: a(INS), accounts: vec![w(rk), rs(u)], data: vec![5] }),
                78..=83 => ("close", Instruction { program_id: a(INS), accounts: vec![w(rk), ws(u)], data: vec![3] }),
                84..=91 => {
                    // пополнение страхового (op 8) или буферного (op 24) фонда напрямую через Core: меняет NAV
                    let op = if rng.chance(0.5) { 8u8 } else { 24 };
                    let mut data = vec![op];
                    data.extend_from_slice(&rng.range(1, 1_000_000_000).to_le_bytes());
                    ("core-topup", Instruction { program_id: a(CORE), accounts: vec![w(dex), w(mkt), rs(u), w(ut), r(mint), w(vault), r(tok())], data })
                }
                _ => {
                    slot += match rng.below(3) { 0 => rng.range(1, 20), 1 => rng.range(1, delay.max(cooldown) + 10), _ => rng.range(1000, 100_000) };
                    p.slot(slot);
                    continue;
                }
            };
            let ra = send(&mut p.a, &ix);
            let rb = send(&mut p.b, &ix);
            if label == "init" && ra.status == "ok" { inited[k] = true; }
            total += 1;
            *outcomes.entry((label.to_string(), ra.status.clone())).or_default() += 1;
            let mut diffs = vec![];
            if ra.status != rb.status { diffs.push(format!("исход A={} B={}", ra.status, rb.status)); }
            if ra.logs != rb.logs { diffs.push(format!("логи A={:?} B={:?}", ra.logs, rb.logs)); }
            for key in &world {
                let (xa, xb) = (p.a.get_account(key), p.b.get_account(key));
                if xa != xb { diffs.push(format!("аккаунт {key}: A={:?} B={:?}", xa.map(|x| (x.lamports, x.data.len())), xb.map(|x| (x.lamports, x.data.len())))); }
            }
            if diffs.is_empty() {
                same += 1;
            } else if ra.status == "Custom(120)" {
                known += 1; // Token-2022 в сценариях не используется; оставлено на всякий случай
            } else {
                bad += 1;
                bad_lines.push(format!("DIFF flow {f} step {s} {label} (pool kind {k}, user {ui}): {}", diffs.join("; ")));
                break; // миры разошлись: дальше сравнивать этот сценарий бессмысленно
            }
        }
    }
    println!("\n# исходы у A (покрытие): шаг, исход, число");
    for ((l, s), n) in &outcomes { println!("  {l:11} {s:40} {n}"); }
    println!("\n# расхождения: {}", bad_lines.len());
    for b in &bad_lines { println!("{b}"); }
    println!("\nИТОГ: {flows} сценариев, {total} шагов, совпало {same}, известных {known}, расхождений {bad}");
    if bad > 0 { std::process::exit(1); }
}
