/************************************************************************************************
 * @file   classify.rs
 *
 * @brief  Categorize pass (overrides, rules, memory, source map, model) + review queue
 *
 * @date   2026-12-18
 * @author Aryan Kashem
 ************************************************************************************************/
//! Categorize pass (overrides, rules, memory, source map, model) + review queue

use crate::categorize::apply_rules;
use crate::learn::{MerchantMemory, NaiveBayes, Prediction, TxnFeatures};
use crate::merchant::merchant_key;
use crate::source_map::SourceMap;
use anyhow::{anyhow, Result};
use rusqlite::{Connection, OptionalExtension};
use serde::Serialize;

/// Setting key for the auto-apply confidence threshold
pub const THRESHOLD_KEY: &str = "learn.auto_threshold";

/// Default auto-apply threshold, the owner tunes it from `fin categorize eval`
pub const DEFAULT_THRESHOLD: f64 = 0.8;

/// What one categorize pass did
#[derive(Debug, Default, Serialize)]
pub struct RunStats {
    /// Rows set from your hand labels
    pub overrides: usize,
    /// Rows matched by a rule
    pub rules: usize,
    /// Rows set from your past labels for the same merchant
    pub memory: usize,
    /// Rows set from the connector's own category
    pub source_map: usize,
    /// Rows set by the model above the threshold
    pub learned: usize,
    /// Rows left with a below-threshold suggestion
    pub suggested: usize,
    /// Rows with no category after the pass
    pub uncategorized: usize,
    /// Transfer legs newly matched
    pub transfers: usize,
    /// Refunds linked to their purchase
    pub refunds: usize,
}

/// How a prediction was made, stored in `transactions.category_source`
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Stage {
    Memory,
    SourceMap,
    Learned,
}

impl Stage {
    fn as_str(self) -> &'static str {
        match self {
            Stage::Memory => "memory",
            Stage::SourceMap => "source_map",
            Stage::Learned => "learned",
        }
    }
}

/// One transaction as the classifier sees it
struct Row {
    id: i64,
    source: String,
    feats: TxnFeatures,
    category_id: Option<i64>,
    category_source: Option<String>,
}

impl Row {
    fn tokens(&self) -> Vec<String> {
        self.feats.tokens()
    }
}

/// Memory, source map and Naive Bayes, trained from the labeled rows
struct Model {
    memory: MerchantMemory,
    map: SourceMap,
    nb: NaiveBayes,
}

impl Model {
    /// Train memory from hand labels, NB from hand, rule and source map labels
    fn train(conn: &Connection, rows: &[Row]) -> Result<Self> {
        let mut memory = MerchantMemory::default();
        let mut nb = NaiveBayes::default();
        let map = SourceMap::load(conn)?;
        for r in rows {
            let (Some(cat), Some(src)) = (r.category_id, r.category_source.as_deref()) else {
                continue;
            };
            if src == "override" {
                memory.update(&r.feats.merchant_key, cat, 1);
            }
            if matches!(src, "override" | "rule" | "source_map") {
                nb.update(&r.tokens(), cat, 1);
            }
        }
        Ok(Self { memory, map, nb })
    }

    /// Memory first, then the connector's category. These never need a threshold.
    fn classify_fixed(&self, r: &Row) -> Option<(Stage, Prediction)> {
        if let Some(p) = self.memory.predict(&r.feats.merchant_key) {
            return Some((Stage::Memory, p));
        }
        self.map
            .resolve(
                &r.source,
                r.feats.source_category.as_deref(),
                r.feats.source_type.as_deref(),
            )
            .map(|id| {
                (
                    Stage::SourceMap,
                    Prediction {
                        category_id: id,
                        confidence: 1.0,
                    },
                )
            })
    }
}

