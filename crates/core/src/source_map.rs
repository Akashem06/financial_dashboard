/************************************************************************************************
 * @file   source_map.rs
 *
 * @brief  Map connector categories (Wise MCC text, Plaid PFC, row types) to fin categories
 *
 * @date   2026-12-18
 * @author Aryan Kashem
 ************************************************************************************************/
//! Map connector categories (Wise MCC text, Plaid PFC, row types) to fin categories

use anyhow::{anyhow, Result};
use rusqlite::Connection;
use serde::Serialize;
use std::collections::HashMap;

/// Prefix for source map keys built from the row type instead of a category
pub const TYPE_PREFIX: &str = "type:";

/// MCC description keywords, first match wins. Lowercase, matched with `contains`.
/// Specific phrases sit above generic ones ("miscellaneous food" before "store").
const MCC_KEYWORDS: &[(&str, &str)] = &[
    ("miscellaneous food", "Groceries"),
    ("grocery", "Groceries"),
    ("supermarket", "Groceries"),
    ("dairy", "Groceries"),
    ("candy", "Groceries"),
    ("meat", "Groceries"),
    ("convenience", "Groceries"),
    ("fast food", "Restaurants"),
    ("eating places", "Restaurants"),
    ("restaurant", "Restaurants"),
    ("bars, cocktail", "Restaurants"),
    ("drinking places", "Restaurants"),
    ("bakeries", "Restaurants"),
    ("caterers", "Restaurants"),
    ("coffee", "Restaurants"),
    ("sporting goods", "Shopping"),
    ("membership clubs", "Health"),
    ("railway", "Transport"),
    ("bus lines", "Transport"),
    ("commuter", "Transport"),
    ("transportation", "Transport"),
    ("taxicab", "Transport"),
    ("limousine", "Transport"),
    ("parking", "Transport"),
    ("toll", "Transport"),
    ("service station", "Transport"),
    ("fuel", "Transport"),
    ("ferries", "Transport"),
    ("airline", "Travel"),
    ("air carrier", "Travel"),
    ("airways", "Travel"),
    ("ryanair", "Travel"),
    ("iberia", "Travel"),
    ("klm", "Travel"),
    ("easyjet", "Travel"),
    ("vueling", "Travel"),
    ("lodging", "Travel"),
    ("hotel", "Travel"),
    ("travel agenc", "Travel"),
    ("tour operator", "Travel"),
    ("tourist", "Travel"),
    ("museum", "Travel"),
    ("theatrical", "Travel"),
    ("bands, orchestras", "Travel"),
    ("motion picture", "Travel"),
    ("amusement", "Travel"),
    ("recreation", "Travel"),
    ("bowling", "Travel"),
    ("telecommunication", "Subscriptions"),
    ("digital goods", "Subscriptions"),
    ("computer software", "Subscriptions"),
    ("computer network", "Subscriptions"),
    ("cable", "Subscriptions"),
    ("streaming", "Subscriptions"),
    ("drug", "Health"),
    ("pharmac", "Health"),
    ("medical", "Health"),
    ("dental", "Health"),
    ("doctor", "Health"),
    ("optician", "Health"),
    ("hospital", "Health"),
    ("barber", "Health"),
    ("beauty", "Health"),
    ("health", "Health"),
    ("college", "Education"),
    ("universit", "Education"),
    ("schools", "Education"),
    ("educational", "Education"),
    ("financial institut", "Fees"),
    ("government", "Other"),
    ("professional services", "Other"),
    ("business services", "Other"),
    ("postal", "Other"),
    ("courier", "Other"),
    ("clothing", "Shopping"),
    ("shoe", "Shopping"),
    ("department store", "Shopping"),
    ("variety", "Shopping"),
    ("discount", "Shopping"),
    ("hardware", "Shopping"),
    ("furniture", "Shopping"),
    ("home f", "Shopping"),
    ("electronics", "Shopping"),
    ("gift", "Shopping"),
    ("souvenir", "Shopping"),
    ("cosmetic", "Shopping"),
    ("artist supply", "Shopping"),
    ("craft", "Shopping"),
    ("book", "Shopping"),
    ("stationery", "Shopping"),
    ("jewelry", "Shopping"),
    ("florist", "Shopping"),
    ("toy", "Shopping"),
    ("hobby", "Shopping"),
    ("miscellaneous and special", "Shopping"),
    ("retail", "Shopping"),
    ("stores", "Shopping"),
];

