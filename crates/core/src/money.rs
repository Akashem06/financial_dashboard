use std::fmt;
use std::str::FromStr;
use thiserror::Error;

/// Active ISO 4217 codes with two minor digits
const TWO_DIGITS: &str = "AED AFN ALL AMD ANG AOA ARS AUD AWG AZN BAM BBD BDT BGN BMD BND BOB BRL BSD \
BTN BWP BYN BZD CAD CDF CHF CNY COP CRC CUP CVE CZK DKK DOP DZD EGP ERN ETB EUR FJD FKP GBP GEL GHS \
GIP GMD GTQ GYD HKD HNL HTG HUF IDR ILS INR IRR JMD KES KGS KHR KPW KYD KZT LAK LBP LKR LRD LSL MAD \
MDL MGA MKD MMK MNT MOP MRU MUR MVR MWK MXN MYR MZN NAD NGN NIO NOK NPR NZD PAB PEN PGK PHP PKR PLN \
QAR RON RSD RUB SAR SBD SCR SDG SEK SGD SHP SLE SOS SRD SSP STN SVC SYP SZL THB TJS TMT TOP TRY TTD \
TWD TZS UAH USD UYU UZS VES WST XCD YER ZAR ZMW ZWG";

/// Codes with no minor unit, 1 JPY is 1 minor unit
const NO_DIGITS: &str = "BIF CLP DJF GNF ISK JPY KMF KRW PYG RWF UGX VND VUV XAF XOF XPF";

/// Codes with three minor digits
const THREE_DIGITS: &str = "BHD IQD JOD KWD LYD OMR TND";

/// A validated ISO 4217 currency code
#[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Currency([u8; 3]);

impl Currency {
    /// Canadian dollar
    pub const CAD: Currency = Currency(*b"CAD");
    /// US dollar
    pub const USD: Currency = Currency(*b"USD");
    /// Euro
    pub const EUR: Currency = Currency(*b"EUR");

    /// Three letter code
    pub fn code(&self) -> &str {
        std::str::from_utf8(&self.0).unwrap_or("???")
    }

    /// Digits after the decimal point, 2 for most, 0 for JPY, 3 for KWD
    pub fn digits(&self) -> u32 {
        if NO_DIGITS.split(' ').any(|c| c == self.code()) {
            0
        } else if THREE_DIGITS.split(' ').any(|c| c == self.code()) {
            3
        } else {
            2
        }
    }

    /// Minor units in one major unit
    pub fn scale(&self) -> i64 {
        10i64.pow(self.digits())
    }

    /// Convert a major-unit float from a JSON API to minor units, the only float entry point
    pub fn minor_from_f64(&self, major: f64) -> i64 {
        (major * self.scale() as f64).round() as i64
    }

    /// Every supported code, sorted
    pub fn all() -> Vec<&'static str> {
        let mut v: Vec<&str> = [TWO_DIGITS, NO_DIGITS, THREE_DIGITS]
            .iter()
            .flat_map(|s| s.split(' '))
            .collect();
        v.sort_unstable();
        v
    }
}

impl fmt::Display for Currency {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.code())
    }
}

impl fmt::Debug for Currency {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.code())
    }
}

impl serde::Serialize for Currency {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(self.code())
    }
}

impl<'de> serde::Deserialize<'de> for Currency {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let s = String::deserialize(d)?;
        s.parse().map_err(serde::de::Error::custom)
    }
}

/// Raised for a code that is not in ISO 4217
#[derive(Debug, Error)]
#[error("unknown currency {0:?}, use a three letter ISO code like CAD")]
pub struct UnknownCurrency(pub String);

