use crate::money::{Currency, Money};
use anyhow::Result;
use rusqlite::Connection;
use sha2::{Digest, Sha256};
use std::str::FromStr;

/// One raw row from a source file: row index + JSON payload.
#[derive(Debug, Clone)]
pub struct RawRow {
    pub row_index: usize,
    pub payload: String, // arbitrary JSON — connector-defined
}

/// Ready-to-insert transaction, produced by a connector's normalize step.
#[derive(Debug, Clone)]
pub struct NewTransaction {
    pub posted_date: String, // YYYY-MM-DD
    pub amount_minor: i64,
    pub currency: Currency,
    pub description_raw: String,
    pub fingerprint: String,
    pub meta: TxnMeta,
}

/// Optional structured data a connector can pull out of its source row.
/// None of it is part of the fingerprint, so connectors can add fields later without dupes.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct TxnMeta {
    /// Cleaned merchant or counterparty name
    pub merchant: Option<String>,
    /// Merchant city as the source reports it
    pub merchant_city: Option<String>,
    /// ISO 3166 alpha-2 country
    pub merchant_country: Option<String>,
    /// Source's own category (Wise MCC text, Plaid PFC detailed)
    pub source_category: Option<String>,
    /// Source's transaction type (CARD, CONVERSION, E-TRANSFER, ZELLE)
    pub source_type: Option<String>,
    /// Source's stable id for the transaction (Wise referenceNumber, Plaid transaction_id)
    pub external_id: Option<String>,
}

/// End-of-day balance a source reports for the account it was imported into
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BalancePoint {
    /// YYYY-MM-DD, the balance includes every transaction posted on or before this date
    pub date: String,
    /// Balance in minor units, same sign convention as transactions
    pub balance_minor: i64,
}

#[derive(Debug, Default)]
pub struct ImportResult {
    pub inserted: usize,
    pub skipped_duplicate: usize,
    pub skipped_file_already_imported: bool,
}

/// Trait every bank connector must implement.
pub trait Connector: Send + Sync {
    fn id(&self) -> &'static str;
    /// Return true if these bytes look like this connector's format.
    fn detect(&self, bytes: &[u8]) -> bool;
    /// Turn raw bytes into a list of RawRows (one per CSV row, etc.)
    fn parse(&self, bytes: &[u8]) -> Result<Vec<RawRow>>;
    /// Normalize one RawRow into a NewTransaction.
    /// Returns None to skip (e.g. header row or unrecognized line).
    fn normalize(&self, raw: &RawRow) -> Result<Option<NewTransaction>>;
    /// End-of-day balances the file reports, if the source has any. Most CSVs do not.
    fn balances(&self, _bytes: &[u8]) -> Result<Vec<BalancePoint>> {
        Ok(Vec::new())
    }
    /// Source ids this file withdraws. A corrected transaction is withdrawn and sent again in
    /// the same file. Most sources never do this.
    fn retracted(&self, _bytes: &[u8]) -> Result<Vec<String>> {
        Ok(Vec::new())
    }
}

/// Save a file's reported balances, a later import wins for the same day
fn store_balances(
    conn: &Connection,
    connector: &dyn Connector,
    account_id: i64,
    raw_import_id: i64,
    bytes: &[u8],
) -> Result<()> {
    for b in connector.balances(bytes)? {
        conn.execute(
            "INSERT OR REPLACE INTO statement_balances(account_id, date, balance_minor, raw_import_id)
             VALUES (?1, ?2, ?3, ?4)",
            rusqlite::params![account_id, b.date, b.balance_minor, raw_import_id],
        )?;
    }
    Ok(())
}

