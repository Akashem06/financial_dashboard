/// CIBC Canada connectors: chequing (4-col CSV) and credit card (5-col CSV).
///
/// Format derived from fixtures/cibc_ca/:
///   Chequing:     date, description, debit, credit          (no header)
///   Credit card:  date, description, debit, credit, card_no (no header)
///
/// Sign convention:
///   debit  column → money leaving the account  → negative amount_minor
///   credit column → money entering the account → positive amount_minor
use anyhow::{bail, Result};
use fin_core::merchant::{split_location, strip_fx_tail};
use fin_core::pipeline::{
    normalize_description, parse_amount_opt, Connector, NewTransaction, RawRow, TxnMeta,
};
use fin_core::Currency;
use serde_json::json;

pub struct CibcCaChequing {
    pub currency: Currency,
}

impl CibcCaChequing {
    pub fn new() -> Self {
        Self {
            currency: Currency::CAD,
        }
    }
}

impl Default for CibcCaChequing {
    fn default() -> Self {
        Self::new()
    }
}

impl Connector for CibcCaChequing {
    fn id(&self) -> &'static str {
        "cibc_ca_chequing"
    }

    fn detect(&self, bytes: &[u8]) -> bool {
        // 4-column CSV; credit card has 5. Sample the first line.
        let text = std::str::from_utf8(bytes).unwrap_or("");
        if let Some(line) = text.lines().next() {
            let cols = count_csv_cols(line);
            return cols == 4 && looks_like_date(&first_field(line));
        }
        false
    }

    fn parse(&self, bytes: &[u8]) -> Result<Vec<RawRow>> {
        let text = std::str::from_utf8(bytes)?;
        let mut rdr = csv::ReaderBuilder::new()
            .has_headers(false)
            .flexible(true)
            .from_reader(text.as_bytes());

        let mut rows = Vec::new();
        for (i, result) in rdr.records().enumerate() {
            let rec = result?;
            let date = rec.get(0).unwrap_or("").trim().to_owned();
            let desc = rec.get(1).unwrap_or("").trim().to_owned();
            let debit = rec.get(2).unwrap_or("").trim().to_owned();
            let credit = rec.get(3).unwrap_or("").trim().to_owned();
            let payload = json!({
                "date": date,
                "description": desc,
                "debit": debit,
                "credit": credit,
            })
            .to_string();
            rows.push(RawRow {
                row_index: i,
                payload,
            });
        }
        Ok(rows)
    }

    fn normalize(&self, raw: &RawRow) -> Result<Option<NewTransaction>> {
        let v: serde_json::Value = serde_json::from_str(&raw.payload)?;
        let date = v["date"].as_str().unwrap_or("").trim().to_owned();
        let desc = v["description"].as_str().unwrap_or("").trim().to_owned();
        let debit = v["debit"].as_str().unwrap_or("");
        let credit = v["credit"].as_str().unwrap_or("");

        if date.is_empty() || desc.is_empty() {
            return Ok(None);
        }
        if !looks_like_date(&date) {
            return Ok(None);
        }

        let amount_minor = match (
            parse_amount_opt(debit, self.currency)?,
            parse_amount_opt(credit, self.currency)?,
        ) {
            (Some(d), None) => -d, // debit = money out = negative
            (None, Some(c)) => c,  // credit = money in = positive
            (None, None) => bail!("row {}: both debit and credit empty", raw.row_index),
            (Some(_), Some(_)) => bail!("row {}: both debit and credit set", raw.row_index),
        };

        Ok(Some(NewTransaction {
            posted_date: date,
            amount_minor,
            currency: self.currency,
            description_raw: desc.clone(),
            fingerprint: normalize_description(&desc),
            meta: chequing_meta(&desc),
        }))
    }
}

pub struct CibcCaCreditCard {
    pub currency: Currency,
}

impl CibcCaCreditCard {
    pub fn new() -> Self {
        Self {
            currency: Currency::CAD,
        }
    }
}

impl Default for CibcCaCreditCard {
    fn default() -> Self {
        Self::new()
    }
}

