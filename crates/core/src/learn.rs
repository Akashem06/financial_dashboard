/************************************************************************************************
 * @file   learn.rs
 *
 * @brief  Category learning from past labels (merchant memory + multinomial Naive Bayes)
 *
 * @date   2026-12-18
 * @author Aryan Kashem
 ************************************************************************************************/
//! Category learning from past labels (merchant memory + multinomial Naive Bayes)

use crate::merchant::tokens;
use std::collections::{HashMap, HashSet};

/// Laplace smoothing pseudo-count, every token is seen `ALPHA` extra times per class
const ALPHA: f64 = 1.0;

/// Feature view of one transaction
#[derive(Debug, Clone, Default)]
pub struct TxnFeatures {
    /// Normalized merchant key (see `merchant::merchant_key`)
    pub merchant_key: String,
    /// Source category (Wise MCC text, Plaid PFC)
    pub source_category: Option<String>,
    /// Source row type (CARD, E-TRANSFER, POS)
    pub source_type: Option<String>,
    /// Merchant country code
    pub country: Option<String>,
    /// ISO currency code
    pub currency: String,
    /// Signed amount in minor units
    pub amount_minor: i64,
}

impl TxnFeatures {
    /// Bag of tokens fed to the model.
    ///
    /// Merchant words carry identity, the rest (MCC, type, country, currency, amount size, sign)
    /// break ties. Amount is bucketed by log2 of major units so $4 and $5 coffees share a bucket.
    pub fn tokens(&self) -> Vec<String> {
        let mut out: Vec<String> = tokens(&self.merchant_key)
            .into_iter()
            .map(|t| format!("m:{t}"))
            .collect();
        if let Some(c) = &self.source_category {
            out.push(format!("mcc:{}", c.to_lowercase()));
        }
        if let Some(t) = &self.source_type {
            out.push(format!("type:{}", t.to_lowercase()));
        }
        if let Some(c) = &self.country {
            out.push(format!("cc:{}", c.to_lowercase()));
        }
        let major = self.amount_minor.unsigned_abs() / 100;
        out.push(format!("amt:{}", u64::BITS - major.leading_zeros()));
        out.push(format!("cur:{}", self.currency));
        out.push(
            if self.amount_minor < 0 {
                "sign:out"
            } else {
                "sign:in"
            }
            .to_owned(),
        );
        out
    }
}

/// True for tokens that identify the merchant, prediction needs at least one known
fn is_identity(token: &str) -> bool {
    token.starts_with("m:") || token.starts_with("mcc:")
}

/// A prediction with its posterior probability
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Prediction {
    /// Predicted category id
    pub category_id: i64,
    /// Posterior P(category | tokens), in [0, 1]
    pub confidence: f64,
}

/// Multinomial Naive Bayes over transaction tokens.
///
/// - Score per class `log P(c) + sum_t log((n(t,c) + a) / (N(c) + a*|V|))`
/// - Posterior is the softmax of those scores
/// - Counts support removal, so leave-one-out eval is cheap
#[derive(Debug, Default)]
pub struct NaiveBayes {
    docs: HashMap<i64, i64>,
    token_counts: HashMap<i64, HashMap<String, i64>>,
    class_tokens: HashMap<i64, i64>,
    vocab: HashMap<String, i64>,
    total_docs: i64,
}

impl NaiveBayes {
    /// Add (`delta = 1`) or remove (`delta = -1`) one labeled example
    pub fn update(&mut self, tokens: &[String], category_id: i64, delta: i64) {
        *self.docs.entry(category_id).or_default() += delta;
        self.total_docs += delta;
        let counts = self.token_counts.entry(category_id).or_default();
        for t in tokens {
            *counts.entry(t.clone()).or_default() += delta;
            *self.class_tokens.entry(category_id).or_default() += delta;
            *self.vocab.entry(t.clone()).or_default() += delta;
        }
    }

    /// Most likely category, or `None` when no identity token was ever seen in training
    pub fn predict(&self, tokens: &[String]) -> Option<Prediction> {
        let known: Vec<&String> = tokens
            .iter()
            .filter(|t| self.vocab.get(*t).is_some_and(|n| *n > 0))
            .collect();
        if self.total_docs <= 0 || !known.iter().any(|t| is_identity(t)) {
            return None;
        }
        let v = self.vocab.values().filter(|n| **n > 0).count() as f64;

        let scores: Vec<(i64, f64)> = self
            .docs
            .iter()
            .filter(|(_, n)| **n > 0)
            .map(|(&c, &n)| {
                let denom = self.class_tokens.get(&c).copied().unwrap_or(0) as f64 + ALPHA * v;
                let counts = &self.token_counts[&c];
                let likelihood: f64 = known
                    .iter()
                    .map(|t| ((counts.get(*t).copied().unwrap_or(0) as f64 + ALPHA) / denom).ln())
                    .sum();
                (c, (n as f64 / self.total_docs as f64).ln() + likelihood)
            })
            .collect();

        /* Softmax with the max subtracted, so exp() cannot overflow */
        let max = scores
            .iter()
            .map(|(_, s)| *s)
            .fold(f64::NEG_INFINITY, f64::max);
        let z: f64 = scores.iter().map(|(_, s)| (s - max).exp()).sum();
        let (category_id, best) = scores
            .iter()
            .max_by(|a, b| a.1.total_cmp(&b.1).then(b.0.cmp(&a.0)))
            .copied()?;
        Some(Prediction {
            category_id,
            confidence: (best - max).exp() / z,
        })
    }
}