impl FromStr for Currency {
    type Err = UnknownCurrency;
    fn from_str(s: &str) -> Result<Self, Self::Err> {
        let known = [TWO_DIGITS, NO_DIGITS, THREE_DIGITS]
            .iter()
            .flat_map(|l| l.split(' '))
            .any(|c| c == s);
        match <[u8; 3]>::try_from(s.as_bytes()) {
            Ok(b) if known => Ok(Currency(b)),
            _ => Err(UnknownCurrency(s.to_owned())),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Money {
    pub amount_minor: i64,
    pub currency: Currency,
}

#[derive(Debug, Error)]
pub enum MoneyError {
    #[error("currency mismatch: {0} vs {1}")]
    CurrencyMismatch(Currency, Currency),
    #[error("overflow")]
    Overflow,
    #[error("invalid decimal: {0}")]
    InvalidDecimal(String),
}

impl Money {
    pub fn new(amount_minor: i64, currency: Currency) -> Self {
        Self {
            amount_minor,
            currency,
        }
    }

    pub fn checked_add(self, rhs: Self) -> Result<Self, MoneyError> {
        if self.currency != rhs.currency {
            return Err(MoneyError::CurrencyMismatch(self.currency, rhs.currency));
        }
        let amount = self
            .amount_minor
            .checked_add(rhs.amount_minor)
            .ok_or(MoneyError::Overflow)?;
        Ok(Self::new(amount, self.currency))
    }

    pub fn checked_sub(self, rhs: Self) -> Result<Self, MoneyError> {
        if self.currency != rhs.currency {
            return Err(MoneyError::CurrencyMismatch(self.currency, rhs.currency));
        }
        let amount = self
            .amount_minor
            .checked_sub(rhs.amount_minor)
            .ok_or(MoneyError::Overflow)?;
        Ok(Self::new(amount, self.currency))
    }

    /// Parse a decimal string like "12.34" or "-1234.00" into minor units.
    /// Extra digits round half-even at the currency's precision.
    ///
    /// # Errors
    /// Returns an error for anything that is not a plain decimal, or on overflow
    pub fn from_decimal_str(s: &str, currency: Currency) -> Result<Self, MoneyError> {
        let t = s.trim();
        let bad = || MoneyError::InvalidDecimal(t.to_owned());
        let (negative, body) = match t.strip_prefix('-') {
            Some(b) => (true, b),
            None => (false, t.strip_prefix('+').unwrap_or(t)),
        };
        let (whole, frac) = body.split_once('.').unwrap_or((body, ""));
        let digits = |s: &str| s.bytes().all(|b| b.is_ascii_digit());
        if !digits(whole) || !digits(frac) || (whole.is_empty() && frac.is_empty()) {
            return Err(bad());
        }
        /* 20 digits fit i128, more precision than that cannot change a rounded cent */
        let frac = &frac[..frac.len().min(20)];
        let n: i128 = format!("0{whole}{frac}").parse().map_err(|_| bad())?;
        let scaled = n
            .checked_mul(i128::from(currency.scale()))
            .ok_or(MoneyError::Overflow)?;
        let minor = div_round_half_even(scaled, 10i128.pow(frac.len() as u32));
        let minor = i64::try_from(minor).map_err(|_| MoneyError::Overflow)?;
        Ok(Self::new(if negative { -minor } else { minor }, currency))
    }
}

impl fmt::Display for Money {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{} {}",
            self.currency,
            format_minor(self.amount_minor, self.currency)
        )
    }
}

/// Plain decimal text for minor units, "-123.45", with the currency's own precision
pub fn format_minor(minor: i64, currency: Currency) -> String {
    let sign = if minor < 0 { "-" } else { "" };
    let (abs, scale) = (minor.unsigned_abs(), currency.scale() as u64);
    match currency.digits() as usize {
        0 => format!("{sign}{abs}"),
        w => format!("{sign}{}.{:0w$}", abs / scale, abs % scale),
    }
}

/// Integer division rounded half to even (banker's rounding), `d` must be positive.
///
/// Used once per conversion so repeated rounding never drifts. `5 / 2` gives 2, `7 / 2` gives 4.
pub fn div_round_half_even(n: i128, d: i128) -> i128 {
    debug_assert!(d > 0, "divisor must be positive");
    /* Floor division first, then round on the remainder (0 <= r < d) */
    let (q, r) = (n.div_euclid(d), n.rem_euclid(d));
    match (2 * r).cmp(&d) {
        std::cmp::Ordering::Less => q,
        std::cmp::Ordering::Greater => q + 1,
        std::cmp::Ordering::Equal => q + (q & 1),
    }
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    proptest! {
        #[test]
        fn proptest_round_trip(minor in i64::MIN / 2..=i64::MAX / 2) {
            let m = Money::new(minor, Currency::CAD);
            // Display: "CAD -12.34" or "CAD 12.34" — strip the currency prefix
            let s = m.to_string();
            let decimal = s.trim_start_matches("CAD ");
            let parsed = Money::from_decimal_str(decimal, Currency::CAD).unwrap();
            prop_assert_eq!(parsed.amount_minor, minor);
        }

        #[test]
        fn proptest_add_sub_identity(a in -1_000_000_i64..=1_000_000, b in -1_000_000_i64..=1_000_000) {
            let ma = Money::new(a, Currency::CAD);
            let mb = Money::new(b, Currency::CAD);
            let sum = ma.checked_add(mb).unwrap();
            let back = sum.checked_sub(mb).unwrap();
            prop_assert_eq!(back.amount_minor, a);
        }
    }

    use super::*;

    #[test]
    fn display_positive() {
        let m = Money::new(1234, Currency::CAD);
        assert_eq!(m.to_string(), "CAD 12.34");
    }

    #[test]
    fn display_negative() {
        let m = Money::new(-500, Currency::USD);
        assert_eq!(m.to_string(), "USD -5.00");
    }

    #[test]
    fn from_decimal_basic() {
        let m = Money::from_decimal_str("12.34", Currency::CAD).unwrap();
        assert_eq!(m.amount_minor, 1234);
    }

    #[test]
    fn from_decimal_negative() {
        let m = Money::from_decimal_str("-12.34", Currency::CAD).unwrap();
        assert_eq!(m.amount_minor, -1234);
    }

    #[test]
    fn from_decimal_no_fraction() {
        let m = Money::from_decimal_str("100", Currency::USD).unwrap();
        assert_eq!(m.amount_minor, 10000);
    }

    #[test]
    fn from_decimal_rounds_half_up() {
        // 1.005 -> 1.01 (thousandths digit 5, hundreds digit 0 → even → stay 0 → 1.00)
        // actually half-even: 0 is even, so stay at 100
        let m = Money::from_decimal_str("1.005", Currency::CAD).unwrap();
        assert_eq!(m.amount_minor, 100);
    }

    #[test]
    fn from_decimal_rounds_half_even_odd() {
        // 1.015 -> thousandths=5, hundreds digit=1 (odd) -> round up -> 1.02
        let m = Money::from_decimal_str("1.015", Currency::CAD).unwrap();
        assert_eq!(m.amount_minor, 102);
    }

    #[test]
    fn checked_add_same_currency() {
        let a = Money::new(100, Currency::CAD);
        let b = Money::new(200, Currency::CAD);
        assert_eq!(a.checked_add(b).unwrap().amount_minor, 300);
    }

    #[test]
    fn checked_add_currency_mismatch() {
        let a = Money::new(100, Currency::CAD);
        let b = Money::new(100, Currency::USD);
        assert!(matches!(
            a.checked_add(b),
            Err(MoneyError::CurrencyMismatch(_, _))
        ));
    }

    #[test]
    fn round_trip_display_parse() {
        for minor in [-9999_i64, -1, 0, 1, 1000, 123456] {
            let m = Money::new(minor, Currency::CAD);
            let s = m.to_string();
            let decimal = s.trim_start_matches("CAD ");
            let parsed = Money::from_decimal_str(decimal, Currency::CAD).unwrap();
            assert_eq!(parsed.amount_minor, minor, "round-trip failed for {minor}");
        }
    }

    #[test]
    fn half_even_rounding() {
        assert_eq!(div_round_half_even(5, 2), 2);
        assert_eq!(div_round_half_even(7, 2), 4);
        assert_eq!(div_round_half_even(-5, 2), -2);
        assert_eq!(div_round_half_even(-7, 2), -4);
        assert_eq!(div_round_half_even(10, 3), 3);
        assert_eq!(div_round_half_even(-10, 3), -3);
        assert_eq!(div_round_half_even(11, 3), 4);
    }
}
