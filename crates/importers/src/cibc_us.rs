/// CIBC US checking connector.
///
/// Format derived from fixtures/cibc_us/checking.csv:
///   Header:  Transaction Date, Short Description, Long Description, Amount
///   Columns: date (YYYY-MM-DD), short_desc, long_desc, amount (signed decimal)
///
/// Sign convention:
///   positive amount → money entering the account
///   negative amount → money leaving the account
use anyhow::{bail, Result};
use fin_core::merchant::split_location;
use fin_core::pipeline::{parse_amount_opt, Connector, NewTransaction, RawRow, TxnMeta};
use fin_core::Currency;
use serde_json::json;

pub struct CibcUsChecking {
    pub currency: Currency,
}

impl CibcUsChecking {
    pub fn new() -> Self {
        Self {
            currency: Currency::USD,
        }
    }
}

impl Default for CibcUsChecking {
    fn default() -> Self {
        Self::new()
    }
}

impl Connector for CibcUsChecking {
    fn id(&self) -> &'static str {
        "cibc_us_checking"
    }

    fn detect(&self, bytes: &[u8]) -> bool {
        let text = std::str::from_utf8(bytes).unwrap_or("");
        if let Some(line) = text.lines().next() {
            // Header must start with "Transaction Date" (case-insensitive) and have 4 cols.
            let lower = line.to_lowercase();
            return lower.contains("transaction date") && count_csv_cols(line) == 4;
        }
        false
    }

    fn parse(&self, bytes: &[u8]) -> Result<Vec<RawRow>> {
        let text = std::str::from_utf8(bytes)?;
        let mut rdr = csv::ReaderBuilder::new()
            .has_headers(true)
            .trim(csv::Trim::All)
            .from_reader(text.as_bytes());

        let mut rows = Vec::new();
        for (i, result) in rdr.records().enumerate() {
            let record = result?;
            if record.len() < 4 {
                bail!("cibc_us row {i}: expected 4 cols, got {}", record.len());
            }
            let payload = json!({
                "date":       record[0].trim(),
                "short_desc": record[1].trim(),
                "long_desc":  record[2].trim(),
                "amount":     record[3].trim(),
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

        let date = v["date"].as_str().unwrap_or("").trim().to_string();
        let short_desc = v["short_desc"].as_str().unwrap_or("");
        let long_desc = v["long_desc"].as_str().unwrap_or("");
        let amount_str = v["amount"].as_str().unwrap_or("").trim().to_string();

        if date.is_empty() || amount_str.is_empty() {
            return Ok(None);
        }

        // Use long_desc if populated, otherwise fall back to short_desc.
        let description = strip_date_prefix(if long_desc.is_empty() {
            short_desc
        } else {
            long_desc
        });

        let amount_minor = match parse_amount_opt(&amount_str, self.currency)? {
            Some(a) => a,
            None => return Ok(None),
        };

        // Skip $0.00 balance inquiries — they produce no ledger entry.
        if amount_minor == 0 {
            return Ok(None);
        }

        Ok(Some(NewTransaction {
            posted_date: date,
            amount_minor,
            currency: self.currency,
            description_raw: description.to_string(),
            fingerprint: String::new(), // filled by pipeline
            meta: us_meta(description),
        }))
    }
}

/// Drop a leading `YYYY-MM-DD ` from a description. Recent rows carry it, the same row in a
/// later export does not, so keeping it would break dedupe
fn strip_date_prefix(desc: &str) -> &str {
    let b = desc.as_bytes();
    let is_date = b.len() > 11
        && b[..10].iter().enumerate().all(|(i, c)| {
            if i == 4 || i == 7 {
                *c == b'-'
            } else {
                c.is_ascii_digit()
            }
        })
        && b[10] == b' ';
    if is_date {
        &desc[11..]
    } else {
        desc
    }
}

/// Pull merchant, city and channel out of a CIBC US long description.
///
/// Card rows look like `MERCHANT PURCHASE TERMINAL 00000003 SQ *RED BARN CAFE San Franc CA
/// 4000000000000000 06-16-25 12:00 AM`, the middle part is a standard card descriptor.
fn us_meta(desc: &str) -> TxnMeta {
    let mut words: Vec<&str> = desc.split_whitespace().collect();

    /* Some rows lead with the posting date (2026-11-10 ZELLE ...) */
    if words
        .first()
        .is_some_and(|w| w.len() == 10 && w.as_bytes()[4] == b'-')
    {
        words.remove(0);
    }
    /* Drop the "<card> <date> <time> <AM|PM>" tail on terminal rows */
    if words.len() > 4 && matches!(words.last(), Some(&"AM") | Some(&"PM")) {
        words.truncate(words.len() - 4);
    }
    let text = words.join(" ");

    if text.starts_with("MERCHANT PURCHASE TERMINAL") || text.starts_with("POS PURCHASE TERMINAL") {
        /* Drop "<kind> PURCHASE TERMINAL <id>", the rest is a card descriptor */
        let body: Vec<&str> = words.iter().skip(4).copied().collect();
        let (name, city) = split_location(&body.join(" "));
        return TxnMeta {
            merchant: Some(name),
            merchant_city: city,
            source_type: Some("POS".to_owned()),
            ..TxnMeta::default()
        };
    }
    if let Some(rest) = text.strip_prefix("ZELLE ") {
        let name = rest.split(" CIBC ").next().unwrap_or(rest);
        return TxnMeta {
            merchant: Some(name.to_owned()),
            source_type: Some("ZELLE".to_owned()),
            ..TxnMeta::default()
        };
    }
    let source_type = if text.starts_with("CASH WITHDRAWAL") || text.starts_with("ATM ") {
        Some("ATM")
    } else if text.starts_with("TRANSFER ") {
        Some("TRANSFER")
    } else {
        None
    };
    TxnMeta {
        merchant: Some(text.clone()),
        source_type: source_type.map(str::to_owned),
        ..TxnMeta::default()
    }
}

fn count_csv_cols(line: &str) -> usize {
    // Quick count — split on comma, respecting no quoting (good enough for detect).
    line.split(',').count()
}

#[cfg(test)]
mod tests {
    use super::*;
    use fin_core::{db, pipeline};
    use std::path::Path;

    fn fixture() -> Vec<u8> {
        include_bytes!("../../../fixtures/cibc_us/checking.csv").to_vec()
    }

    #[test]
    fn detect_us_checking() {
        let c = CibcUsChecking::new();
        assert!(c.detect(&fixture()));
    }

    #[test]
    fn detect_rejects_ca_chequing() {
        use crate::cibc_ca::CibcCaChequing;
        let ca = CibcCaChequing::new();
        // CA chequing fixture has no header — US connector should not match it.
        let ca_bytes = include_bytes!("../../../fixtures/cibc_ca/chequing.csv");
        let c = CibcUsChecking::new();
        assert!(!c.detect(ca_bytes));
        assert!(ca.detect(ca_bytes));
    }

    #[test]
    fn amounts_sign_convention() {
        let c = CibcUsChecking::new();
        let rows = c.parse(&fixture()).unwrap();
        let txns: Vec<_> = rows
            .iter()
            .filter_map(|r| c.normalize(r).unwrap())
            .collect();

        // Payroll credits should be positive.
        let payroll = txns
            .iter()
            .find(|t| t.description_raw.contains("PAYROLL"))
            .unwrap();
        assert!(payroll.amount_minor > 0, "payroll should be positive");

        // POS purchases should be negative.
        let purchase = txns
            .iter()
            .find(|t| t.description_raw.contains("ANTHROPIC"))
            .unwrap();
        assert!(purchase.amount_minor < 0, "purchases should be negative");
    }

    #[test]
    fn date_prefix_stripped() {
        assert_eq!(strip_date_prefix("2026-11-10 ZELLE A CIBC"), "ZELLE A CIBC");
        assert_eq!(strip_date_prefix("ZELLE A CIBC"), "ZELLE A CIBC");
        assert_eq!(strip_date_prefix("2026-11-10"), "2026-11-10");
        assert_eq!(
            strip_date_prefix("TERMINAL 12-01-26 12:00 AM"),
            "TERMINAL 12-01-26 12:00 AM"
        );
    }

    #[test]
    fn zero_balance_inquiry_skipped() {
        let c = CibcUsChecking::new();
        let rows = c.parse(&fixture()).unwrap();
        let txns: Vec<_> = rows
            .iter()
            .filter_map(|r| c.normalize(r).unwrap())
            .collect();
        // Balance inquiries have amount -0.00; they must be filtered out.
        let inquiries = txns
            .iter()
            .filter(|t| t.description_raw.contains("BALANCE INQUIRY"))
            .count();
        assert_eq!(inquiries, 0, "balance inquiries should be dropped");
    }

    #[test]
    fn us_checking_golden() {
        let c = CibcUsChecking::new();
        let rows = c.parse(&fixture()).unwrap();
        let txns: Vec<_> = rows
            .iter()
            .filter_map(|r| c.normalize(r).unwrap())
            .collect();
        insta::assert_debug_snapshot!(txns);
    }

    #[test]
    fn import_idempotent() {
        let conn = db::open(Path::new(":memory:")).unwrap();
        db::migrate(&conn).unwrap();
        conn.execute(
            "INSERT INTO accounts(name,institution,kind,currency) VALUES ('CIBC US','CIBC','chequing','USD')",
            [],
        ).unwrap();
        let account_id: i64 = conn
            .query_row("SELECT id FROM accounts LIMIT 1", [], |r| r.get(0))
            .unwrap();
        let c = CibcUsChecking::new();
        let bytes = fixture();

        let r1 = pipeline::import_file(&conn, &c, account_id, "checking.csv", &bytes).unwrap();
        let r2 = pipeline::import_file(&conn, &c, account_id, "checking.csv", &bytes).unwrap();
        assert!(r1.inserted > 0);
        assert!(r2.skipped_file_already_imported);
    }
}
