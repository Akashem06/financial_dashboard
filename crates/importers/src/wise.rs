/// Wise multi-currency connector.
///
/// Raw imports are JSON blobs fetched from the Wise statement API and stored verbatim.
/// Each blob is a single currency's statement for one time window.
///
/// Correct endpoint (confirmed against live API):
///   GET /v1/profiles/{profileId}/balance-statements/{balanceId}/statement.json
///   where balanceId is the per-currency balance ID from /v1/borderless-accounts
///
/// Wise statement shape (per transaction):
///   type:            "CREDIT" | "DEBIT"
///   date:            "2026-11-10T10:30:00.000Z"
///   amount.value:    signed decimal — negative for DEBIT, positive for CREDIT
///   amount.currency: "EUR"
///   details.description: human-readable description
///   referenceNumber: unique per transaction
use anyhow::{bail, Result};
use fin_core::pipeline::{BalancePoint, Connector, NewTransaction, RawRow, TxnMeta};
use fin_core::Currency;

pub struct WiseConnector;

impl WiseConnector {
    pub fn new() -> Self {
        Self
    }
}

impl Default for WiseConnector {
    fn default() -> Self {
        Self::new()
    }
}

impl Connector for WiseConnector {
    fn id(&self) -> &'static str {
        "wise"
    }

    fn detect(&self, bytes: &[u8]) -> bool {
        let text = std::str::from_utf8(bytes).unwrap_or("");
        text.contains("\"transactions\"") && text.contains("\"accountHolder\"")
    }

    fn parse(&self, bytes: &[u8]) -> Result<Vec<RawRow>> {
        let v: serde_json::Value = serde_json::from_slice(bytes)?;
        let txns = match v["transactions"].as_array() {
            Some(arr) => arr,
            None => bail!("wise: no 'transactions' array in JSON"),
        };
        let rows = txns
            .iter()
            .enumerate()
            .map(|(i, t)| RawRow {
                row_index: i,
                payload: t.to_string(),
            })
            .collect();
        Ok(rows)
    }

    fn normalize(&self, raw: &RawRow) -> Result<Option<NewTransaction>> {
        let v: serde_json::Value = serde_json::from_str(&raw.payload)?;

        let date_raw = v["date"].as_str().unwrap_or("");
        // amount.value is already signed: negative = money out (DEBIT), positive = money in (CREDIT)
        let amount_val = v["amount"]["value"].as_f64().unwrap_or(0.0);
        let currency_str = v["amount"]["currency"].as_str().unwrap_or("");
        let description = v["details"]["description"].as_str().unwrap_or("").trim();
        let ref_num = v["referenceNumber"].as_str().unwrap_or("");

        if date_raw.is_empty() || currency_str.is_empty() {
            return Ok(None);
        }

        // Wise dates are ISO 8601 with time; keep only the date part.
        let posted_date = date_raw[..10.min(date_raw.len())].to_string();

        let currency: Currency = currency_str.parse()?;

        let amount_minor = currency.minor_from_f64(amount_val);
        if amount_minor == 0 {
            return Ok(None);
        }

        let desc = if description.is_empty() {
            ref_num.to_string()
        } else {
            description.to_string()
        };

        Ok(Some(NewTransaction {
            posted_date,
            amount_minor,
            currency,
            description_raw: desc,
            fingerprint: String::new(),
            meta: wise_meta(&v),
        }))
    }

    /// End-of-day balances from each row's `runningBalance`, plus the statement end balance.
    ///
    /// Rows are sorted by timestamp and the last one per UTC day wins, matching how
    /// `normalize` dates transactions. Wise lists newest first, so on a timestamp tie the
    /// earlier array index is the later transaction.
    fn balances(&self, bytes: &[u8]) -> Result<Vec<BalancePoint>> {
        let v: serde_json::Value = serde_json::from_slice(bytes)?;
        /* Older statements carry the currency only on the rows */
        let currency: Currency = v["endOfStatementBalance"]["currency"]
            .as_str()
            .or_else(|| v["transactions"][0]["amount"]["currency"].as_str())
            .unwrap_or("EUR")
            .parse()?;
        let mut rows: Vec<(String, usize, i64)> = v["transactions"]
            .as_array()
            .map(|a| a.as_slice())
            .unwrap_or_default()
            .iter()
            .enumerate()
            .filter_map(|(i, t)| {
                let ts = t["date"].as_str()?.to_owned();
                let bal = t["runningBalance"]["value"].as_f64()?;
                Some((ts, i, currency.minor_from_f64(bal)))
            })
            .collect();
        rows.sort_by(|a, b| a.0.cmp(&b.0).then(b.1.cmp(&a.1)));

        let mut by_day: std::collections::BTreeMap<String, i64> = std::collections::BTreeMap::new();
        for (ts, _, bal) in rows {
            by_day.insert(ts[..10.min(ts.len())].to_owned(), bal);
        }
        if let (Some(end), Some(bal)) = (
            v["query"]["intervalEnd"].as_str(),
            v["endOfStatementBalance"]["value"].as_f64(),
        ) {
            by_day.insert(
                end[..10.min(end.len())].to_owned(),
                currency.minor_from_f64(bal),
            );
        }
        Ok(by_day
            .into_iter()
            .map(|(date, balance_minor)| BalancePoint {
                date,
                balance_minor,
            })
            .collect())
    }
}

