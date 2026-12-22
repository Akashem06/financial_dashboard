/************************************************************************************************
 * @file   csv_generic.rs
 *
 * @brief  End-to-end tests for CSV mappings, import, rebuild and rollback
 *
 * @date   2026-12-19
 * @author Aryan Kashem
 ************************************************************************************************/
//! End-to-end tests for CSV mappings, import, rebuild and rollback

use fin_core::pipeline::import_file;
use fin_core::{balances, db, Currency};
use importers::csv_generic::{delete_profile, inspect, save_profile};
use importers::{rebuild, Registry};
use rusqlite::Connection;
use std::path::Path;

/// Made-up export with debit, credit and running balance columns
const FILE: &[u8] = include_bytes!("../../../fixtures/generic/checking.csv");

fn ledger() -> (Connection, i64) {
    let conn = db::open(Path::new(":memory:")).unwrap();
    db::migrate(&conn).unwrap();
    conn.execute(
        "INSERT INTO accounts(name, institution, kind, currency)
         VALUES ('Any Bank', 'Any', 'chequing', 'CAD')",
        [],
    )
    .unwrap();
    let m = inspect(FILE, Currency::CAD).unwrap().mapping.unwrap();
    let id = save_profile(&conn, "Any Bank", &m).unwrap();
    (conn, id)
}

fn count(c: &Connection, table: &str) -> i64 {
    c.query_row(&format!("SELECT COUNT(*) FROM {table}"), [], |r| r.get(0))
        .unwrap()
}

#[test]
fn golden_rows() {
    let (conn, _) = ledger();
    let reg = Registry::load(&conn).unwrap();
    let c = reg.detect(FILE).unwrap();
    let txns: Vec<_> = c
        .parse(FILE)
        .unwrap()
        .iter()
        .filter_map(|r| c.normalize(r).unwrap())
        .collect();
    insta::assert_debug_snapshot!(txns);
}

#[test]
fn import_rebuild_and_overlap() {
    let (conn, id) = ledger();
    let reg = Registry::load(&conn).unwrap();
    let c = reg.detect(FILE).unwrap();
    assert_eq!(import_file(&conn, c, 1, "a.csv", FILE).unwrap().inserted, 5);
    assert!(balances::reconciliation_gaps(&conn).unwrap().is_empty());

    /* An overlapping export adds nothing for rows we already have */
    let text = String::from_utf8(FILE.to_vec()).unwrap();
    let more = format!("{text}2026-11-09,BOOK SHOP,20.00,,2433.00\n");
    let r = import_file(&conn, c, 1, "b.csv", more.as_bytes()).unwrap();
    assert_eq!((r.inserted, r.skipped_duplicate), (1, 5));

    assert_eq!(rebuild(&conn).unwrap().inserted, 6);
    assert!(delete_profile(&conn, id).is_err());
}

#[test]
fn failed_import_leaves_no_trace() {
    let (conn, _) = ledger();
    let reg = Registry::load(&conn).unwrap();
    let c = reg.detect(FILE).unwrap();
    let mut bad = FILE.to_vec();
    bad.extend_from_slice(b"soon,BROKEN,1.00,,0.00\n");
    assert!(import_file(&conn, c, 1, "bad.csv", &bad).is_err());
    assert_eq!(
        (count(&conn, "raw_imports"), count(&conn, "transactions")),
        (0, 0)
    );
}