/// Plaid PFC detailed prefixes, first match wins
const PLAID_PFC: &[(&str, &str)] = &[
    ("FOOD_AND_DRINK_GROCERIES", "Groceries"),
    ("FOOD_AND_DRINK", "Restaurants"),
    ("TRANSPORTATION", "Transport"),
    ("TRAVEL", "Travel"),
    ("RENT_AND_UTILITIES_RENT", "Rent"),
    ("RENT_AND_UTILITIES", "Subscriptions"),
    ("GENERAL_MERCHANDISE", "Shopping"),
    ("HOME_IMPROVEMENT", "Shopping"),
    ("PERSONAL_CARE", "Health"),
    ("MEDICAL", "Health"),
    ("ENTERTAINMENT", "Travel"),
    ("LOAN_PAYMENTS", "Transfer"),
    ("TRANSFER_IN", "Transfer"),
    ("TRANSFER_OUT", "Transfer"),
    ("INCOME", "Income"),
    ("BANK_FEES", "Fees"),
    ("GENERAL_SERVICES_EDUCATION", "Education"),
    ("GENERAL_SERVICES", "Other"),
    ("GOVERNMENT_AND_NON_PROFIT", "Other"),
];

/// Row types that settle the category on their own, for any source
const TYPE_DEFAULTS: &[(&str, &str)] = &[
    ("CONVERSION", "Transfer"),
    ("MONEY_ADDED", "Transfer"),
    ("PAYMENT", "Transfer"),
    ("TRANSFER", "Transfer"),
    ("INTEREST", "Fees"),
    ("FEE", "Fees"),
];

/// Built-in default for a source key, before any user edit
pub fn default_category(source: &str, key: &str) -> Option<&'static str> {
    if let Some(t) = key.strip_prefix(TYPE_PREFIX) {
        return TYPE_DEFAULTS.iter().find(|(k, _)| *k == t).map(|(_, c)| *c);
    }
    if source == "plaid" {
        return PLAID_PFC
            .iter()
            .find(|(p, _)| key.starts_with(p))
            .map(|(_, c)| *c);
    }
    let lower = key.to_lowercase();
    MCC_KEYWORDS
        .iter()
        .find(|(k, _)| lower.contains(k))
        .map(|(_, c)| *c)
}

/// Lookup key for a row, its source category when present, else its type
pub fn row_key(source_category: Option<&str>, source_type: Option<&str>) -> Option<String> {
    source_category
        .map(str::to_owned)
        .or_else(|| source_type.map(|t| format!("{TYPE_PREFIX}{t}")))
}

/// User edits plus defaults, loaded once per categorize pass
pub struct SourceMap {
    user: HashMap<(String, String), i64>,
    category_ids: HashMap<String, i64>,
}

impl SourceMap {
    /// Load user edits and category ids from the ledger
    pub fn load(conn: &Connection) -> Result<Self> {
        let mut stmt =
            conn.prepare("SELECT source, source_category, category_id FROM source_category_map")?;
        let user = stmt
            .query_map([], |r| Ok(((r.get(0)?, r.get(1)?), r.get(2)?)))?
            .collect::<rusqlite::Result<_>>()?;
        let mut stmt = conn.prepare("SELECT COALESCE(builtin, name), id FROM categories")?;
        let category_ids = stmt
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
            .collect::<rusqlite::Result<_>>()?;
        Ok(Self { user, category_ids })
    }

    /// Category id for a row, user edit first, then the built-in default.
    /// Falls back to the type key when the source category has no mapping.
    pub fn resolve(
        &self,
        source: &str,
        source_category: Option<&str>,
        source_type: Option<&str>,
    ) -> Option<i64> {
        let keys = [
            source_category.map(str::to_owned),
            source_type.map(|t| format!("{TYPE_PREFIX}{t}")),
        ];
        keys.into_iter().flatten().find_map(|key| {
            if let Some(id) = self.user.get(&(source.to_owned(), key.clone())) {
                return Some(*id);
            }
            default_category(source, &key).and_then(|name| self.category_ids.get(name).copied())
        })
    }
}

