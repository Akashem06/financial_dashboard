/// Synthetic demo database generator.
/// Produces 18 months of realistic personal finance data:
/// two accounts (chequing + credit card), recurring income/expenses,
/// monthly credit card payments (transfers), and a co-op period.
use anyhow::Result;
use rusqlite::Connection;

pub struct DemoSummary {
    pub months: u32,
    pub chequing_id: i64,
    pub credit_card_id: i64,
    pub chequing_final_balance: i64,
    pub total_transactions: usize,
    pub transfers_detected: usize,
    pub categorized: usize,
}

pub fn generate(conn: &Connection, months: u32) -> Result<DemoSummary> {
    // ── Accounts ─────────────────────────────────────────────────────────────
    let chequing_id = insert_account(conn, "Demo Chequing", "Demo Bank", "chequing", "CAD")?;
    let credit_card_id =
        insert_account(conn, "Demo Credit Card", "Demo Bank", "credit_card", "CAD")?;

    // ── Seed categorization rules ─────────────────────────────────────────────
    seed_rules(conn)?;

    // ── Generate transactions month by month ──────────────────────────────────
    // Start date: fixed for reproducibility.
    // month 0 = 2025-05, month 1 = 2025-06, …
    let base_year = 2025u32;
    let base_month = 5u32; // May

    let mut chequing_running: i64 = 0;
    let mut total_txns = 0usize;

    for m in 0..months {
        let (year, month) = month_offset(base_year, base_month, m);
        let ymd = |day: u32| format!("{year}-{month:02}-{day:02}");

        // Co-op period: months 6–11 (Nov 2025 – Apr 2026)
        let is_coop = (6..12).contains(&m);

        // ── Chequing income ────────────────────────────────────────────────────
        let paycheck = if is_coop { 350000i64 } else { 220000i64 }; // minor (CAD)
        let income_desc = if is_coop {
            "Electronic Funds Transfer DEPOSIT BENEFIT ESSENTIELS/ESSENTIALS"
        } else {
            "Electronic Funds Transfer DEPOSIT Payroll Direct Deposit"
        };
        insert_txn(conn, chequing_id, &ymd(1), paycheck, income_desc)?;
        insert_txn(conn, chequing_id, &ymd(15), paycheck, income_desc)?;
        chequing_running += paycheck * 2;
        total_txns += 2;

        // ── Rent ───────────────────────────────────────────────────────────────
        let rent = -150000i64;
        insert_txn(
            conn,
            chequing_id,
            &ymd(1),
            rent,
            "Internet Banking E-TRANSFER RENT PAYMENT",
        )?;
        chequing_running += rent;
        total_txns += 1;

        // ── Monthly bank fee ───────────────────────────────────────────────────
        let fee = -695i64;
        insert_txn(
            conn,
            chequing_id,
            &ymd(30),
            fee,
            "Branch Transaction SERVICE CHARGE CAPPED MONTHLY FEE$6.95 RECORD-KEEPING N/A",
        )?;
        chequing_running += fee;
        total_txns += 1;

        // ── Credit card charges ────────────────────────────────────────────────
        let grocery1 = -(12000 + (m as i64 * 311) % 4000);
        let grocery2 = -(9500 + (m as i64 * 497) % 3000);
        let rest1 = -(2200 + (m as i64 * 413) % 2800);
        let rest2 = -(1500 + (m as i64 * 271) % 2000);
        let spotify = -1469i64;
        let netflix = -1999i64;

        insert_txn(conn, credit_card_id, &ymd(1), spotify, "SPOTIFY CANADA")?;
        insert_txn(conn, credit_card_id, &ymd(2), netflix, "NETFLIX CANADA")?;
        insert_txn(
            conn,
            credit_card_id,
            &ymd(5),
            grocery1,
            "SOBEYS #0005 HALIFAX, NS",
        )?;
        insert_txn(
            conn,
            credit_card_id,
            &ymd(13),
            grocery2,
            "ZEHRS #0006 HALIFAX, NS",
        )?;
        insert_txn(
            conn,
            credit_card_id,
            &ymd(8),
            rest1,
            "LANZHOU NOODLE HOUSE HALIFAX, NS",
        )?;
        insert_txn(
            conn,
            credit_card_id,
            &ymd(21),
            rest2,
            "TIM HORTONS #0001 HALIFAX, NS",
        )?;
        total_txns += 6;

        // ── Monthly credit card payment (transfer) ─────────────────────────────
        // Payment covers exactly this month's charges → balance zeroed each month.
        let cc_month_total = -(spotify + netflix + grocery1 + grocery2 + rest1 + rest2);
        // Chequing: debit (negative); CC: credit (positive).
        let pay_day = 25u32;
        insert_txn(
            conn,
            chequing_id,
            &ymd(pay_day),
            -cc_month_total,
            "Internet Banking INTERNET TRANSFER TO CARD 4500********0000",
        )?;
        insert_txn(
            conn,
            credit_card_id,
            &ymd(pay_day),
            cc_month_total,
            "PAYMENT THANK YOU/PAIEMEN T MERCI",
        )?;
        chequing_running += -cc_month_total;
        total_txns += 2;
    }

    // ── Categorize + detect transfers ─────────────────────────────────────────
    let stats = crate::classify::run(conn)?;
    let categorized = stats.rules + stats.memory + stats.source_map + stats.learned;
    let transfers_detected = stats.transfers;

    // ── Reconcile snapshot for chequing ───────────────────────────────────────
    // End date = last day of the last generated month.
    let (end_year, end_month) = month_offset(base_year, base_month, months - 1);
    let end_date = format!("{end_year}-{end_month:02}-30");
    conn.execute(
        "INSERT OR REPLACE INTO balance_snapshots(account_id, date, balance_minor, source)
         VALUES (?1, ?2, ?3, 'reported')",
        rusqlite::params![chequing_id, end_date, chequing_running],
    )?;

    Ok(DemoSummary {
        months,
        chequing_id,
        credit_card_id,
        chequing_final_balance: chequing_running,
        total_transactions: total_txns,
        transfers_detected,
        categorized,
    })
}

