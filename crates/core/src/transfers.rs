use anyhow::Result;
use rusqlite::Connection;

struct Candidate {
    id: i64,
    account_id: i64,
    posted_date: String,
    amount_minor: i64,
    currency: String,
}

/// Detect transfer pairs: transactions on different accounts with opposite signs,
/// equal absolute amounts, and dates within 3 days of each other.
/// Each matched pair is assigned a shared transfer_group_id and categorized as
/// "Transfer". Existing pairs (transfer_group_id IS NOT NULL) are skipped.
pub fn detect_transfers(conn: &Connection) -> Result<usize> {
    let transfer_cat_id: i64 = conn.query_row(
        "SELECT id FROM categories WHERE builtin='Transfer' LIMIT 1",
        [],
        |r| r.get(0),
    )?;

    let mut stmt = conn.prepare(
        "SELECT id, account_id, posted_date, amount_minor, currency
         FROM transactions
         WHERE transfer_group_id IS NULL
           AND COALESCE(category_source, '') != 'override'
         ORDER BY posted_date ASC, id ASC",
    )?;
    let candidates: Vec<Candidate> = stmt
        .query_map([], |r| {
            Ok(Candidate {
                id: r.get(0)?,
                account_id: r.get(1)?,
                posted_date: r.get(2)?,
                amount_minor: r.get(3)?,
                currency: r.get(4)?,
            })
        })?
        .collect::<rusqlite::Result<_>>()?;

    // Track which IDs have been matched in this pass.
    let mut matched: std::collections::HashSet<i64> = std::collections::HashSet::new();
    let mut pairs: Vec<(i64, i64)> = Vec::new(); // (id_a, id_b)

    for i in 0..candidates.len() {
        let a = &candidates[i];
        if matched.contains(&a.id) {
            continue;
        }
        // Look for a counterpart: different account, opposite sign, same |amount|, ≤3 days apart.
        let mut best: Option<usize> = None;
        #[allow(clippy::needless_range_loop)]
        for j in (i + 1)..candidates.len() {
            let b = &candidates[j];
            if matched.contains(&b.id) {
                continue;
            }
            if b.account_id == a.account_id {
                continue;
            }
            if a.amount_minor + b.amount_minor != 0 || a.currency != b.currency {
                continue;
            }
            if date_diff_days(&a.posted_date, &b.posted_date) > 3 {
                // candidates are sorted by date; once gap > 3 we can stop
                break;
            }
            // Pick the closest-date match.
            best = Some(j);
            break;
        }
        if let Some(j) = best {
            matched.insert(a.id);
            matched.insert(candidates[j].id);
            pairs.push((a.id, candidates[j].id));
        }
    }

    let count = pairs.len() * 2;
    for (id_a, id_b) in pairs {
        // Use min(id_a, id_b) as the group ID — unique, stable, no extra sequence needed.
        let group_id = id_a.min(id_b);
        conn.execute(
            "UPDATE transactions SET transfer_group_id=?1, category_id=?2,
                 category_source='transfer', category_confidence=NULL, suggested_category_id=NULL
             WHERE id IN (?3, ?4)",
            rusqlite::params![group_id, transfer_cat_id, id_a, id_b],
        )?;
    }
    Ok(count)
}

/// Days between two YYYY-MM-DD date strings (absolute value).
fn date_diff_days(a: &str, b: &str) -> i64 {
    let da = parse_date_days(a);
    let db = parse_date_days(b);
    (da - db).abs()
}

/// Convert YYYY-MM-DD to a day count (not epoch-accurate, just for diff).
fn parse_date_days(s: &str) -> i64 {
    if s.len() < 10 {
        return 0;
    }
    let y: i64 = s[..4].parse().unwrap_or(0);
    let m: i64 = s[5..7].parse().unwrap_or(0);
    let d: i64 = s[8..10].parse().unwrap_or(0);
    y * 365 + m * 30 + d
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db;
    use std::path::Path;

    fn setup() -> Connection {
        let conn = db::open(Path::new(":memory:")).unwrap();
        db::migrate(&conn).unwrap();
        for name in ["Chequing", "CreditCard"] {
            conn.execute(
                "INSERT INTO accounts(name,institution,kind,currency) VALUES (?1,'CIBC','chequing','CAD')",
                [name],
            )
            .unwrap();
        }
        conn
    }

    fn insert_txn(conn: &Connection, account_id: i64, date: &str, amount: i64) -> i64 {
        let fp = format!("{account_id}{date}{amount}");
        conn.execute(
            "INSERT INTO transactions(account_id,posted_date,amount_minor,currency,description_raw,fingerprint)
             VALUES (?1,?2,?3,'CAD','desc',?4)",
            rusqlite::params![account_id, date, amount, fp],
        )
        .unwrap();
        conn.last_insert_rowid()
    }

    #[test]
    fn pairs_same_day() {
        let conn = setup();
        let id1 = insert_txn(&conn, 1, "2026-09-10", -197607); // chequing debit
        let id2 = insert_txn(&conn, 2, "2026-09-10", 197607); // cc payment credit
        let n = detect_transfers(&conn).unwrap();
        assert_eq!(n, 2);
        let grp1: Option<i64> = conn
            .query_row(
                "SELECT transfer_group_id FROM transactions WHERE id=?1",
                [id1],
                |r| r.get(0),
            )
            .unwrap();
        let grp2: Option<i64> = conn
            .query_row(
                "SELECT transfer_group_id FROM transactions WHERE id=?1",
                [id2],
                |r| r.get(0),
            )
            .unwrap();
        assert!(grp1.is_some());
        assert_eq!(grp1, grp2);
    }

    #[test]
    fn pairs_within_3_days() {
        let conn = setup();
        insert_txn(&conn, 1, "2026-09-09", -100000);
        insert_txn(&conn, 2, "2026-09-10", 100000);
        let n = detect_transfers(&conn).unwrap();
        assert_eq!(n, 2);
    }

    #[test]
    fn no_pair_beyond_3_days() {
        let conn = setup();
        insert_txn(&conn, 1, "2026-09-01", -100000);
        insert_txn(&conn, 2, "2026-09-05", 100000);
        let n = detect_transfers(&conn).unwrap();
        assert_eq!(n, 0);
    }

    #[test]
    fn same_account_not_paired() {
        let conn = setup();
        insert_txn(&conn, 1, "2026-09-10", -100000);
        insert_txn(&conn, 1, "2026-09-10", 100000);
        let n = detect_transfers(&conn).unwrap();
        assert_eq!(n, 0);
    }

    #[test]
    fn idempotent() {
        let conn = setup();
        insert_txn(&conn, 1, "2026-09-10", -100000);
        insert_txn(&conn, 2, "2026-09-10", 100000);
        detect_transfers(&conn).unwrap();
        let n2 = detect_transfers(&conn).unwrap();
        assert_eq!(n2, 0); // already matched, nothing new
    }
}