/// Delete the transactions a file withdraws. The raw rows stay, so rebuild gives the same result
fn retract(conn: &Connection, account_id: i64, ids: &[String]) -> Result<()> {
    for id in ids {
        let mut stmt = conn.prepare_cached(
            "SELECT id, transfer_group_id FROM transactions WHERE account_id = ?1 AND external_id = ?2",
        )?;
        let rows: Vec<(i64, Option<i64>)> = stmt
            .query_map(rusqlite::params![account_id, id], |r| {
                Ok((r.get(0)?, r.get(1)?))
            })?
            .collect::<rusqlite::Result<_>>()?;
        for (txn, group) in rows {
            /* The other side of a transfer goes back to being unmatched */
            conn.execute(
                "UPDATE transactions SET transfer_group_id = NULL, category_id = NULL,
                     category_source = NULL WHERE transfer_group_id = ?1",
                [group],
            )?;
            conn.execute(
                "UPDATE transactions SET refund_of_id = NULL WHERE refund_of_id = ?1",
                [txn],
            )?;
            conn.execute("DELETE FROM splits WHERE transaction_id = ?1", [txn])?;
            conn.execute(
                "DELETE FROM transaction_tags WHERE transaction_id = ?1",
                [txn],
            )?;
            conn.execute("DELETE FROM transactions WHERE id = ?1", [txn])?;
        }
    }
    Ok(())
}

/// Hash bytes → hex string.
pub fn sha256_hex(bytes: &[u8]) -> String {
    let mut h = Sha256::new();
    h.update(bytes);
    format!("{:x}", h.finalize())
}

/// Build a transaction fingerprint.
/// occurrence_index distinguishes genuinely identical same-day rows within one import.
pub fn fingerprint(
    account_id: i64,
    posted_date: &str,
    amount_minor: i64,
    normalized_desc: &str,
    occurrence_index: usize,
) -> String {
    let mut h = Sha256::new();
    h.update(account_id.to_le_bytes());
    h.update(posted_date.as_bytes());
    h.update(amount_minor.to_le_bytes());
    h.update(normalized_desc.as_bytes());
    h.update(occurrence_index.to_le_bytes());
    format!("{:x}", h.finalize())
}

/// Run `f` inside a savepoint, so a failure leaves the ledger exactly as it was
fn atomic<T>(conn: &Connection, f: impl FnOnce() -> Result<T>) -> Result<T> {
    conn.execute_batch("SAVEPOINT pipeline")?;
    match f() {
        Ok(v) => {
            conn.execute_batch("RELEASE pipeline")?;
            Ok(v)
        }
        Err(e) => {
            conn.execute_batch("ROLLBACK TO pipeline; RELEASE pipeline")?;
            Err(e)
        }
    }
}

/// Full import pipeline, store raw file, parse, normalize, dedupe, insert.
/// All or nothing, a file that fails to parse is not recorded and can be retried.
pub fn import_file(
    conn: &Connection,
    connector: &dyn Connector,
    account_id: i64,
    filename: &str,
    bytes: &[u8],
) -> Result<ImportResult> {
    atomic(conn, || {
        import_rows(conn, connector, account_id, filename, bytes)
    })
}