/// Your past hand labels per merchant key, the strongest signal for a repeat merchant
#[derive(Debug, Default)]
pub struct MerchantMemory {
    labels: HashMap<String, HashMap<i64, i64>>,
}

impl MerchantMemory {
    /// Add (`delta = 1`) or remove (`delta = -1`) one hand label
    pub fn update(&mut self, merchant_key: &str, category_id: i64, delta: i64) {
        if merchant_key.is_empty() {
            return;
        }
        *self
            .labels
            .entry(merchant_key.to_owned())
            .or_default()
            .entry(category_id)
            .or_default() += delta;
    }

    /// Majority label for a merchant, `None` without a strict majority.
    /// Confidence is the winning label's share of all labels for that merchant.
    pub fn predict(&self, merchant_key: &str) -> Option<Prediction> {
        let votes = self.labels.get(merchant_key)?;
        let total: i64 = votes.values().filter(|n| **n > 0).sum();
        let (&category_id, &n) = votes
            .iter()
            .filter(|(_, n)| **n > 0)
            .max_by(|a, b| a.1.cmp(b.1).then(b.0.cmp(a.0)))?;
        let confidence = n as f64 / total as f64;
        (confidence > 0.5).then_some(Prediction {
            category_id,
            confidence,
        })
    }

    /// Merchant keys with more than one distinct label
    pub fn inconsistent(&self) -> HashSet<&str> {
        self.labels
            .iter()
            .filter(|(_, v)| v.values().filter(|n| **n > 0).count() > 1)
            .map(|(k, _)| k.as_str())
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn feats(merchant: &str, mcc: Option<&str>, amount: i64) -> Vec<String> {
        TxnFeatures {
            merchant_key: merchant.to_owned(),
            source_category: mcc.map(str::to_owned),
            currency: "EUR".to_owned(),
            amount_minor: amount,
            ..TxnFeatures::default()
        }
        .tokens()
    }

    #[test]
    fn nb_learns_shared_tokens() {
        let mut nb = NaiveBayes::default();
        nb.update(&feats("la taqueria roja", None, -1500), 1, 1);
        nb.update(&feats("taqueria el faro", None, -1200), 1, 1);
        nb.update(&feats("dia market", None, -800), 2, 1);
        nb.update(&feats("carrefour market", None, -2500), 2, 1);
        let p = nb.predict(&feats("taqueria del sol", None, -1300)).unwrap();
        assert_eq!(p.category_id, 1);
        assert!(p.confidence > 0.5 && p.confidence <= 1.0);
    }

    #[test]
    fn nb_refuses_without_identity_tokens() {
        let mut nb = NaiveBayes::default();
        nb.update(&feats("la taqueria roja", None, -1500), 1, 1);
        assert!(nb.predict(&feats("zzz unknown", None, -1500)).is_none());
    }

    #[test]
    fn nb_remove_undoes_add() {
        let mut nb = NaiveBayes::default();
        nb.update(&feats("la taqueria roja", None, -1500), 1, 1);
        nb.update(&feats("dia market", None, -800), 2, 1);
        let before = nb.predict(&feats("dia", None, -800));
        nb.update(&feats("extra thing", None, -10), 1, 1);
        nb.update(&feats("extra thing", None, -10), 1, -1);
        assert_eq!(nb.predict(&feats("dia", None, -800)), before);
    }

    #[test]
    fn memory_needs_strict_majority() {
        let mut m = MerchantMemory::default();
        m.update("corner bazaar", 1, 1);
        m.update("corner bazaar", 2, 1);
        assert!(m.predict("corner bazaar").is_none());
        assert!(m.inconsistent().contains("corner bazaar"));
        m.update("corner bazaar", 1, 1);
        let p = m.predict("corner bazaar").unwrap();
        assert_eq!(p.category_id, 1);
        assert!((p.confidence - 2.0 / 3.0).abs() < 1e-9);
    }
}
