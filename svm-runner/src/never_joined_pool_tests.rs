//! percolator-lean#395, one more case: a pool that nobody ever joined has no share at all, so what lies in the market's
//! insurance stays for ever, and the resolved market cannot be closed. One unit from a stranger is enough, and so is
//! what rounding leaves after ordinary trading.
use super::*;
use crate::new_market::{ix_new_market, Terms};
use crate::world::{elf, size, World, DEPOSIT_INSURANCE, PRICE, RESOLVE, START_WIND_DOWN, U};

/// A market whose insurance key is a pool of the Insurance program. The pool is made, nobody is in it.
fn with_unjoined_pool() -> (World, Address, Address) {
    let mut w = World::new();
    let ins = Address::new_unique();
    w.svm.add_program(ins, &elf("insurance_module.so")).unwrap();
    let key = create_prog_acc_kp(&mut w.svm, &w.core, size("Market"));
    let (mkt, zero) = (key.pubkey(), 0u64.to_le_bytes());
    let pool = Address::find_program_address(&[b"insp", mkt.as_ref(), &zero, &zero], &ins).0;
    let terms = Terms { insurance_auth: pool, ..w.terms() };
    w.send(ix_new_market(w.core, w.dex, mkt, w.mint, w.admin.pubkey(), &terms), &[&key]).unwrap();
    w.markets.push(mkt);
    w.wait(1);
    w.price(mkt, PRICE);
    let init = Instruction {
        program_id: ins,
        data: vec![0; 17],
        accounts: vec![AccountMeta::new(pool, false), AccountMeta::new(w.payer.pubkey(), true),
            AccountMeta::new_readonly(mkt, false), AccountMeta::new_readonly(w.dex, false),
            AccountMeta::new_readonly(w.mint, false), AccountMeta::new_readonly(w.core, false),
            AccountMeta::new_readonly(SYSTEM_PROGRAM_ID, false)],
    };
    w.send(init, &[]).unwrap();
    (w, mkt, pool)
}

/// Closes the resolved market. Only the insurance is not empty.
fn close(w: &mut World, mkt: Address, pool: Address) -> (u64, Result<(), String>) {
    for sum in ["activeLegs", "totalPosPnl", "realizedPool", "buffer", "rewardAccrued"] {
        assert_eq!(w.of_market(mkt, sum), 0, "{sum}");
    }
    let shares = u64::from_le_bytes(w.data(pool)[16..24].try_into().unwrap());
    assert_eq!(shares, 0);
    let left = w.of_market(mkt, "insurance");
    let close = w.close_market_ix(mkt, w.admin.pubkey());
    let closed = w.send(close, &[]).map(|_| ());
    println!("insurance {left}, pool shares {shares}, CloseMarket {closed:?}");
    (left, closed)
}

#[test]
fn a_stranger_keeps_a_market_with_a_never_joined_pool_open() {
    for paid_in in [0, 1] {
        let (mut w, mkt, pool) = with_unjoined_pool();
        if paid_in != 0 {
            w.donate(DEPOSIT_INSURANCE, mkt, paid_in); // anybody may
        }
        w.wait(500);
        w.send(w.market_ix(START_WIND_DOWN, mkt), &[]).unwrap();
        w.send(w.market_ix(RESOLVE, mkt), &[]).unwrap();
        let (left, closed) = close(&mut w, mkt, pool);
        assert_eq!(left, paid_in);
        match closed {
            Ok(()) => assert_eq!(paid_in, 0),
            Err(e) => assert!(paid_in == 1 && e.contains("Custom(119)"), "{e}"),
        }
    }
}

#[test]
fn rounding_keeps_a_market_with_a_never_joined_pool_open() {
    let (mut w, mkt, pool) = with_unjoined_pool();
    let owners: Vec<_> = (0..4).map(|_| w.owner(10_000 * U)).collect();
    w.trade(mkt, &owners[0], &owners[1], 100 * U + 7).unwrap();
    w.trade(mkt, &owners[2], &owners[3], 33 * U + 13).unwrap();
    for i in 0..60 {
        w.wait(2);
        w.price(mkt, if i % 2 == 0 { PRICE + 300_003 } else { PRICE - 299_999 + i });
        w.refresh(owners[i as usize % 4].pfl);
    }
    w.keeper();
    w.wait(500);
    w.send(w.market_ix(START_WIND_DOWN, mkt), &[]).unwrap();
    for o in &owners {
        w.send(w.clear_ix(mkt, o.pfl), &[]).unwrap();
    }
    w.send(w.market_ix(RESOLVE, mkt), &[]).unwrap();
    for o in &owners {
        if w.position(o.pfl, mkt).is_some() {
            w.send(w.claim_ix(mkt, o.pfl), &[]).unwrap();
        }
    }
    let (left, closed) = close(&mut w, mkt, pool);
    assert!(left > 0);
    assert!(closed.unwrap_err().contains("Custom(119)"));
}