/// Run the whole categorize pass. Idempotent, safe to call after every import or label.
///
/// Step 1, clear every derived category (hand labels and transfer pairs stay)
/// Step 2, hand labels, then rules
/// Step 3, merchant memory and source map on what is left
/// Step 4, Naive Bayes trained on everything labeled so far, auto-apply above threshold
/// Step 5, transfer pairing and refund linking
pub fn run(conn: &Connection) -> Result<RunStats> {
    let tx = conn.unchecked_transaction()?;
    let mut stats = RunStats::default();

    backfill_merchant_keys(&tx)?;
    tx.execute_batch(
        "UPDATE transactions SET category_id = NULL, category_rule_id = NULL,
             category_source = NULL, category_confidence = NULL,
             suggested_category_id = NULL, refund_of_id = NULL
         WHERE transfer_group_id IS NULL;
         UPDATE transactions SET suggested_category_id = NULL, refund_of_id = NULL;",
    )?;
    stats.overrides = apply_overrides(&tx)?;
    stats.rules = apply_rules(&tx)?;

    let mut rows = load_rows(&tx)?;
    let model = Model::train(&tx, &rows)?;
    for r in rows.iter_mut().filter(|r| r.category_id.is_none()) {
        if let Some((stage, p)) = model.classify_fixed(r) {
            set_category(&tx, r.id, stage, p)?;
            r.category_id = Some(p.category_id);
            r.category_source = Some(stage.as_str().to_owned());
            match stage {
                Stage::Memory => stats.memory += 1,
                _ => stats.source_map += 1,
            }
        }
    }

    let threshold = auto_threshold(&tx)?;
    let model = Model::train(&tx, &rows)?;
    for r in rows.iter().filter(|r| r.category_id.is_none()) {
        match model.nb.predict(&r.tokens()) {
            Some(p) if p.confidence >= threshold => {
                set_category(&tx, r.id, Stage::Learned, p)?;
                stats.learned += 1;
            }
            Some(p) => {
                tx.execute(
                    "UPDATE transactions SET suggested_category_id = ?1, category_confidence = ?2
                     WHERE id = ?3",
                    rusqlite::params![p.category_id, p.confidence, r.id],
                )?;
                stats.suggested += 1;
            }
            None => {}
        }
    }

    stats.transfers = crate::transfers::detect_transfers(&tx)?;
    stats.refunds = crate::refunds::link_refunds(&tx)?;
    stats.uncategorized = tx.query_row(
        "SELECT COUNT(*) FROM transactions WHERE category_id IS NULL",
        [],
        |r| r.get::<_, i64>(0),
    )? as usize;
    tx.commit()?;
    Ok(stats)
}

/// Rows imported before merchant keys existed fall back to a key from the description
fn backfill_merchant_keys(conn: &Connection) -> Result<()> {
    let mut stmt = conn.prepare(
        "SELECT id, COALESCE(merchant, description_raw) FROM transactions WHERE merchant_key IS NULL",
    )?;
    let rows: Vec<(i64, String)> = stmt
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect::<rusqlite::Result<_>>()?;
    for (id, name) in rows {
        conn.execute(
            "UPDATE transactions SET merchant_key = ?1 WHERE id = ?2",
            rusqlite::params![merchant_key(&name), id],
        )?;
    }
    Ok(())
}

/// Copy hand labels onto their transactions
fn apply_overrides(conn: &Connection) -> Result<usize> {
    Ok(conn.execute(
        "UPDATE transactions SET
             category_id = (SELECT o.category_id FROM category_overrides o
                            WHERE o.account_id = transactions.account_id
                              AND o.fingerprint = transactions.fingerprint),
             category_source = 'override', category_confidence = NULL, category_rule_id = NULL
         WHERE EXISTS (SELECT 1 FROM category_overrides o
                       WHERE o.account_id = transactions.account_id
                         AND o.fingerprint = transactions.fingerprint)",
        [],
    )?)
}

fn set_category(conn: &Connection, id: i64, stage: Stage, p: Prediction) -> Result<()> {
    conn.execute(
        "UPDATE transactions SET category_id = ?1, category_source = ?2, category_confidence = ?3
         WHERE id = ?4",
        rusqlite::params![p.category_id, stage.as_str(), p.confidence, id],
    )?;
    Ok(())
}