/// One source key seen in the ledger and where it maps today
#[derive(Debug, Serialize)]
pub struct SourceKeyUsage {
    pub source: String,
    pub key: String,
    pub tx_count: i64,
    pub category: Option<String>,
    pub is_user_edit: bool,
}

/// Every source key in the ledger with its row count and current mapping
pub fn usage(conn: &Connection) -> Result<Vec<SourceKeyUsage>> {
    let map = SourceMap::load(conn)?;
    let names: HashMap<i64, String> = map
        .category_ids
        .iter()
        .map(|(n, id)| (*id, n.clone()))
        .collect();
    let mut stmt = conn.prepare(
        "SELECT ri.connector, t.source_category, t.source_type, COUNT(*)
         FROM transactions t
         JOIN raw_rows rr ON rr.id = t.raw_row_id
         JOIN raw_imports ri ON ri.id = rr.raw_import_id
         WHERE t.source_category IS NOT NULL OR t.source_type IS NOT NULL
         GROUP BY 1, 2, 3 ORDER BY 4 DESC",
    )?;
    let rows: Vec<(String, Option<String>, Option<String>, i64)> = stmt
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))?
        .collect::<rusqlite::Result<_>>()?;

    /* Group by (source, key), card rows share a key across many types */
    let mut out: Vec<SourceKeyUsage> = Vec::new();
    for (source, cat, typ, n) in rows {
        let Some(key) = row_key(cat.as_deref(), typ.as_deref()) else {
            continue;
        };
        if let Some(u) = out.iter_mut().find(|u| u.source == source && u.key == key) {
            u.tx_count += n;
            continue;
        }
        let is_user_edit = map.user.contains_key(&(source.clone(), key.clone()));
        let category = map
            .resolve(&source, cat.as_deref(), typ.as_deref())
            .and_then(|id| names.get(&id).cloned());
        out.push(SourceKeyUsage {
            source,
            key,
            tx_count: n,
            category,
            is_user_edit,
        });
    }
    Ok(out)
}

/// Save a user mapping for a source key, `None` removes the edit so the default applies
pub fn set(conn: &Connection, source: &str, key: &str, category: Option<&str>) -> Result<()> {
    match category {
        Some(name) => {
            let id: i64 = conn
                .query_row("SELECT id FROM categories WHERE name = ?1", [name], |r| {
                    r.get(0)
                })
                .map_err(|_| anyhow!("unknown category {name:?}"))?;
            conn.execute(
                "INSERT OR REPLACE INTO source_category_map(source, source_category, category_id)
                 VALUES (?1, ?2, ?3)",
                rusqlite::params![source, key, id],
            )?;
        }
        None => {
            conn.execute(
                "DELETE FROM source_category_map WHERE source = ?1 AND source_category = ?2",
                [source, key],
            )?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mcc_defaults() {
        let d = |k| default_category("wise", k);
        assert_eq!(d("Grocery Stores, Supermarkets"), Some("Groceries"));
        assert_eq!(d("Miscellaneous Food Stores Conven"), Some("Groceries"));
        assert_eq!(d("Fast Food Restaurants"), Some("Restaurants"));
        assert_eq!(d("Transportation Suburban and Loca"), Some("Transport"));
        assert_eq!(d("Book Stores"), Some("Shopping"));
        assert_eq!(d("Computer Software Stores"), Some("Subscriptions"));
        assert_eq!(d("6011 Z Member Financial Institut"), Some("Fees"));
        assert_eq!(d("Something Unheard Of"), None);
    }

    #[test]
    fn plaid_and_type_defaults() {
        assert_eq!(
            default_category("plaid", "FOOD_AND_DRINK_GROCERIES"),
            Some("Groceries")
        );
        assert_eq!(
            default_category("plaid", "FOOD_AND_DRINK_FAST_FOOD"),
            Some("Restaurants")
        );
        assert_eq!(
            default_category("wise", "type:CONVERSION"),
            Some("Transfer")
        );
        assert_eq!(default_category("wise", "type:CARD"), None);
    }
}
