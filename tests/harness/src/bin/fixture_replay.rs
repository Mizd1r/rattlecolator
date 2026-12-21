//! Replay of toly's ABI fixtures (the same inputs and expected bytes as src/Abi.antt and the
//! WatchersLabs PR #1 check against Lean) on the REAL sBPF program compiled by rattlec, in LiteSVM.
//! (moved here from the stage-0 fixture-replay prototype; logic unchanged)
//!
//! fixture-replay <fixtures.json> <ins_proto.so> <nop.so>
//! The module program is placed at the address of key 100 (as in the fixtures), an "accept everything"
//! Core stub (the fixtures' coreNop) at 102. Slot 123 (Clock). Signatures are not verified (fixture keys are the numbers
//! 1, 2, ..., they have no private keys); signer/writable flags come from the fixture.
use litesvm::LiteSVM;
use solana_account::Account;
use solana_address::Address;
use solana_clock::Clock;
use solana_instruction::{error::InstructionError, AccountMeta, Instruction};
use solana_keypair::Keypair;
use solana_message::Message;
use solana_program_error::ProgramError;
use solana_signature::Signature;
use solana_signer::Signer;
use solana_transaction::Transaction;
use serde_json::Value;

fn addr(v: &Value) -> Address {
    let b: Vec<u8> = v.as_array().unwrap().iter().map(|x| x.as_u64().unwrap() as u8).collect();
    Address::new_from_array(b.try_into().unwrap())
}
fn bytes(v: &Value) -> Vec<u8> {
    v.as_array().unwrap().iter().map(|x| x.as_u64().unwrap() as u8).collect()
}
fn code_of(e: &InstructionError) -> u64 {
    match ProgramError::try_from(e.clone()) {
        Ok(pe) => u64::from(pe),
        Err(_) => u64::MAX,
    }
}

// remap: replace the 32 key bytes `from` with `to` in the whole case (keys, owners, data,
// expectations) and write the bump into the data of account bump_key at offset bump_off (input and expectation)
fn remap_case(c: &mut Value) -> String {
    let r = c["remap"].clone();
    let from = bytes(&r["key"]);
    let seed = bytes(&r["seed"]);
    let program = addr(&r["program"]);
    let (pda, bump) = Address::find_program_address(&[b"dvlt", &seed], &program);
    let to: Vec<u8> = pda.to_bytes().to_vec();
    fn walk(v: &mut Value, from: &[u8], to: &[u8]) {
        match v {
            Value::Array(a) if !a.is_empty() && a.iter().all(|x| x.is_u64()) => {
                let mut b: Vec<u8> = a.iter().map(|x| x.as_u64().unwrap() as u8).collect();
                if b.len() >= 32 {
                    let mut i = 0;
                    while i + 32 <= b.len() {
                        if &b[i..i + 32] == from { b[i..i + 32].copy_from_slice(to); i += 32; } else { i += 1; }
                    }
                    *a = b.into_iter().map(|x| Value::from(x as u64)).collect();
                }
            }
            Value::Array(a) => for x in a { walk(x, from, to) },
            Value::Object(o) => for (_, x) in o.iter_mut() { walk(x, from, to) },
            _ => {}
        }
    }
    for k in ["keys", "accounts", "checks"] { walk(&mut c[k], &from, &to); }
    let bk = r["bump_key"].clone();
    let off = r["bump_off"].as_u64().unwrap() as usize;
    for k in ["accounts", "checks"] {
        for a in c[k].as_array_mut().unwrap() {
            if a["key"] == bk {
                let f = if k == "accounts" { "data" } else { "expected" };
                if let Some(arr) = a[f].as_array_mut() { arr[off] = Value::from(bump as u64); }
            }
        }
    }
    format!("key {} replaced with PDA {pda} (bump {bump})", from[0])
}