/// Every non-transfer transaction with the classifier's features
fn load_rows(conn: &Connection) -> Result<Vec<Row>> {
    let mut stmt = conn.prepare(
        "SELECT t.id, COALESCE(ri.connector, ''), COALESCE(t.merchant_key, ''),
                t.source_category, t.source_type, t.merchant_country, t.currency,
                t.amount_minor, t.category_id, t.category_source
         FROM transactions t
         LEFT JOIN raw_rows rr ON rr.id = t.raw_row_id
         LEFT JOIN raw_imports ri ON ri.id = rr.raw_import_id
         WHERE t.transfer_group_id IS NULL",
    )?;
    let rows = stmt
        .query_map([], |r| {
            Ok(Row {
                id: r.get(0)?,
                source: r.get(1)?,
                feats: TxnFeatures {
                    merchant_key: r.get(2)?,
                    source_category: r.get(3)?,
                    source_type: r.get(4)?,
                    country: r.get(5)?,
                    currency: r.get(6)?,
                    amount_minor: r.get(7)?,
                },
                category_id: r.get(8)?,
                category_source: r.get(9)?,
            })
        })?
        .collect::<rusqlite::Result<_>>()?;
    Ok(rows)
}

/// Auto-apply threshold from settings, falling back to the default
pub fn auto_threshold(conn: &Connection) -> Result<f64> {
    let v: Option<String> = conn
        .query_row(
            "SELECT value FROM settings WHERE key = ?1",
            [THRESHOLD_KEY],
            |r| r.get(0),
        )
        .optional()?;
    Ok(v.and_then(|s| s.parse().ok()).unwrap_or(DEFAULT_THRESHOLD))
}

/// Save the auto-apply threshold, must be in (0, 1]
pub fn set_auto_threshold(conn: &Connection, t: f64) -> Result<()> {
    if !(t > 0.0 && t <= 1.0) {
        return Err(anyhow!("threshold must be in (0, 1], got {t}"));
    }
    conn.execute(
        "INSERT OR REPLACE INTO settings(key, value) VALUES (?1, ?2)",
        rusqlite::params![THRESHOLD_KEY, t.to_string()],
    )?;
    Ok(())
}

// ── Hand labels ─────────────────────────────────────────────────────────────

fn category_id(conn: &Connection, name: &str) -> Result<i64> {
    conn.query_row("SELECT id FROM categories WHERE name = ?1", [name], |r| {
        r.get(0)
    })
    .map_err(|_| anyhow!("unknown category {name:?}"))
}

/// Save a hand label for one transaction, `None` removes it. Does not re-run the pass.
pub fn set_override(conn: &Connection, txn_id: i64, category: Option<&str>) -> Result<()> {
    let (account_id, fp): (i64, String) = conn.query_row(
        "SELECT account_id, fingerprint FROM transactions WHERE id = ?1",
        [txn_id],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )?;
    match category {
        Some(name) => {
            let cat = category_id(conn, name)?;
            conn.execute(
                "INSERT OR REPLACE INTO category_overrides(account_id, fingerprint, category_id)
                 VALUES (?1, ?2, ?3)",
                rusqlite::params![account_id, fp, cat],
            )?;
        }
        None => {
            conn.execute(
                "DELETE FROM category_overrides WHERE account_id = ?1 AND fingerprint = ?2",
                rusqlite::params![account_id, fp],
            )?;
        }
    }
    Ok(())
}

/// Hand-label every uncategorized row of a merchant, then re-run the pass.
/// Returns how many rows were labeled.
pub fn label_merchant(conn: &Connection, key: &str, category: &str) -> Result<usize> {
    let cat = category_id(conn, category)?;
    let n = conn.execute(
        "INSERT OR REPLACE INTO category_overrides(account_id, fingerprint, category_id)
         SELECT account_id, fingerprint, ?2 FROM transactions
         WHERE merchant_key = ?1 AND category_id IS NULL",
        rusqlite::params![key, cat],
    )?;
    run(conn)?;
    Ok(n)
}