/// Structured fields from a Wise statement row.
///
/// Card rows carry `details.merchant` with name, city, country and MCC text. Transfers name
/// the counterparty in `recipient.name`, `senderName` or `originator` depending on direction.
fn wise_meta(v: &serde_json::Value) -> TxnMeta {
    let d = &v["details"];
    let m = &d["merchant"];
    let s = |x: &serde_json::Value| {
        x.as_str()
            .map(str::trim)
            .filter(|t| !t.is_empty())
            .map(str::to_owned)
    };
    let merchant = s(&m["name"])
        .or_else(|| s(&d["recipient"]["name"]))
        .or_else(|| s(&d["senderName"]))
        .or_else(|| s(&d["originator"]));
    TxnMeta {
        merchant,
        merchant_city: s(&m["city"]),
        merchant_country: s(&m["country"]),
        source_category: s(&m["category"]).or_else(|| s(&d["category"])),
        source_type: s(&d["type"]),
        external_id: s(&v["referenceNumber"]),
    }
}

/// Per-currency balance entry returned by the borderless-accounts endpoint.
pub struct BalanceInfo {
    pub currency: String,
    pub balance_id: u64,
}

/// Fetch the personal profile ID for the given API token.
pub fn fetch_profile_id(token: &str) -> Result<u64> {
    let body = ureq::get("https://api.wise.com/v1/profiles")
        .set("Authorization", &format!("Bearer {token}"))
        .call()
        .map_err(|e| anyhow::anyhow!("wise profiles error: {e}"))?
        .into_string()?;
    let profiles: serde_json::Value = serde_json::from_str(&body)?;
    let arr = profiles
        .as_array()
        .ok_or_else(|| anyhow::anyhow!("wise: profiles not an array"))?;
    for p in arr {
        if p["type"]
            .as_str()
            .map(|s| s.eq_ignore_ascii_case("personal"))
            == Some(true)
        {
            return p["id"]
                .as_u64()
                .ok_or_else(|| anyhow::anyhow!("wise: profile id missing"));
        }
    }
    bail!("wise: no personal profile found")
}

/// Fetch the borderless account ID for a profile.
pub fn fetch_borderless_id(token: &str, profile_id: u64) -> Result<u64> {
    let url = format!("https://api.wise.com/v1/borderless-accounts?profileId={profile_id}");
    let body = ureq::get(&url)
        .set("Authorization", &format!("Bearer {token}"))
        .call()
        .map_err(|e| anyhow::anyhow!("wise borderless-accounts error: {e}"))?
        .into_string()?;
    let arr: serde_json::Value = serde_json::from_str(&body)?;
    let arr = arr
        .as_array()
        .ok_or_else(|| anyhow::anyhow!("wise: borderless-accounts not an array"))?;
    arr.first()
        .ok_or_else(|| anyhow::anyhow!("wise: no borderless account found"))?["id"]
        .as_u64()
        .ok_or_else(|| anyhow::anyhow!("wise: borderless account id missing"))
}

/// Return per-currency balance IDs for every currency the profile holds.
pub fn fetch_balances(
    token: &str,
    profile_id: u64,
    borderless_id: u64,
) -> Result<Vec<BalanceInfo>> {
    let url = format!("https://api.wise.com/v1/borderless-accounts?profileId={profile_id}");
    let body = ureq::get(&url)
        .set("Authorization", &format!("Bearer {token}"))
        .call()
        .map_err(|e| anyhow::anyhow!("wise balances error: {e}"))?
        .into_string()?;
    let arr: serde_json::Value = serde_json::from_str(&body)?;
    let arr = arr
        .as_array()
        .ok_or_else(|| anyhow::anyhow!("wise: not an array"))?;

    for acct in arr {
        if acct["id"].as_u64() == Some(borderless_id) {
            if let Some(balances) = acct["balances"].as_array() {
                let result: Vec<BalanceInfo> = balances
                    .iter()
                    .filter_map(|b| {
                        let currency = b["currency"].as_str()?;
                        currency.parse::<Currency>().ok()?;
                        let balance_id = b["id"].as_u64()?;
                        Some(BalanceInfo {
                            currency: currency.to_string(),
                            balance_id,
                        })
                    })
                    .collect();
                return Ok(result);
            }
        }
    }
    Ok(vec![])
}