impl Connector for CibcCaCreditCard {
    fn id(&self) -> &'static str {
        "cibc_ca_credit_card"
    }

    fn detect(&self, bytes: &[u8]) -> bool {
        let text = std::str::from_utf8(bytes).unwrap_or("");
        if let Some(line) = text.lines().next() {
            let cols = count_csv_cols(line);
            return cols == 5 && looks_like_date(&first_field(line));
        }
        false
    }

    fn parse(&self, bytes: &[u8]) -> Result<Vec<RawRow>> {
        let text = std::str::from_utf8(bytes)?;
        let mut rdr = csv::ReaderBuilder::new()
            .has_headers(false)
            .flexible(true)
            .from_reader(text.as_bytes());

        let mut rows = Vec::new();
        for (i, result) in rdr.records().enumerate() {
            let rec = result?;
            let date = rec.get(0).unwrap_or("").trim().to_owned();
            let desc = rec.get(1).unwrap_or("").trim().to_owned();
            let debit = rec.get(2).unwrap_or("").trim().to_owned();
            let credit = rec.get(3).unwrap_or("").trim().to_owned();
            let card = rec.get(4).unwrap_or("").trim().to_owned();
            let payload = json!({
                "date": date,
                "description": desc,
                "debit": debit,
                "credit": credit,
                "card_number": card,
            })
            .to_string();
            rows.push(RawRow {
                row_index: i,
                payload,
            });
        }
        Ok(rows)
    }

    fn normalize(&self, raw: &RawRow) -> Result<Option<NewTransaction>> {
        let v: serde_json::Value = serde_json::from_str(&raw.payload)?;
        let date = v["date"].as_str().unwrap_or("").trim().to_owned();
        let desc = v["description"].as_str().unwrap_or("").trim().to_owned();
        let debit = v["debit"].as_str().unwrap_or("");
        let credit = v["credit"].as_str().unwrap_or("");

        if date.is_empty() || desc.is_empty() {
            return Ok(None);
        }
        if !looks_like_date(&date) {
            return Ok(None);
        }

        let amount_minor = match (
            parse_amount_opt(debit, self.currency)?,
            parse_amount_opt(credit, self.currency)?,
        ) {
            (Some(d), None) => -d, // charge = money out = negative
            (None, Some(c)) => c,  // payment/refund = positive
            (None, None) => bail!("row {}: both debit and credit empty", raw.row_index),
            (Some(_), Some(_)) => bail!("row {}: both debit and credit set", raw.row_index),
        };

        Ok(Some(NewTransaction {
            posted_date: date,
            amount_minor,
            currency: self.currency,
            description_raw: desc.clone(),
            fingerprint: normalize_description(&desc),
            meta: card_meta(&desc),
        }))
    }
}

/// Chequing channel markers, in match order, with the source type each one implies
const CHEQUING_TYPES: &[(&str, &str)] = &[
    ("RETAIL PURCHASE ", "POS"),
    ("E-TRANSFER ", "E-TRANSFER"),
    ("Electronic Funds Transfer DEPOSIT ", "EFT"),
    ("Electronic Funds Transfer PREAUTHORIZED DEBIT ", "EFT"),
    ("INTERNET TRANSFER ", "TRANSFER"),
    ("INTERNET CROSSBORDER ", "TRANSFER"),
    ("FULFILL REQUEST ", "TRANSFER"),
    ("INTERNET BILL PAY ", "BILL"),
    ("SERVICE CHARGE", "FEE"),
];