/// A hand label plus what identified its transaction, captured before a rebuild
#[derive(Debug, Clone)]
pub struct CapturedLabel {
    account_id: i64,
    fingerprint: String,
    external_id: Option<String>,
    posted_date: String,
    amount_minor: i64,
    merchant_key: Option<String>,
}

/// Snapshot every hand label with its transaction's identity, for `rekey_overrides`.
///
/// `source_id` recovers the source id from the raw row (connector id, payload), so labels
/// can be matched even on rows imported before `external_id` was stored.
pub fn capture_overrides<F>(conn: &Connection, source_id: F) -> Result<Vec<CapturedLabel>>
where
    F: Fn(&str, &str) -> Option<String>,
{
    let mut stmt = conn.prepare(
        "SELECT o.account_id, o.fingerprint, t.external_id, t.posted_date, t.amount_minor,
                t.merchant_key, ri.connector, rr.payload
         FROM category_overrides o
         JOIN transactions t ON t.account_id = o.account_id AND t.fingerprint = o.fingerprint
         LEFT JOIN raw_rows rr ON rr.id = t.raw_row_id
         LEFT JOIN raw_imports ri ON ri.id = rr.raw_import_id",
    )?;
    type RowT = (
        i64,
        String,
        Option<String>,
        String,
        i64,
        Option<String>,
        Option<String>,
        Option<String>,
    );
    let rows: Vec<RowT> = stmt
        .query_map([], |r| {
            Ok((
                r.get(0)?,
                r.get(1)?,
                r.get(2)?,
                r.get(3)?,
                r.get(4)?,
                r.get(5)?,
                r.get(6)?,
                r.get(7)?,
            ))
        })?
        .collect::<rusqlite::Result<_>>()?;
    Ok(rows
        .into_iter()
        .map(
            |(
                account_id,
                fingerprint,
                ext,
                posted_date,
                amount_minor,
                merchant_key,
                conn_id,
                payload,
            )| {
                let external_id = ext.or_else(|| match (conn_id, payload) {
                    (Some(c), Some(p)) => source_id(&c, &p),
                    _ => None,
                });
                CapturedLabel {
                    account_id,
                    fingerprint,
                    external_id,
                    posted_date,
                    amount_minor,
                    merchant_key,
                }
            },
        )
        .collect())
}

/// After a rebuild, move hand labels whose fingerprint no longer exists onto the row that
/// replaced it, matched by source id (a corrected
/// amount is fine), else by date and amount (same merchant preferred). An existing label on
/// the target row wins. Returns how many labels moved.
pub fn rekey_overrides(conn: &Connection, labels: &[CapturedLabel]) -> Result<usize> {
    let mut moved = 0;
    for l in labels {
        let exists: bool = conn.query_row(
            "SELECT EXISTS(SELECT 1 FROM transactions WHERE account_id = ?1 AND fingerprint = ?2)",
            rusqlite::params![l.account_id, l.fingerprint],
            |r| r.get(0),
        )?;
        if exists {
            continue;
        }
        let target: Option<String> = conn
            .query_row(
                "SELECT fingerprint FROM transactions
                 WHERE account_id = ?1
                   AND ((external_id = ?3 AND (amount_minor < 0) = (?2 < 0))
                        OR (amount_minor = ?2 AND posted_date = ?4))
                 ORDER BY (external_id IS ?3) DESC, (amount_minor = ?2) DESC,
                          (merchant_key IS ?5) DESC, id LIMIT 1",
                rusqlite::params![
                    l.account_id,
                    l.amount_minor,
                    l.external_id,
                    l.posted_date,
                    l.merchant_key
                ],
                |r| r.get(0),
            )
            .optional()?;
        let Some(fp) = target else { continue };
        conn.execute(
            "INSERT OR IGNORE INTO category_overrides(account_id, fingerprint, category_id, created_at)
             SELECT account_id, ?3, category_id, created_at FROM category_overrides
             WHERE account_id = ?1 AND fingerprint = ?2",
            rusqlite::params![l.account_id, l.fingerprint, fp],
        )?;
        conn.execute(
            "DELETE FROM category_overrides WHERE account_id = ?1 AND fingerprint = ?2",
            rusqlite::params![l.account_id, l.fingerprint],
        )?;
        moved += 1;
    }
    Ok(moved)
}

