/************************************************************************************************
 * @file   categorize.rs
 *
 * @brief  End-to-end tests for the categorize pass on the Wise fixture
 *
 * @date   2026-12-18
 * @author Aryan Kashem
 ************************************************************************************************/
//! End-to-end tests for the categorize pass on the Wise fixture

use fin_core::{classify, db, pipeline, query};
use importers::wise::WiseConnector;
use rusqlite::Connection;
use std::path::Path;

/// Fresh ledger with the Wise fixture imported into one EUR account
fn ledger() -> Connection {
    let conn = db::open(Path::new(":memory:")).unwrap();
    db::migrate(&conn).unwrap();
    conn.execute(
        "INSERT INTO accounts(name, institution, kind, currency) VALUES ('Wise EUR','Wise','savings','EUR')",
        [],
    )
    .unwrap();
    let bytes = include_bytes!("../../../fixtures/wise/statement_eur.json");
    pipeline::import_file(&conn, &WiseConnector::new(), 1, "wise.json", bytes).unwrap();
    classify::run(&conn).unwrap();
    conn
}

/// (category, source) for the first row whose description contains `needle` and has `sign`
fn category_of(
    conn: &Connection,
    needle: &str,
    positive: bool,
) -> (Option<String>, Option<String>) {
    let op = if positive { ">" } else { "<" };
    conn.query_row(
        &format!(
            "SELECT c.name, t.category_source FROM transactions t
             LEFT JOIN categories c ON c.id = t.category_id
             WHERE t.description_raw LIKE '%' || ?1 || '%' AND t.amount_minor {op} 0
             ORDER BY t.posted_date LIMIT 1"
        ),
        [needle],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )
    .unwrap()
}

fn txn_id(conn: &Connection, needle: &str) -> i64 {
    conn.query_row(
        "SELECT id FROM transactions WHERE description_raw LIKE '%' || ?1 || '%' ORDER BY posted_date LIMIT 1",
        [needle],
        |r| r.get(0),
    )
    .unwrap()
}

fn s(x: &str) -> Option<String> {
    Some(x.to_owned())
}

#[test]
fn mcc_and_type_map_without_rules() {
    let conn = ledger();
    assert_eq!(
        category_of(&conn, "Mercado Norte", false),
        (s("Groceries"), s("source_map"))
    );
    assert_eq!(
        category_of(&conn, "Taqueria Sol", false),
        (s("Restaurants"), s("source_map"))
    );
    assert_eq!(
        category_of(&conn, "Metro Ciudad", false),
        (s("Transport"), s("source_map"))
    );
    assert_eq!(
        category_of(&conn, "Converted", true),
        (s("Transfer"), s("source_map"))
    );
    assert_eq!(category_of(&conn, "Bazar Plaza", false).0, None);
}

#[test]
fn refund_inherits_purchase_and_is_not_income() {
    let conn = ledger();
    assert_eq!(
        category_of(&conn, "Metro Ciudad", true),
        (s("Transport"), s("refund"))
    );
    let linked: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM transactions WHERE refund_of_id IS NOT NULL",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(linked, 1);
    let income = query::income_trend(&conn, "2026-10-01", "2026-10-31").unwrap();
    assert!(
        income.is_empty(),
        "refund or conversion counted as income: {} rows",
        income.len()
    );
}

#[test]
fn review_queue_groups_by_merchant() {
    let conn = ledger();
    let queue = classify::review_queue(&conn).unwrap();
    let bazar = queue
        .iter()
        .find(|g| g.merchant_key == "bazar plaza")
        .unwrap();
    assert_eq!(bazar.tx_count, 2);
    assert_eq!(bazar.txn_ids.len(), 2);
}

#[test]
fn one_label_teaches_the_merchant() {
    let conn = ledger();
    query::set_transaction_category(&conn, txn_id(&conn, "Bazar Plaza"), Some("Shopping")).unwrap();
    let rows: Vec<(String, String)> = conn
        .prepare(
            "SELECT c.name, t.category_source FROM transactions t JOIN categories c ON c.id = t.category_id
             WHERE t.merchant_key = 'bazar plaza' ORDER BY t.posted_date",
        )
        .unwrap()
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
        .unwrap()
        .collect::<rusqlite::Result<_>>()
        .unwrap();
    assert_eq!(
        rows,
        vec![
            ("Shopping".into(), "override".into()),
            ("Shopping".into(), "memory".into())
        ]
    );
}

#[test]
fn hand_labels_survive_rebuild() {
    let conn = ledger();
    query::set_transaction_category(&conn, txn_id(&conn, "Gym Example"), Some("Health")).unwrap();
    pipeline::rebuild(&conn, importers::connector_by_id).unwrap();
    classify::run(&conn).unwrap();
    assert_eq!(
        category_of(&conn, "Gym Example", false),
        (s("Health"), s("override"))
    );
}

#[test]
fn label_merchant_and_clear() {
    let conn = ledger();
    assert_eq!(
        classify::label_merchant(&conn, "bazar plaza", "Shopping").unwrap(),
        2
    );
    assert!(classify::review_queue(&conn)
        .unwrap()
        .iter()
        .all(|g| g.merchant_key != "bazar plaza"));

    /* Clearing one label leaves the other, memory brings the cleared row back */
    query::set_transaction_category(&conn, txn_id(&conn, "Bazar Plaza"), None).unwrap();
    assert_eq!(
        category_of(&conn, "Bazar Plaza", false),
        (s("Shopping"), s("memory"))
    );
}

#[test]
fn run_is_idempotent() {
    let conn = ledger();
    let snapshot = |c: &Connection| -> Vec<(i64, Option<i64>, Option<String>)> {
        c.prepare("SELECT id, category_id, category_source FROM transactions ORDER BY id")
            .unwrap()
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
            .unwrap()
            .collect::<rusqlite::Result<_>>()
            .unwrap()
    };
    let before = snapshot(&conn);
    classify::run(&conn).unwrap();
    assert_eq!(snapshot(&conn), before);
}