/// Pull merchant and channel out of a CIBC chequing description.
///
/// `Point of Sale - Visa Debit INTL VISA DEB RETAIL PURCHASE Spotify P000001 100000000007
/// 12.00 CAD @ 1.000000` gives merchant `Spotify P000001`, type `POS`.
fn chequing_meta(desc: &str) -> TxnMeta {
    let Some((marker, kind)) = CHEQUING_TYPES.iter().find(|(m, _)| desc.contains(m)) else {
        return TxnMeta::default();
    };
    let rest = strip_fx_tail(desc.split_once(marker).map(|(_, r)| r).unwrap_or(""));
    let merchant = rest
        .split_whitespace()
        .filter(|w| !w.chars().all(|c| c.is_ascii_digit()))
        .collect::<Vec<_>>()
        .join(" ");
    TxnMeta {
        merchant: (!merchant.is_empty()).then_some(merchant),
        source_type: Some((*kind).to_owned()),
        ..TxnMeta::default()
    }
}

/// Pull merchant and city out of a CIBC credit card descriptor (`SOBEYS #0005 HALIFAX, NS`)
fn card_meta(desc: &str) -> TxnMeta {
    let upper = desc.to_uppercase();
    let source_type = if upper.starts_with("PAYMENT THANK YOU") {
        Some("PAYMENT")
    } else if upper.contains("PURCHASE INTEREST") {
        Some("INTEREST")
    } else {
        None
    };
    let (name, city) = split_location(desc);
    TxnMeta {
        merchant: Some(name),
        merchant_city: city,
        source_type: source_type.map(str::to_owned),
        ..TxnMeta::default()
    }
}

fn looks_like_date(s: &str) -> bool {
    // Expect YYYY-MM-DD
    let s = s.trim();
    s.len() == 10
        && s.as_bytes()[4] == b'-'
        && s.as_bytes()[7] == b'-'
        && s[..4].chars().all(|c| c.is_ascii_digit())
        && s[5..7].chars().all(|c| c.is_ascii_digit())
        && s[8..10].chars().all(|c| c.is_ascii_digit())
}

fn first_field(line: &str) -> String {
    // Grab the first CSV field (may be quoted).
    let mut rdr = csv::ReaderBuilder::new()
        .has_headers(false)
        .from_reader(line.as_bytes());
    if let Some(Ok(rec)) = rdr.records().next() {
        return rec.get(0).unwrap_or("").to_owned();
    }
    String::new()
}

fn count_csv_cols(line: &str) -> usize {
    let mut rdr = csv::ReaderBuilder::new()
        .has_headers(false)
        .from_reader(line.as_bytes());
    if let Some(Ok(rec)) = rdr.records().next() {
        return rec.len();
    }
    0
}

#[cfg(test)]
mod tests {
    use super::*;
    use fin_core::{db, pipeline::import_file};
    use std::path::Path;

    fn open_test_db() -> rusqlite::Connection {
        let conn = db::open(Path::new(":memory:")).unwrap();
        db::migrate(&conn).unwrap();
        // Insert a dummy account to satisfy FK.
        conn.execute(
            "INSERT INTO accounts(name, institution, kind, currency)
             VALUES ('Test Chequing','CIBC','chequing','CAD')",
            [],
        )
        .unwrap();
        conn
    }

    fn account_id(conn: &rusqlite::Connection) -> i64 {
        conn.query_row("SELECT id FROM accounts LIMIT 1", [], |r| {
            r.get::<_, i64>(0)
        })
        .unwrap()
    }

    // ── Chequing ──────────────────────────────────────────────────────────────

    #[test]
    fn chequing_detect() {
        let bytes = include_bytes!("../../../fixtures/cibc_ca/chequing.csv");
        assert!(CibcCaChequing::new().detect(bytes));
        assert!(!CibcCaCreditCard::new().detect(bytes));
    }

    #[test]
    fn chequing_golden() {
        let bytes = include_bytes!("../../../fixtures/cibc_ca/chequing.csv");
        let connector = CibcCaChequing::new();
        let rows = connector.parse(bytes).unwrap();
        let txns: Vec<_> = rows
            .iter()
            .filter_map(|r| connector.normalize(r).unwrap())
            .collect();

        insta::assert_debug_snapshot!(txns);
    }

