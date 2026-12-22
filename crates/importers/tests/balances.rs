/************************************************************************************************
 * @file   balances.rs
 *
 * @brief  End-to-end tests for statement balances, anchoring and source-id dedupe
 *
 * @date   2026-12-18
 * @author Aryan Kashem
 ************************************************************************************************/
//! End-to-end tests for statement balances, anchoring and source-id dedupe

use fin_core::balances::{self, Coverage};
use fin_core::pipeline::{self, Connector};
use fin_core::{classify, db, query};
use importers::plaid::PlaidConnector;
use importers::wise::WiseConnector;
use rusqlite::Connection;
use std::path::Path;

const FIXTURE: &[u8] = include_bytes!("../../../fixtures/wise/statement_eur.json");

/// Fresh ledger with the Wise fixture imported into one EUR account
fn ledger() -> Connection {
    let conn = db::open(Path::new(":memory:")).unwrap();
    db::migrate(&conn).unwrap();
    conn.execute(
        "INSERT INTO accounts(name, institution, kind, currency) VALUES ('Wise EUR','Wise','savings','EUR')",
        [],
    )
    .unwrap();
    pipeline::import_file(&conn, &WiseConnector::new(), 1, "wise.json", FIXTURE).unwrap();
    classify::run(&conn).unwrap();
    conn
}

fn count(conn: &Connection, sql: &str) -> i64 {
    conn.query_row(sql, [], |r| r.get(0)).unwrap()
}

fn wise_ledger(conn: &Connection) -> balances::AccountLedger {
    balances::load_ledger(conn, 1).unwrap().unwrap()
}

#[test]
fn statement_balances_stored_and_rebuilt() {
    let conn = ledger();
    assert_eq!(count(&conn, "SELECT COUNT(*) FROM statement_balances"), 9);
    pipeline::rebuild(&conn, importers::connector_by_id).unwrap();
    assert_eq!(count(&conn, "SELECT COUNT(*) FROM statement_balances"), 9);
}

#[test]
fn ledger_matches_statement_and_rolls_back() {
    let conn = ledger();
    assert!(balances::reconciliation_gaps(&conn).unwrap().is_empty());
    let l = wise_ledger(&conn);
    assert_eq!(l.balance_at("2026-10-15").balance_minor, 57753);
    assert_eq!(l.balance_at("2026-10-10").balance_minor, 60752);
    let before = l.balance_at("2026-09-01");
    assert_eq!(
        (before.balance_minor, before.coverage),
        (0, Coverage::Extrapolated)
    );
}

#[test]
fn net_worth_series_ends_on_end_date() {
    let conn = ledger();
    let pts =
        query::net_worth_series(&conn, "2026-09-15", "2026-10-31", query::Bucket::Month).unwrap();
    let dates: Vec<&str> = pts.iter().map(|p| p.snapshot_date.as_str()).collect();
    assert_eq!(dates, vec!["2026-09-30", "2026-10-31"]);
    assert!(pts[0].partial && !pts[1].partial);
}

#[test]
fn rewritten_description_is_not_a_new_row() {
    let conn = ledger();
    let before = count(&conn, "SELECT COUNT(*) FROM transactions");
    let edited = String::from_utf8(FIXTURE.to_vec()).unwrap().replace(
        "issued by Taqueria Sol MADRID",
        "issued by Taqueria Sol Sl MADRID",
    );
    let r = pipeline::import_file(
        &conn,
        &WiseConnector::new(),
        1,
        "wise2.json",
        edited.as_bytes(),
    )
    .unwrap();
    assert_eq!(r.inserted, 0);
    assert_eq!(count(&conn, "SELECT COUNT(*) FROM transactions"), before);
}

#[test]
fn plaid_credit_balance_is_negative() {
    let batch =
        br#"{"added": [], "next_cursor": "c", "has_more": false, "balance_date": "2026-12-18",
        "accounts": [{"account_id": "x", "type": "credit", "balances": {"current": 412.5}}]}"#;
    let b = PlaidConnector::new().balances(batch).unwrap();
    assert_eq!(b.len(), 1);
    assert_eq!(
        (b[0].date.as_str(), b[0].balance_minor),
        ("2026-12-18", -41250)
    );
}

#[test]
fn plaid_corrections_replace_and_remove() {
    let conn = db::open(Path::new(":memory:")).unwrap();
    db::migrate(&conn).unwrap();
    conn.execute(
        "INSERT INTO accounts(name, institution, kind, currency)
         VALUES ('P', 'Bank', 'chequing', 'CAD')",
        [],
    )
    .unwrap();
    let p = importers::plaid::PlaidConnector::new();
    let txn = |id: &str, amt: f64| {
        serde_json::json!({ "transaction_id": id, "date": "2026-12-01", "amount": amt,
                            "iso_currency_code": "CAD", "name": id })
    };
    let first = serde_json::json!({ "added": [txn("a", 5.0), txn("b", 7.0)], "next_cursor": "1" });
    let fix = serde_json::json!({ "added": [], "modified": [txn("a", 6.5)],
                                  "removed": [{ "transaction_id": "b" }], "next_cursor": "2" });
    let import = |name: &str, v: &serde_json::Value| {
        pipeline::import_file(&conn, &p, 1, name, v.to_string().as_bytes()).unwrap()
    };
    import("1.json", &first);
    conn.execute(
        "INSERT INTO category_overrides(account_id, fingerprint, category_id)
         SELECT 1, fingerprint, (SELECT id FROM categories WHERE name = 'Other')
         FROM transactions WHERE external_id = 'a'",
        [],
    )
    .unwrap();
    import("2.json", &fix);

    let state = || -> (i64, i64, i64) {
        conn.query_row(
            "SELECT COUNT(*), SUM(amount_minor),
                    (SELECT COUNT(*) FROM category_overrides o
                     JOIN transactions t ON t.fingerprint = o.fingerprint)
             FROM transactions",
            [],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .unwrap()
    };
    assert_eq!(state(), (1, -650, 1));
    importers::rebuild(&conn).unwrap();
    assert_eq!(state(), (1, -650, 1));
}