fn import_rows(
    conn: &Connection,
    connector: &dyn Connector,
    account_id: i64,
    filename: &str,
    bytes: &[u8],
) -> Result<ImportResult> {
    let mut result = ImportResult::default();
    let sha = sha256_hex(bytes);

    // Check if this exact file was already imported.
    let already: bool = conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM raw_imports WHERE sha256 = ?1)",
        [&sha],
        |r| r.get(0),
    )?;
    if already {
        result.skipped_file_already_imported = true;
        return Ok(result);
    }

    // Store raw file.
    conn.execute(
        "INSERT INTO raw_imports(connector, account_id, filename, sha256, bytes)
         VALUES (?1, ?2, ?3, ?4, ?5)",
        rusqlite::params![connector.id(), account_id, filename, sha, bytes],
    )?;
    let raw_import_id = conn.last_insert_rowid();
    store_balances(conn, connector, account_id, raw_import_id, bytes)?;

    let retracted = connector.retracted(bytes)?;
    let labels = if retracted.is_empty() {
        Vec::new()
    } else {
        crate::classify::capture_overrides(conn, |_, _| None)?
    };
    retract(conn, account_id, &retracted)?;

    // Parse.
    let rows = connector.parse(bytes)?;

    // Store raw rows + normalize.
    let mut new_txns: Vec<(i64, NewTransaction)> = Vec::new(); // (raw_row_id, txn)
    for row in &rows {
        let payload = &row.payload;
        conn.execute(
            "INSERT INTO raw_rows(raw_import_id, row_index, payload) VALUES (?1, ?2, ?3)",
            rusqlite::params![raw_import_id, row.row_index as i64, payload],
        )?;
        let raw_row_id = conn.last_insert_rowid();

        if let Some(txn) = connector.normalize(row)? {
            new_txns.push((raw_row_id, txn));
        }
    }

    // Assign occurrence_index per (date, amount, normalized_desc) group, then insert.
    // We track counts in-memory across this batch only; existing DB rows already
    // have their own fingerprints, so the UNIQUE constraint handles cross-import dedup.
    use std::collections::HashMap;
    let mut occurrence_counts: HashMap<(String, i64, String), usize> = HashMap::new();

    for (raw_row_id, txn) in new_txns {
        let key = (
            txn.posted_date.clone(),
            txn.amount_minor,
            normalize_description(&txn.description_raw),
        );
        let occ = occurrence_counts.entry(key.clone()).or_insert(0);
        let fp = fingerprint(account_id, &txn.posted_date, txn.amount_minor, &key.2, *occ);
        *occ += 1;

        let res = insert_transaction(conn, account_id, raw_row_id, &txn, &fp)?;
        if res == 1 {
            result.inserted += 1;
        } else {
            result.skipped_duplicate += 1;
        }
    }
    crate::classify::rekey_overrides(conn, &labels)?;

    Ok(result)
}

/// Insert one normalized transaction, skipping it if the fingerprint already exists.
/// Returns the number of rows inserted (0 or 1).
fn insert_transaction(
    conn: &Connection,
    account_id: i64,
    raw_row_id: i64,
    txn: &NewTransaction,
    fp: &str,
) -> Result<usize> {
    let m = &txn.meta;

    /* Sources rewrite descriptions after settlement (Wise merchant text), so a stable source id
    with the same amount is the same transaction even when the fingerprint differs */
    if let Some(ext) = &m.external_id {
        let seen: bool = conn.query_row(
            "SELECT EXISTS(SELECT 1 FROM transactions
                           WHERE account_id = ?1 AND external_id = ?2 AND amount_minor = ?3)",
            rusqlite::params![account_id, ext, txn.amount_minor],
            |r| r.get(0),
        )?;
        if seen {
            return Ok(0);
        }
    }
    let merchant_key =
        crate::merchant::merchant_key(m.merchant.as_deref().unwrap_or(&txn.description_raw));
    let n = conn.execute(
        "INSERT OR IGNORE INTO transactions
         (account_id, raw_row_id, posted_date, amount_minor, currency, description_raw,
          fingerprint, merchant, merchant_key, merchant_city, merchant_country,
          source_category, source_type, external_id)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14)",
        rusqlite::params![
            account_id,
            raw_row_id,
            txn.posted_date,
            txn.amount_minor,
            txn.currency.to_string(),
            txn.description_raw,
            fp,
            m.merchant,
            merchant_key,
            m.merchant_city,
            m.merchant_country,
            m.source_category,
            m.source_type,
            m.external_id,
        ],
    )?;
    Ok(n)
}

/// Normalize a description for fingerprinting: lowercase, collapse whitespace.
pub fn normalize_description(s: &str) -> String {
    s.split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase()
}

/// Parse a decimal amount string from CIBC CSV into minor units.
/// Returns None if the field is empty.
pub fn parse_amount_opt(s: &str, currency: Currency) -> Result<Option<i64>> {
    let s = s.trim();
    if s.is_empty() {
        return Ok(None);
    }
    let m = Money::from_decimal_str(s, currency)
        .map_err(|e| anyhow::anyhow!("bad amount {:?}: {}", s, e))?;
    Ok(Some(m.amount_minor))
}

