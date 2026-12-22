use anyhow::{anyhow, Result};
use regex::Regex;
use rusqlite::Connection;

struct Rule {
    id: i64,
    #[allow(dead_code)]
    priority: i64,
    field: String,
    match_type: String,
    pattern: String,
    category_id: i64,
}

struct Txn {
    id: i64,
    description_raw: String,
    merchant: Option<String>,
}

pub fn apply_rules(conn: &Connection) -> Result<usize> {
    let mut rule_stmt = conn.prepare(
        "SELECT id, priority, field, match_type, pattern, category_id
         FROM rules WHERE enabled = 1
         ORDER BY priority DESC, id ASC",
    )?;
    let rules: Vec<Rule> = rule_stmt
        .query_map([], |r| {
            Ok(Rule {
                id: r.get(0)?,
                priority: r.get(1)?,
                field: r.get(2)?,
                match_type: r.get(3)?,
                pattern: r.get(4)?,
                category_id: r.get(5)?,
            })
        })?
        .collect::<rusqlite::Result<_>>()?;

    if rules.is_empty() {
        return Ok(0);
    }

    let mut txn_stmt = conn.prepare(
        "SELECT id, description_raw, merchant FROM transactions WHERE category_id IS NULL",
    )?;
    let txns: Vec<Txn> = txn_stmt
        .query_map([], |r| {
            Ok(Txn {
                id: r.get(0)?,
                description_raw: r.get(1)?,
                merchant: r.get(2)?,
            })
        })?
        .collect::<rusqlite::Result<_>>()?;

    let mut count = 0usize;
    for txn in &txns {
        for rule in &rules {
            let haystack = match rule.field.as_str() {
                "description" => &txn.description_raw,
                "merchant" => txn.merchant.as_deref().unwrap_or(""),
                _ => continue,
            };
            if rule_matches(&rule.match_type, &rule.pattern, haystack)? {
                conn.execute(
                    "UPDATE transactions SET category_id=?1, category_rule_id=?2,
                         category_source='rule' WHERE id=?3",
                    rusqlite::params![rule.category_id, rule.id, txn.id],
                )?;
                count += 1;
                break; // first matching rule wins
            }
        }
    }
    Ok(count)
}

fn rule_matches(match_type: &str, pattern: &str, haystack: &str) -> Result<bool> {
    match match_type {
        "contains" => Ok(haystack.to_lowercase().contains(&pattern.to_lowercase())),
        "exact" => Ok(haystack.eq_ignore_ascii_case(pattern)),
        "regex" => {
            let re =
                Regex::new(pattern).map_err(|e| anyhow!("invalid regex {:?}: {}", pattern, e))?;
            Ok(re.is_match(haystack))
        }
        other => Err(anyhow!("unknown match_type {:?}", other)),
    }
}

/// Test a description string against all enabled rules, returning the first match.
pub fn test_rules(conn: &Connection, description: &str) -> Result<Option<(String, String)>> {
    let mut stmt = conn.prepare(
        "SELECT r.field, r.match_type, r.pattern, c.name
         FROM rules r JOIN categories c ON c.id = r.category_id
         WHERE r.enabled = 1
         ORDER BY r.priority DESC, r.id ASC",
    )?;
    let rows: Vec<(String, String, String, String)> = stmt
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))?
        .collect::<rusqlite::Result<_>>()?;

    for (field, match_type, pattern, cat_name) in rows {
        let haystack = match field.as_str() {
            "description" => description,
            _ => continue,
        };
        if rule_matches(&match_type, &pattern, haystack)? {
            return Ok(Some((pattern, cat_name)));
        }
    }
    Ok(None)
}