fn insert_account(
    conn: &Connection,
    name: &str,
    institution: &str,
    kind: &str,
    currency: &str,
) -> Result<i64> {
    conn.execute(
        "INSERT INTO accounts(name,institution,kind,currency) VALUES (?1,?2,?3,?4)",
        rusqlite::params![name, institution, kind, currency],
    )?;
    Ok(conn.last_insert_rowid())
}

fn insert_txn(
    conn: &Connection,
    account_id: i64,
    date: &str,
    amount: i64,
    desc: &str,
) -> Result<()> {
    let fp = crate::pipeline::fingerprint(account_id, date, amount, desc, 0);
    conn.execute(
        "INSERT OR IGNORE INTO transactions
         (account_id, posted_date, amount_minor, currency, description_raw, fingerprint)
         VALUES (?1,?2,?3,'CAD',?4,?5)",
        rusqlite::params![account_id, date, amount, desc, fp],
    )?;
    Ok(())
}

fn seed_rules(conn: &Connection) -> Result<()> {
    let rules: &[(&str, &str, &str, i64, &str)] = &[
        // (field, match_type, pattern, priority, category_name)
        ("description", "contains", "PAYROLL", 10, "Income"),
        (
            "description",
            "contains",
            "BENEFIT ESSENTIELS",
            10,
            "Income",
        ),
        ("description", "contains", "DEPOSIT CANADA", 10, "Income"),
        ("description", "contains", "TAX REFUND", 10, "Income"),
        ("description", "contains", "TPS/GST", 10, "Income"),
        ("description", "contains", "RENT", 20, "Rent"),
        ("description", "contains", "SOBEYS", 10, "Groceries"),
        ("description", "contains", "ZEHRS", 10, "Groceries"),
        ("description", "contains", "LOBLAWS", 10, "Groceries"),
        ("description", "contains", "WAL-MART", 10, "Groceries"),
        ("description", "contains", "DOLLARAMA", 10, "Shopping"),
        ("description", "contains", "SPOTIFY", 10, "Subscriptions"),
        ("description", "contains", "NETFLIX", 10, "Subscriptions"),
        ("description", "contains", "AMAZON", 10, "Shopping"),
        ("description", "contains", "AMZN", 10, "Shopping"),
        ("description", "contains", "TIM HORTONS", 10, "Restaurants"),
        ("description", "contains", "MCDONALD", 10, "Restaurants"),
        ("description", "contains", "SUBWAY", 10, "Restaurants"),
        ("description", "contains", "CHIPOTLE", 10, "Restaurants"),
        ("description", "contains", "BURGER KING", 10, "Restaurants"),
        ("description", "contains", "HARVEYS", 10, "Restaurants"),
        ("description", "contains", "POPEYES", 10, "Restaurants"),
        (
            "description",
            "contains",
            "LANZHOU NOODLE",
            10,
            "Restaurants",
        ),
        ("description", "contains", "PRESTO", 10, "Transport"),
        ("description", "contains", "UBER", 10, "Transport"),
        ("description", "contains", "SERVICE CHARGE", 10, "Fees"),
        ("description", "contains", "PURCHASE INTEREST", 10, "Fees"),
        ("description", "contains", "WESTJET", 10, "Travel"),
    ];

    for (field, match_type, pattern, priority, cat_name) in rules {
        let cat_id: Option<i64> = conn
            .query_row(
                "SELECT id FROM categories WHERE builtin=?1",
                [cat_name],
                |r| r.get(0),
            )
            .ok();
        if let Some(cat_id) = cat_id {
            conn.execute(
                "INSERT OR IGNORE INTO rules(priority,field,match_type,pattern,category_id)
                 VALUES (?1,?2,?3,?4,?5)",
                rusqlite::params![priority, field, match_type, pattern, cat_id],
            )?;
        }
    }
    Ok(())
}

