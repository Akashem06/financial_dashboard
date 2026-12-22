/************************************************************************************************
 * @file   mod.rs
 *
 * @brief  Spending analysis, every result is computed from the ledger on demand
 *
 * @date   2026-12-19
 * @author Aryan Kashem
 *
 * @details Amounts are reporting currency minor units unless a field says native. Functions take
 *          an `as_of` date so a past month can be analyzed the way it looked back then.
 ************************************************************************************************/
//! Spending analysis, every result is computed from the ledger on demand

pub mod cashflow;
pub mod distribution;
pub mod forecast;
pub mod fx_cost;
pub mod places;
pub mod recurring;

use chrono::{Datelike, Duration, NaiveDate};

/// Date to the ledger's text form
pub(crate) fn iso(d: NaiveDate) -> String {
    d.format("%Y-%m-%d").to_string()
}

/// Ledger text date, None when malformed
pub(crate) fn date(s: &str) -> Option<NaiveDate> {
    NaiveDate::parse_from_str(s, "%Y-%m-%d").ok()
}

/// First day of the month
pub(crate) fn month_start(d: NaiveDate) -> NaiveDate {
    d - Duration::days(i64::from(d.day0()))
}

/// Last day of the month
pub(crate) fn month_end(d: NaiveDate) -> NaiveDate {
    month_start(month_start(d) + Duration::days(32)) - Duration::days(1)
}

/// Value at a quantile of sorted data, nearest rank, `p` in percent
pub(crate) fn percentile(sorted: &[i64], p: usize) -> i64 {
    if sorted.is_empty() {
        return 0;
    }
    sorted[(sorted.len() * p).div_ceil(100).clamp(1, sorted.len()) - 1]
}

/// Integer median, the two middle values average rounding toward zero
pub(crate) fn median_i64(xs: &[i64]) -> i64 {
    let mut v = xs.to_vec();
    v.sort_unstable();
    match v.len() {
        0 => 0,
        n if n % 2 == 1 => v[n / 2],
        n => (v[n / 2 - 1] + v[n / 2]) / 2,
    }
}

/// splitmix64, seeded so the same ledger always gives the same answer
pub(crate) struct Rng(u64);

impl Rng {
    /// Generator with a fixed seed
    pub fn new(seed: u64) -> Self {
        Rng(seed)
    }

    /// Uniform index below `n`
    pub fn below(&mut self, n: usize) -> usize {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^= z >> 31;
        ((u128::from(z) * n as u128) >> 64) as usize
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn helpers() {
        let d = |s| date(s).unwrap();
        assert_eq!(month_end(d("2026-02-10")), d("2026-02-28"));
        assert_eq!(month_end(d("2026-12-31")), d("2026-12-31"));
        assert_eq!(percentile(&[1, 2, 3, 4, 5, 6, 7, 8, 9, 10], 90), 9);
        assert_eq!(percentile(&[7], 10), 7);
        assert_eq!(median_i64(&[5, 1, 3, 100]), 4);
        let mut r = Rng::new(1);
        assert!((0..1000).all(|_| r.below(7) < 7));
    }
}