/// Seed default rules for well-known merchants and bank phrases. Personal payees (landlords,
/// family, employers) belong in the user's own rules, never here.
/// Uses INSERT OR IGNORE so it's safe to call multiple times.
/// Returns the number of new rules inserted.
pub fn seed_default_rules(conn: &Connection) -> Result<usize> {
    // (field, match_type, pattern, priority, category)
    // Priority guide:
    //   30 = transfer overrides (must win over everything)
    //   20 = high-confidence known merchants/institutions
    //   10 = standard merchant rules
    //    5 = catch-all / low-confidence fallbacks
    let rules: &[(&str, &str, &str, i64, &str)] = &[
        // ── Transfers (highest priority — Wise conversions, cross-border, CC payments) ──
        ("description", "contains", "Converted", 30, "Transfer"),
        (
            "description",
            "contains",
            "INTERNET CROSSBORDER TR",
            30,
            "Transfer",
        ),
        (
            "description",
            "contains",
            "TRANSFER TO CIBC CANADA",
            30,
            "Transfer",
        ),
        (
            "description",
            "contains",
            "TRANSFER FROM CIBC CANADA",
            30,
            "Transfer",
        ),
        (
            "description",
            "contains",
            "INTERNET TRANSFER TO CARD",
            30,
            "Transfer",
        ),
        (
            "description",
            "contains",
            "PAYMENT THANK YOU",
            30,
            "Transfer",
        ),
        (
            "description",
            "contains",
            "FUNDS TRANSFER DEBIT",
            30,
            "Transfer",
        ),
        // ── Income ──
        ("description", "contains", "PAYROLL", 20, "Income"),
        (
            "description",
            "contains",
            "BENEFIT ESSENTIELS",
            20,
            "Income",
        ),
        ("description", "contains", "DEPOSIT CANADA", 20, "Income"),
        ("description", "contains", "TPS/GST", 20, "Income"),
        ("description", "contains", "TAX REFUND", 20, "Income"),
        (
            "description",
            "contains",
            "PERSON2PERSON CREDIT",
            20,
            "Income",
        ),
        // ── Rent ──
        ("description", "contains", "RENT PAYMENT", 20, "Rent"),
        // ── Investment ──
        ("description", "contains", "Wealthsimple", 20, "Investment"),
        // ── Health ──
        ("description", "contains", "Basic-Fit", 10, "Health"),
        ("description", "contains", "PURCHASE INTEREST", 10, "Fees"),
        // ── Travel ──
        ("description", "contains", "WESTJET", 10, "Travel"),
        ("description", "contains", "Ryanair", 10, "Travel"),
        ("description", "contains", "Kiwi.com", 10, "Travel"),
        ("description", "contains", "KLM", 10, "Travel"),
        ("description", "contains", "Air Canada", 10, "Travel"),
        ("description", "contains", "AIRCANADA", 10, "Travel"),
        // ── Transport ──
        ("description", "contains", "Renfe", 10, "Transport"),
        ("description", "contains", "SNCF", 10, "Transport"),
        ("description", "contains", "OUIGO", 10, "Transport"),
        ("description", "contains", "Flix Se", 10, "Transport"),
        (
            "description",
            "contains",
            "CLIPPER TRANSIT",
            10,
            "Transport",
        ),
        ("description", "contains", "CALTRAIN", 10, "Transport"),
        ("description", "contains", "SFMTA MUNI", 10, "Transport"),
        ("description", "contains", "PRESTO", 10, "Transport"),
        ("description", "contains", "UBER", 10, "Transport"),
        ("description", "contains", "LYFT", 10, "Transport"),
        // ── Groceries ──
        ("description", "contains", "SOBEYS", 10, "Groceries"),
        ("description", "contains", "ZEHRS", 10, "Groceries"),
        ("description", "contains", "LOBLAWS", 10, "Groceries"),
        ("description", "contains", "WAL-MART", 10, "Groceries"),
        ("description", "contains", "SAFEWAY", 10, "Groceries"),
        // ── Restaurants ──
        ("description", "contains", "TIM HORTONS", 10, "Restaurants"),
        ("description", "contains", "MCDONALD", 10, "Restaurants"),
        ("description", "contains", "Taqueria", 10, "Restaurants"),
        ("description", "contains", "TACO BELL", 10, "Restaurants"),
        ("description", "contains", "DENNY", 10, "Restaurants"),
        ("description", "contains", "IN-N-OUT", 10, "Restaurants"),
        (
            "description",
            "contains",
            "PANDA EXPRESS",
            10,
            "Restaurants",
        ),
        ("description", "contains", "Chick-fil-a", 10, "Restaurants"),
        ("description", "regex", r"(?i)\bpho\b", 10, "Restaurants"),
        ("description", "contains", "SUBWAY", 10, "Restaurants"),
        ("description", "contains", "HARVEYS", 10, "Restaurants"),
        ("description", "contains", "POPEYES", 10, "Restaurants"),
        (
            "description",
            "contains",
            "LANZHOU NOODLE",
            10,
            "Restaurants",
        ),
        ("description", "contains", "BURGER KING", 10, "Restaurants"),
        ("description", "contains", "CHIPOTLE", 10, "Restaurants"),
        ("description", "contains", "PIZZA", 10, "Restaurants"),
        ("description", "contains", "RAMEN", 10, "Restaurants"),
        ("description", "contains", "SUSHI", 10, "Restaurants"),
        // ── Shopping ──
        ("description", "contains", "AMAZON", 10, "Shopping"),
        ("description", "contains", "AMZN", 10, "Shopping"),
        ("description", "contains", "DOLLARAMA", 10, "Shopping"),
        ("description", "contains", "DECATHLON", 10, "Shopping"),
        ("description", "contains", "Bershka", 10, "Shopping"),
        ("description", "contains", "TARGET", 10, "Shopping"),
        ("description", "contains", "ROSS STORES", 10, "Shopping"),
        ("description", "contains", "POP MART", 10, "Shopping"),
        ("description", "contains", "IKEA", 10, "Shopping"),
        ("description", "contains", "WALGREENS", 10, "Shopping"),
        // ── Subscriptions ──
        ("description", "contains", "SPOTIFY", 10, "Subscriptions"),
        ("description", "contains", "NETFLIX", 10, "Subscriptions"),
        ("description", "contains", "ANTHROPIC", 10, "Subscriptions"),
        (
            "description",
            "contains",
            "Prime Member",
            10,
            "Subscriptions",
        ),
        (
            "description",
            "contains",
            "APPLE.COM/BILL",
            10,
            "Subscriptions",
        ),
        // ── Fees ──
        ("description", "contains", "SERVICE CHARGE", 10, "Fees"),
        ("description", "contains", "ATM SURCHARGE", 10, "Fees"),
        // ── Transport (Madrid/Paris transit) ──
        (
            "description",
            "contains",
            "Metro De Madrid",
            10,
            "Transport",
        ),
        ("description", "contains", "RATP", 10, "Transport"), // Paris metro
        // ── Restaurants ──
        ("description", "contains", "Five Guys", 10, "Restaurants"),
        (
            "description",
            "contains",
            "100 Montaditos",
            10,
            "Restaurants",
        ),
        ("description", "contains", "Mcdo", 10, "Restaurants"), // McDonald's Morocco
        // ── Shopping ──
        ("description", "contains", "URBAN PLANET", 10, "Shopping"),
        ("description", "contains", "BATH AND BODY", 10, "Shopping"),
        ("description", "contains", "BEST BUY", 10, "Shopping"),
        ("description", "contains", "BLUENOTES", 10, "Shopping"),
        ("description", "contains", "Etsy", 10, "Shopping"),
        ("description", "contains", "Primark", 10, "Shopping"),
        // ── Subscriptions ──
        ("description", "contains", "Vodafone", 10, "Subscriptions"),
        ("description", "contains", "Airalo", 10, "Subscriptions"), // eSIM data
        // ── Fees (ATM cash) ──
        ("description", "contains", "CASH WITHDRAWAL", 10, "Fees"),
        ("description", "contains", "SURCHARGE AMOUNT", 10, "Fees"),
        ("description", "contains", "ATM SURCHRG", 10, "Fees"),
        // ── Transport (additional) ──
        (
            "description",
            "contains",
            "Metro Barcelona",
            10,
            "Transport",
        ),
        // ── Travel ──
        ("description", "contains", "hostelworld", 10, "Travel"),
        ("description", "contains", "Hostelworld", 10, "Travel"),
        // ── Restaurants (Wise format variants) ──
        ("description", "contains", "Mc Donalds", 10, "Restaurants"), // Wise format
        ("description", "contains", "issued by Bk", 10, "Restaurants"), // Burger King Spain via Wise
        ("description", "contains", "Pizzeria", 10, "Restaurants"),
        // ── Shopping (additional) ──
        ("description", "contains", "Zara ", 10, "Shopping"),
        // ── Fees (additional ATM/bank patterns) ──
        ("description", "contains", "Cash Services", 10, "Fees"),
        // ── Transport (additional city buses) ──
        (
            "description",
            "contains",
            "Empresa Municipal Emt",
            10,
            "Transport",
        ), // Madrid EMT bus
        // ── Travel (hostels) ──
        ("description", "contains", "hostel", 10, "Travel"),
        // ── Health ──
        ("description", "contains", "Peluqueria", 10, "Health"),
        // ── Shopping ──
        ("description", "contains", "Relay ", 10, "Shopping"), // airport newsstand
        // ── Travel (more) ──
        ("description", "contains", "Easyjet", 10, "Travel"),
        ("description", "contains", "SHOWPASS", 10, "Travel"),
        ("description", "contains", "CINEPLEX", 10, "Travel"),
        ("description", "contains", "Starbucks", 10, "Restaurants"),
        // ── Restaurants (chains) ──
        ("description", "contains", "MARUGAME", 10, "Restaurants"),
        // ── Shopping ──
        ("description", "contains", "FEDEX", 10, "Other"),
        // ── Other (catch-alls for small-business payment processors) ──
        ("description", "contains", "Sumup", 5, "Other"),
        // ── Other ──
        ("description", "contains", "Received money from", 5, "Other"),
        // ── Catch-alls (lowest priority — unrecognized e-transfers and Zelle = Other) ──
        (
            "description",
            "contains",
            "Internet Banking E-TRANSFER",
            5,
            "Other",
        ),
        ("description", "contains", "PERSON2PERSON DEBIT", 5, "Other"),
        ("description", "contains", "Sent money to", 5, "Other"),
        ("description", "contains", "ZELLE", 5, "Other"),
    ];

    let mut inserted = 0usize;
    for (field, match_type, pattern, priority, cat_name) in rules {
        let cat_id: Option<i64> = conn
            .query_row(
                "SELECT id FROM categories WHERE builtin=?1",
                [cat_name],
                |r| r.get(0),
            )
            .ok();
        if let Some(cat_id) = cat_id {
            let n = conn.execute(
                "INSERT OR IGNORE INTO rules(priority,field,match_type,pattern,category_id)
                 VALUES (?1,?2,?3,?4,?5)",
                rusqlite::params![priority, field, match_type, pattern, cat_id],
            )?;
            inserted += n;
        }
    }
    Ok(inserted)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db;
    use std::path::Path;

    fn setup() -> Connection {
        let conn = db::open(Path::new(":memory:")).unwrap();
        db::migrate(&conn).unwrap();
        conn.execute(
            "INSERT INTO accounts(name,institution,kind,currency) VALUES ('Chq','CIBC','chequing','CAD')",
            [],
        )
        .unwrap();
        conn
    }

    fn insert_txn(conn: &Connection, desc: &str) -> i64 {
        conn.execute(
            "INSERT INTO transactions(account_id,posted_date,amount_minor,currency,description_raw,fingerprint)
             VALUES (1,'2026-01-01',-1000,'CAD',?1,?1)",
            [desc],
        )
        .unwrap();
        conn.last_insert_rowid()
    }

    fn cat_id(conn: &Connection, name: &str) -> i64 {
        conn.query_row("SELECT id FROM categories WHERE name=?1", [name], |r| {
            r.get(0)
        })
        .unwrap()
    }

    #[test]
    fn contains_rule_matches() {
        let conn = setup();
        let sub_id = cat_id(&conn, "Subscriptions");
        conn.execute(
            "INSERT INTO rules(priority,field,match_type,pattern,category_id) VALUES (10,'description','contains','SPOTIFY',?1)",
            [sub_id],
        )
        .unwrap();
        insert_txn(&conn, "INTL VISA DEB RETAIL PURCHASE Spotify P000001");
        let n = apply_rules(&conn).unwrap();
        assert_eq!(n, 1);
        let cat: i64 = conn
            .query_row("SELECT category_id FROM transactions LIMIT 1", [], |r| {
                r.get(0)
            })
            .unwrap();
        assert_eq!(cat, sub_id);
    }

    #[test]
    fn higher_priority_wins() {
        let conn = setup();
        let sub_id = cat_id(&conn, "Subscriptions");
        let other_id = cat_id(&conn, "Other");
        // Low-priority broad rule catches "Spotify", high-priority narrow rule also matches.
        // Use distinct patterns so both can coexist in the UNIQUE(field,match_type,pattern) table.
        conn.execute(
            "INSERT INTO rules(priority,field,match_type,pattern,category_id) VALUES (5,'description','contains','monthly charge',?1)",
            [other_id],
        ).unwrap();
        conn.execute(
            "INSERT INTO rules(priority,field,match_type,pattern,category_id) VALUES (20,'description','contains','Spotify',?1)",
            [sub_id],
        ).unwrap();
        insert_txn(&conn, "Spotify monthly charge");
        apply_rules(&conn).unwrap();
        let cat: i64 = conn
            .query_row("SELECT category_id FROM transactions LIMIT 1", [], |r| {
                r.get(0)
            })
            .unwrap();
        assert_eq!(cat, sub_id);
    }

    #[test]
    fn regex_rule() {
        let conn = setup();
        let grocery_id = cat_id(&conn, "Groceries");
        conn.execute(
            "INSERT INTO rules(priority,field,match_type,pattern,category_id) VALUES (10,'description','regex',?1,?2)",
            rusqlite::params!["(?i)(sobeys|zehrs|loblaws)", grocery_id],
        ).unwrap();
        insert_txn(&conn, "SOBEYS #0005 HALIFAX, NS");
        apply_rules(&conn).unwrap();
        let cat: Option<i64> = conn
            .query_row("SELECT category_id FROM transactions LIMIT 1", [], |r| {
                r.get(0)
            })
            .unwrap();
        assert_eq!(cat, Some(grocery_id));
    }
}