fn month_offset(base_year: u32, base_month: u32, offset: u32) -> (u32, u32) {
    let total = base_month - 1 + offset;
    let year = base_year + total / 12;
    let month = total % 12 + 1;
    (year, month)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db;
    use std::path::Path;

    #[test]
    fn demo_generates_and_reconciles_zero_diff() {
        let conn = db::open(Path::new(":memory:")).unwrap();
        db::migrate(&conn).unwrap();

        let summary = generate(&conn, 18).unwrap();
        assert!(summary.total_transactions > 0);
        assert!(summary.transfers_detected > 0);

        // Computed balance from DB should match the snapshot we stored.
        let computed: i64 = conn
            .query_row(
                "SELECT COALESCE(SUM(amount_minor), 0) FROM transactions
                 WHERE account_id = ?1",
                [summary.chequing_id],
                |r| r.get(0),
            )
            .unwrap();

        let snapshot: i64 = conn
            .query_row(
                "SELECT balance_minor FROM balance_snapshots WHERE account_id=?1 AND source='reported'",
                [summary.chequing_id],
                |r| r.get(0),
            )
            .unwrap();

        assert_eq!(computed, snapshot, "reconcile diff should be zero");
    }

    #[test]
    fn cc_payments_not_counted_as_spending() {
        let conn = db::open(Path::new(":memory:")).unwrap();
        db::migrate(&conn).unwrap();
        generate(&conn, 3).unwrap();

        // All transfer transactions should be excluded from spending queries.
        let spending: i64 = conn
            .query_row(
                "SELECT COALESCE(SUM(amount_minor),0) FROM transactions
                 WHERE amount_minor < 0 AND transfer_group_id IS NULL",
                [],
                |r| r.get(0),
            )
            .unwrap();

        // Spending should only be negative (expenses), never zero (which would
        // mean everything got marked as a transfer).
        assert!(spending < 0, "spending should be negative, got {spending}");

        // All CC payments must have a transfer_group_id.
        let unmatched_payments: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM transactions
                 WHERE description_raw LIKE '%PAYMENT THANK YOU%'
                   AND transfer_group_id IS NULL",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(
            unmatched_payments, 0,
            "all CC payments should be matched as transfers"
        );
    }
}