/// Outcome of a Wise sync
pub struct SyncResult {
    /// New transactions written to the ledger
    pub inserted: usize,
    /// What the categorize pass did afterwards
    pub stats: fin_core::classify::RunStats,
}

/// Full sync: fetch all currencies, import, then run the categorize pass.
pub fn run_sync(
    conn: &rusqlite::Connection,
    wise_token: &str,
    since: Option<&str>,
) -> Result<SyncResult> {
    let since_owned;
    let since_date = match since {
        Some(s) => s,
        None => {
            let d = chrono::Local::now() - chrono::Duration::days(365);
            since_owned = d.format("%Y-%m-%d").to_string();
            &since_owned
        }
    };
    let interval_start = format!("{since_date}T00:00:00Z");
    let interval_end = chrono::Utc::now().format("%Y-%m-%dT%H:%M:%SZ").to_string();

    let profile_id = fetch_profile_id(wise_token)?;
    let borderless_id = fetch_borderless_id(wise_token, profile_id)?;
    let balances = fetch_balances(wise_token, profile_id, borderless_id)?;

    let connector = WiseConnector::new();
    let mut total_inserted = 0usize;

    for bal in &balances {
        let currency = &bal.currency;
        let account_name = format!("Wise {currency}");
        conn.execute(
            "INSERT OR IGNORE INTO accounts(name, institution, kind, currency)
             VALUES (?1, 'Wise', 'savings', ?2)",
            rusqlite::params![account_name, currency],
        )?;
        let account_id: i64 = conn.query_row(
            "SELECT id FROM accounts WHERE name = ?1",
            [&account_name],
            |r| r.get(0),
        )?;

        let bytes = fetch_statement(
            wise_token,
            profile_id,
            bal.balance_id,
            &interval_start,
            &interval_end,
        )?;
        let filename = format!(
            "wise_{currency}_{}.json",
            chrono::Utc::now().format("%Y%m%d%H%M%S")
        );
        let result =
            fin_core::pipeline::import_file(conn, &connector, account_id, &filename, &bytes)?;
        if !result.skipped_file_already_imported {
            total_inserted += result.inserted;
        }
    }

    Ok(SyncResult {
        inserted: total_inserted,
        stats: fin_core::classify::run(conn)?,
    })
}

/// Fetch a Wise statement JSON blob for one currency balance over a date range.
/// Returns the raw response bytes to be stored as a raw import.
pub fn fetch_statement(
    token: &str,
    profile_id: u64,
    balance_id: u64,
    interval_start: &str, // RFC3339, e.g. "2025-11-01T00:00:00Z"
    interval_end: &str,
) -> Result<Vec<u8>> {
    let url = format!(
        "https://api.wise.com/v1/profiles/{profile_id}/balance-statements/{balance_id}/statement.json\
         ?intervalStart={interval_start}&intervalEnd={interval_end}&statementType=FLAT"
    );
    let body = ureq::get(&url)
        .set("Authorization", &format!("Bearer {token}"))
        .call()
        .map_err(|e| anyhow::anyhow!("wise statement error: {e}"))?
        .into_string()?;
    Ok(body.into_bytes())
}

#[cfg(test)]
mod tests {
    use super::*;
    use fin_core::pipeline;

    fn fixture() -> Vec<u8> {
        include_bytes!("../../../fixtures/wise/statement_eur.json").to_vec()
    }

    #[test]
    fn detect_statement() {
        assert!(WiseConnector::new().detect(&fixture()));
    }

    #[test]
    fn balances_end_of_day() {
        let b = WiseConnector::new().balances(&fixture()).unwrap();
        let get = |d: &str| b.iter().find(|p| p.date == d).map(|p| p.balance_minor);
        assert_eq!(get("2026-10-01"), Some(63642));
        assert_eq!(get("2026-10-07"), Some(61452));
        assert_eq!(get("2026-10-31"), Some(57179));
        assert_eq!(b.len(), 9);
    }

    #[test]
    fn statement_golden() {
        let c = WiseConnector::new();
        let txns: Vec<pipeline::NewTransaction> = c
            .parse(&fixture())
            .unwrap()
            .iter()
            .filter_map(|r| c.normalize(r).unwrap())
            .collect();
        insta::assert_debug_snapshot!(txns);
    }
}