    #[test]
    fn chequing_import_idempotent() {
        let conn = open_test_db();
        let acct = account_id(&conn);
        let bytes = include_bytes!("../../../fixtures/cibc_ca/chequing.csv");
        let connector = CibcCaChequing::new();

        let r1 = import_file(&conn, &connector, acct, "chequing.csv", bytes).unwrap();
        assert!(!r1.skipped_file_already_imported);
        assert!(r1.inserted > 0);

        // Re-import same file → skipped entirely.
        let r2 = import_file(&conn, &connector, acct, "chequing.csv", bytes).unwrap();
        assert!(r2.skipped_file_already_imported);

        // Row count unchanged.
        let count: i64 = conn
            .query_row("SELECT COUNT(*) FROM transactions", [], |r| {
                r.get::<_, i64>(0)
            })
            .unwrap();
        assert_eq!(count, r1.inserted as i64);
    }

    // ── Credit card ───────────────────────────────────────────────────────────

    #[test]
    fn credit_card_detect() {
        let bytes = include_bytes!("../../../fixtures/cibc_ca/credit_card.csv");
        assert!(CibcCaCreditCard::new().detect(bytes));
        assert!(!CibcCaChequing::new().detect(bytes));
    }

    #[test]
    fn credit_card_golden() {
        let bytes = include_bytes!("../../../fixtures/cibc_ca/credit_card.csv");
        let connector = CibcCaCreditCard::new();
        let rows = connector.parse(bytes).unwrap();
        let txns: Vec<_> = rows
            .iter()
            .filter_map(|r| connector.normalize(r).unwrap())
            .collect();

        insta::assert_debug_snapshot!(txns);
    }

    #[test]
    fn credit_card_import_idempotent() {
        let conn = open_test_db();
        let acct = account_id(&conn);
        let bytes = include_bytes!("../../../fixtures/cibc_ca/credit_card.csv");
        let connector = CibcCaCreditCard::new();

        let r1 = import_file(&conn, &connector, acct, "credit_card.csv", bytes).unwrap();
        assert!(r1.inserted > 0);

        let r2 = import_file(&conn, &connector, acct, "credit_card.csv", bytes).unwrap();
        assert!(r2.skipped_file_already_imported);

        let count: i64 = conn
            .query_row("SELECT COUNT(*) FROM transactions", [], |r| {
                r.get::<_, i64>(0)
            })
            .unwrap();
        assert_eq!(count, r1.inserted as i64);
    }

    #[test]
    fn overlapping_import_dedupes() {
        let conn = open_test_db();
        let acct = account_id(&conn);
        let full = include_bytes!("../../../fixtures/cibc_ca/chequing.csv");
        let connector = CibcCaChequing::new();

        let r1 = import_file(&conn, &connector, acct, "full.csv", full).unwrap();
        assert!(r1.inserted > 0);

        // Take first half of rows as a "new" file.
        let text = std::str::from_utf8(full).unwrap();
        let lines: Vec<&str> = text.lines().collect();
        let half: Vec<&str> = lines[..lines.len() / 2].to_vec();
        let half_bytes = half.join("\n").into_bytes();

        let r2 = import_file(&conn, &connector, acct, "overlap.csv", &half_bytes).unwrap();
        // The overlapping rows were deduped; no new transactions.
        assert_eq!(r2.inserted, 0);
        assert!(r2.skipped_duplicate > 0);
    }

    #[test]
    fn amounts_sign_convention() {
        let connector = CibcCaChequing::new();
        // Debit row (money out) → negative
        let debit_row = RawRow {
            row_index: 0,
            payload: r#"{"date":"2026-01-01","description":"COFFEE","debit":"5.00","credit":""}"#
                .to_owned(),
        };
        let txn = connector.normalize(&debit_row).unwrap().unwrap();
        assert_eq!(txn.amount_minor, -500);

        // Credit row (money in) → positive
        let credit_row = RawRow {
            row_index: 1,
            payload:
                r#"{"date":"2026-01-01","description":"PAYROLL","debit":"","credit":"1000.00"}"#
                    .to_owned(),
        };
        let txn = connector.normalize(&credit_row).unwrap().unwrap();
        assert_eq!(txn.amount_minor, 100_000);
    }
}