pub fn parse_currency(s: &str) -> Result<Currency> {
    Currency::from_str(s).map_err(|e| anyhow::anyhow!("{}", e))
}

/// Wipe derived tables (raw_rows, transactions, splits) and replay every
/// raw_import through the pipeline. The connector lookup is provided by the
/// caller so fin_core stays decoupled from the importers crate.
/// All or nothing, a failed rebuild keeps the old ledger.
pub fn rebuild<F>(conn: &Connection, connector_lookup: F) -> Result<RebuildResult>
where
    F: Fn(&str) -> Option<Box<dyn Connector>>,
{
    atomic(conn, || replay(conn, connector_lookup))
}

fn replay<F>(conn: &Connection, connector_lookup: F) -> Result<RebuildResult>
where
    F: Fn(&str) -> Option<Box<dyn Connector>>,
{
    let labels = crate::classify::capture_overrides(conn, |connector, payload| {
        let c = connector_lookup(connector)?;
        let raw = RawRow {
            row_index: 0,
            payload: payload.to_owned(),
        };
        c.normalize(&raw).ok().flatten()?.meta.external_id
    })?;
    conn.execute_batch(
        "DELETE FROM splits; DELETE FROM transactions; DELETE FROM raw_rows;
         DELETE FROM statement_balances;",
    )?;

    // Load all raw imports.
    struct RawImport {
        id: i64,
        connector: String,
        account_id: i64,
        bytes: Vec<u8>,
    }
    let mut stmt =
        conn.prepare("SELECT id, connector, account_id, bytes FROM raw_imports ORDER BY id")?;
    let imports: Vec<RawImport> = stmt
        .query_map([], |r| {
            Ok(RawImport {
                id: r.get(0)?,
                connector: r.get(1)?,
                account_id: r.get(2)?,
                bytes: r.get(3)?,
            })
        })?
        .collect::<rusqlite::Result<_>>()?;

    let mut result = RebuildResult::default();
    for imp in imports {
        let c = connector_lookup(&imp.connector).ok_or_else(|| {
            anyhow::anyhow!(
                "unknown connector {:?} in raw_imports id={}",
                imp.connector,
                imp.id
            )
        })?;

        store_balances(conn, c.as_ref(), imp.account_id, imp.id, &imp.bytes)?;
        retract(conn, imp.account_id, &c.retracted(&imp.bytes)?)?;

        // Re-parse into raw_rows.
        let rows = c.parse(&imp.bytes)?;
        for row in &rows {
            conn.execute(
                "INSERT INTO raw_rows(raw_import_id, row_index, payload) VALUES (?1, ?2, ?3)",
                rusqlite::params![imp.id, row.row_index as i64, row.payload],
            )?;
        }

        // Normalize + insert transactions.
        let mut occurrence_counts: std::collections::HashMap<(String, i64, String), usize> =
            std::collections::HashMap::new();

        for row in &rows {
            if let Some(txn) = c.normalize(row)? {
                let key = (
                    txn.posted_date.clone(),
                    txn.amount_minor,
                    normalize_description(&txn.description_raw),
                );
                let raw_row_id: i64 = conn.query_row(
                    "SELECT id FROM raw_rows WHERE raw_import_id=?1 AND row_index=?2",
                    rusqlite::params![imp.id, row.row_index as i64],
                    |r| r.get(0),
                )?;
                let occ = occurrence_counts.entry(key.clone()).or_insert(0);
                let fp = fingerprint(
                    imp.account_id,
                    &txn.posted_date,
                    txn.amount_minor,
                    &key.2,
                    *occ,
                );
                *occ += 1;
                result.inserted += insert_transaction(conn, imp.account_id, raw_row_id, &txn, &fp)?;
            }
        }
    }
    result.labels_moved = crate::classify::rekey_overrides(conn, &labels)?;
    Ok(result)
}

#[derive(Debug, Default)]
pub struct RebuildResult {
    pub inserted: usize,
    /// Hand labels moved to a new fingerprint because their old row no longer exists
    pub labels_moved: usize,
}
