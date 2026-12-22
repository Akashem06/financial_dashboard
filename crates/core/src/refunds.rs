/************************************************************************************************
 * @file   refunds.rs
 *
 * @brief  Link refunds to their purchase so they net out of spending, not count as income
 *
 * @date   2026-12-18
 * @author Aryan Kashem
 ************************************************************************************************/
//! Link refunds to their purchase so they net out of spending, not count as income

use anyhow::Result;
use rusqlite::{Connection, OptionalExtension};

/// How far back a refund can reach for its purchase, in days
const REFUND_WINDOW_DAYS: i64 = 60;

/// Row types where money in is a person or bank paying you, never a merchant refund
const NOT_REFUND_TYPES: &str =
    "'E-TRANSFER','ZELLE','TRANSFER','EFT','DEPOSIT','CONVERSION','MONEY_ADDED','PAYMENT'";

/// Find the purchase behind every positive non-transfer row and link it.
///
/// - Same account and same `external_id` (Wise reuses the card reference for the refund)
/// - Else same account and merchant key, purchase within the window before, purchase at
///   least as large, purchase category is an expense
///
/// The refund takes the purchase category unless you labeled it by hand. Returns links made.
pub fn link_refunds(conn: &Connection) -> Result<usize> {
    let sql = format!(
        "SELECT id, account_id, posted_date, amount_minor, external_id, merchant_key,
                category_source
         FROM transactions
         WHERE amount_minor > 0 AND transfer_group_id IS NULL
           AND COALESCE(source_type, '') NOT IN ({NOT_REFUND_TYPES})"
    );
    let mut stmt = conn.prepare(&sql)?;
    type Cand = (
        i64,
        i64,
        String,
        i64,
        Option<String>,
        Option<String>,
        Option<String>,
    );
    let cands: Vec<Cand> = stmt
        .query_map([], |r| {
            Ok((
                r.get(0)?,
                r.get(1)?,
                r.get(2)?,
                r.get(3)?,
                r.get(4)?,
                r.get(5)?,
                r.get(6)?,
            ))
        })?
        .collect::<rusqlite::Result<_>>()?;

    let mut linked = 0;
    for (id, account, date, amount, ext, key, source) in cands {
        let by_ref = match &ext {
            Some(e) => conn
                .query_row(
                    "SELECT id, category_id FROM transactions
                     WHERE account_id = ?1 AND external_id = ?2 AND amount_minor <= -?3
                     ORDER BY posted_date DESC LIMIT 1",
                    rusqlite::params![account, e, amount],
                    |r| Ok((r.get::<_, i64>(0)?, r.get::<_, Option<i64>>(1)?)),
                )
                .optional()?,
            None => None,
        };
        let purchase = match (by_ref, key.as_deref()) {
            (Some(p), _) => Some(p),
            (None, Some(k)) if !k.is_empty() => conn
                .query_row(
                    "SELECT t.id, t.category_id FROM transactions t
                     JOIN categories c ON c.id = t.category_id
                     WHERE t.account_id = ?1 AND t.merchant_key = ?2 AND t.amount_minor <= -?3
                       AND c.kind = 'expense'
                       AND julianday(?4) - julianday(t.posted_date) BETWEEN 0 AND ?5
                     ORDER BY t.posted_date DESC LIMIT 1",
                    rusqlite::params![account, k, amount, date, REFUND_WINDOW_DAYS],
                    |r| Ok((r.get(0)?, r.get(1)?)),
                )
                .optional()?,
            _ => None,
        };
        let Some((purchase_id, purchase_cat)) = purchase else {
            continue;
        };

        if source.as_deref() == Some("override") || purchase_cat.is_none() {
            conn.execute(
                "UPDATE transactions SET refund_of_id = ?1 WHERE id = ?2",
                rusqlite::params![purchase_id, id],
            )?;
        } else {
            conn.execute(
                "UPDATE transactions SET refund_of_id = ?1, category_id = ?2,
                     category_source = 'refund', category_confidence = NULL,
                     suggested_category_id = NULL
                 WHERE id = ?3",
                rusqlite::params![purchase_id, purchase_cat, id],
            )?;
        }
        linked += 1;
    }
    Ok(linked)
}