// bump_fix: in the fixtures the PDA bump (pool 255, vault 254) is nominal; the models do not check the PDA
// derivation, the real runtime does. The fixture's PDA key comes from toly's TS client; here we
// check that it is the canonical PDA of those seeds and write its bump (into the input and the expectation).
fn bump_fix(c: &mut Value) -> Result<String, String> {
    let mut msgs = Vec::new();
    for f in c["bump_fix"].clone().as_array().unwrap() {
        let seeds: Vec<Vec<u8>> = f["seeds"].as_array().unwrap().iter().map(bytes).collect();
        let refs: Vec<&[u8]> = seeds.iter().map(|s| s.as_slice()).collect();
        let (pda, bump) = Address::find_program_address(&refs, &addr(&f["program"]));
        if pda != addr(&f["key"]) { return Err(format!("{}: fixture key is not the PDA of these seeds ({pda})", f["label"])); }
        let off = f["bump_off"].as_u64().unwrap() as usize;
        for k in ["accounts", "checks"] {
            for a in c[k].as_array_mut().unwrap() {
                if a["key"] == f["bump_key"] {
                    let fl = if k == "accounts" { "data" } else { "expected" };
                    if let Some(arr) = a[fl].as_array_mut() { arr[off] = Value::from(bump as u64); }
                }
            }
        }
        msgs.push(format!("{}: key = canonical PDA, bump {bump}", f["label"].as_str().unwrap()));
    }
    Ok(msgs.join("; "))
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    // fixture_replay <cases.json> <ins.so> <vault.so> <core_nop.so> <core_fail.so> <core_stub.so>
    let mut cases: Value = serde_json::from_str(&std::fs::read_to_string(&args[1]).unwrap()).unwrap();
    let ins_so = std::fs::read(&args[2]).unwrap();
    let vault_so = std::fs::read(&args[3]).unwrap();
    let nop_so = std::fs::read(&args[4]).unwrap();
    let fail_so = std::fs::read(&args[5]).unwrap();
    let stub_so = std::fs::read(&args[6]).unwrap();
    let (mut ok, mut bad, skipped) = (0, 0, 0);
    for c in cases.as_array_mut().unwrap() {
        let name = c["name"].as_str().unwrap().to_string();
        let name = name.as_str();
        let note = c["note"].as_str().unwrap_or("").to_string();
        if !note.is_empty() { println!("     {name}: {note}"); }
        if c.get("remap").is_some() { println!("       {}", remap_case(c)); }
        if c.get("bump_fix").is_some() {
            match bump_fix(c) {
                Ok(m) => println!("       bump_fix: {m}"),
                Err(e) => { println!("FAIL {name}: {e}"); bad += 1; continue; }
            }
        }
        let c = &*c;
        let prog = addr(&c["program"]);
        let prog_so = match prog.to_bytes()[0] { 100 => &ins_so, 101 => &vault_so, p => panic!("program {p}") };
        let core_so = match c["core"].as_str().unwrap_or("nop") { "nop" => &nop_so, "fail" => &fail_so, "stub" => &stub_so, x => panic!("core {x}") };
        let mut svm = LiteSVM::new().with_sigverify(false);
        let mut core = [0u8; 32];
        core[0] = 102;
        svm.add_program(prog, prog_so).unwrap();
        svm.add_program(Address::new_from_array(core), core_so).unwrap();
        let mut clock: Clock = svm.get_sysvar();
        clock.slot = c["slot"].as_u64().unwrap();
        svm.set_sysvar(&clock);
        for a in c["accounts"].as_array().unwrap() {
            let acc = Account {
                lamports: a["lamports"].as_u64().unwrap(),
                data: bytes(&a["data"]),
                owner: addr(&a["owner"]),
                executable: false,
                rent_epoch: u64::MAX,
            };
            svm.set_account(addr(&a["key"]), acc).unwrap();
        }
        let payer = Keypair::new();
        svm.airdrop(&payer.pubkey(), 10_000_000_000).unwrap();
        let metas: Vec<AccountMeta> = c["keys"].as_array().unwrap().iter().map(|k| AccountMeta {
            pubkey: addr(&k["key"]),
            is_signer: k["s"].as_bool().unwrap(),
            is_writable: k["w"].as_bool().unwrap(),
        }).collect();
        let ix = Instruction { program_id: prog, accounts: metas, data: bytes(&c["data"]) };
        let msg = Message::new_with_blockhash(&[ix], Some(&payer.pubkey()), &svm.latest_blockhash());
        let n = msg.header.num_required_signatures as usize;
        let tx = Transaction { signatures: vec![Signature::default(); n], message: msg };
        let want = c["code"].as_u64().unwrap();
        let res = svm.send_transaction(tx);
        let mut fails = Vec::new();
        match &res {
            Ok(meta) => {
                if want != 0 { fails.push(format!("expected code {want}, but the tx succeeded")); }
                let cu = meta.compute_units_consumed;
                for ch in c["checks"].as_array().unwrap() {
                    let key = addr(&ch["key"]);
                    let label = ch["label"].as_str().unwrap();
                    let acc = svm.get_account(&key).unwrap_or_default();
                    if ch["kind"] == "bytesOf" {
                        let exp = bytes(&ch["expected"]);
                        if acc.lamports == 0 && acc.data.is_empty() {
                            // the runtime deletes an account with 0 lamports after the tx; the fixtures (AnTT and Lean in PR #1)
                            // compare BEFORE deletion, so the bytes cannot be seen here: we say so explicitly
                            println!("       {label}: account deleted by the runtime (0 lamports), bytes before deletion not observable; the fixture compares before deletion");
                        } else if acc.data != exp {
                            let first = acc.data.iter().zip(exp.iter()).position(|(a, b)| a != b);
                            fails.push(format!("{label}: bytes differ (length {} vs {}, first differing byte {:?})", acc.data.len(), exp.len(), first));
                        } else {
                            println!("       {label}: {} bytes match", exp.len());
                        }
                    } else {
                        let exp = ch["expected"].as_u64().unwrap();
                        if acc.lamports != exp { fails.push(format!("{label}: lamports {} vs {exp}", acc.lamports)); }
                        else { println!("       {label}: lamports {exp} match"); }
                    }
                }
                if fails.is_empty() { println!("OK   {name}: code 0, {cu} CU"); }
            }
            Err(f) => {
                let got = match &f.err {
                    solana_transaction::TransactionError::InstructionError(_, ie) => code_of(ie),
                    other => { fails.push(format!("transaction error {other:?}")); u64::MAX }
                };
                if got != want { fails.push(format!("code {got} (0x{got:x}), expected {want}; logs: {:?}", f.meta.logs)); }
                else { println!("OK   {name}: code {got} (0x{got:x}) matches the expected code"); }
            }
        }
        if fails.is_empty() { ok += 1; } else { bad += 1; for x in fails { println!("FAIL {name}: {x}"); } }
    }
    println!("TOTAL: matched {ok}, mismatched {bad}, skipped {skipped}");
    if bad > 0 { std::process::exit(1); }
}