// ── Review queue ────────────────────────────────────────────────────────────

/// Uncategorized rows of one merchant, shown as a single review item
#[derive(Debug, Serialize)]
pub struct ReviewGroup {
    pub merchant_key: String,
    pub sample_description: String,
    pub tx_count: i64,
    pub first_date: String,
    pub last_date: String,
    pub accounts: String,
    pub source_category: Option<String>,
    pub suggested_category: Option<String>,
    pub confidence: Option<f64>,
    pub txn_ids: Vec<i64>,
}

/// Uncategorized rows grouped by merchant, biggest groups first
pub fn review_queue(conn: &Connection) -> Result<Vec<ReviewGroup>> {
    let mut stmt = conn.prepare(
        "SELECT COALESCE(t.merchant_key, ''), MAX(t.description_raw), COUNT(*),
                MIN(t.posted_date), MAX(t.posted_date), GROUP_CONCAT(DISTINCT a.name),
                MAX(t.source_category), GROUP_CONCAT(t.id)
         FROM transactions t JOIN accounts a ON a.id = t.account_id
         WHERE t.category_id IS NULL
         GROUP BY 1 ORDER BY 3 DESC, 5 DESC",
    )?;
    let mut groups: Vec<ReviewGroup> = stmt
        .query_map([], |r| {
            let ids: String = r.get(7)?;
            Ok(ReviewGroup {
                merchant_key: r.get(0)?,
                sample_description: r.get(1)?,
                tx_count: r.get(2)?,
                first_date: r.get(3)?,
                last_date: r.get(4)?,
                accounts: r.get(5)?,
                source_category: r.get(6)?,
                suggested_category: None,
                confidence: None,
                txn_ids: ids.split(',').filter_map(|s| s.parse().ok()).collect(),
            })
        })?
        .collect::<rusqlite::Result<_>>()?;

    /* Best suggestion per group, from the row with the highest confidence */
    for g in &mut groups {
        let best: Option<(String, f64)> = conn
            .query_row(
                "SELECT c.name, t.category_confidence FROM transactions t
                 JOIN categories c ON c.id = t.suggested_category_id
                 WHERE t.category_id IS NULL AND COALESCE(t.merchant_key, '') = ?1
                 ORDER BY t.category_confidence DESC LIMIT 1",
                [&g.merchant_key],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?;
        if let Some((name, conf)) = best {
            g.suggested_category = Some(name);
            g.confidence = Some(conf);
        }
    }
    Ok(groups)
}

/// A merchant you have labeled with more than one category
#[derive(Debug, Serialize)]
pub struct InconsistentMerchant {
    pub merchant_key: String,
    /// (category, label count), most used first
    pub labels: Vec<(String, i64)>,
}

/// Merchants whose hand labels disagree, so memory cannot pick one
pub fn inconsistent_merchants(conn: &Connection) -> Result<Vec<InconsistentMerchant>> {
    let mut stmt = conn.prepare(
        "SELECT t.merchant_key, c.name, COUNT(*)
         FROM category_overrides o
         JOIN transactions t ON t.account_id = o.account_id AND t.fingerprint = o.fingerprint
         JOIN categories c ON c.id = o.category_id
         WHERE COALESCE(t.merchant_key, '') != ''
         GROUP BY 1, 2 ORDER BY 1, 3 DESC",
    )?;
    let rows: Vec<(String, String, i64)> = stmt
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
        .collect::<rusqlite::Result<_>>()?;
    let mut by_key: Vec<InconsistentMerchant> = Vec::new();
    for (key, cat, n) in rows {
        match by_key.last_mut() {
            Some(m) if m.merchant_key == key => m.labels.push((cat, n)),
            _ => by_key.push(InconsistentMerchant {
                merchant_key: key,
                labels: vec![(cat, n)],
            }),
        }
    }
    by_key.retain(|m| m.labels.len() > 1);
    Ok(by_key)
}

// ── Evaluation ──────────────────────────────────────────────────────────────

/// Accuracy of one stage in leave-one-out eval
#[derive(Debug, Serialize)]
pub struct StageScore {
    pub stage: String,
    pub predicted: usize,
    pub correct: usize,
}

/// Coverage and precision if the model auto-applied at one threshold
#[derive(Debug, Serialize)]
pub struct ThresholdRow {
    pub threshold: f64,
    /// Share of hand-labeled rows that would have needed no hand label
    pub coverage: f64,
    /// Share of auto-applied rows that match your label
    pub precision: f64,
}

/// Leave-one-out report over your hand labels
#[derive(Debug, Serialize)]
pub struct EvalReport {
    pub total: usize,
    pub stages: Vec<StageScore>,
    pub thresholds: Vec<ThresholdRow>,
}

/// Thresholds shown in the eval table
const EVAL_THRESHOLDS: &[f64] = &[0.5, 0.6, 0.7, 0.8, 0.9, 0.95];

/// For each hand-labeled row, hide its label and ask the pipeline what it would have said.
///
/// Rules are skipped, a hand label exists because no rule matched. Memory and source map
/// always apply, the model applies only above the threshold being scored.
pub fn evaluate(conn: &Connection) -> Result<EvalReport> {
    let rows = load_rows(conn)?;
    let mut model = Model::train(conn, &rows)?;

    /* (stage, predicted, actual, confidence) per hand-labeled row */
    let mut outcomes: Vec<(Option<Stage>, i64, i64, f64)> = Vec::new();
    for r in &rows {
        if r.category_source.as_deref() != Some("override") {
            continue;
        }
        let Some(actual) = r.category_id else {
            continue;
        };
        let tokens = r.tokens();
        model.memory.update(&r.feats.merchant_key, actual, -1);
        model.nb.update(&tokens, actual, -1);

        let pred = model
            .classify_fixed(r)
            .or_else(|| model.nb.predict(&tokens).map(|p| (Stage::Learned, p)));
        outcomes.push(match pred {
            Some((s, p)) => (Some(s), p.category_id, actual, p.confidence),
            None => (None, 0, actual, 0.0),
        });

        model.memory.update(&r.feats.merchant_key, actual, 1);
        model.nb.update(&tokens, actual, 1);
    }

    let total = outcomes.len();
    let stages = [Stage::Memory, Stage::SourceMap, Stage::Learned]
        .iter()
        .map(|s| {
            let hits: Vec<_> = outcomes.iter().filter(|o| o.0 == Some(*s)).collect();
            StageScore {
                stage: s.as_str().to_owned(),
                predicted: hits.len(),
                correct: hits.iter().filter(|o| o.1 == o.2).count(),
            }
        })
        .collect();

    let thresholds = EVAL_THRESHOLDS
        .iter()
        .map(|&t| {
            let applied: Vec<_> = outcomes
                .iter()
                .filter(|o| {
                    matches!(o.0, Some(Stage::Memory | Stage::SourceMap))
                        || (o.0 == Some(Stage::Learned) && o.3 >= t)
                })
                .collect();
            let correct = applied.iter().filter(|o| o.1 == o.2).count();
            ThresholdRow {
                threshold: t,
                coverage: ratio(applied.len(), total),
                precision: ratio(correct, applied.len()),
            }
        })
        .collect();
    Ok(EvalReport {
        total,
        stages,
        thresholds,
    })
}

fn ratio(a: usize, b: usize) -> f64 {
    if b == 0 {
        0.0
    } else {
        a as f64 / b as f64
    }
}
