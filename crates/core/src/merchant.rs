/************************************************************************************************
 * @file   merchant.rs
 *
 * @brief  Merchant name normalization shared by connectors and the learner
 *
 * @date   2026-12-18
 * @author Aryan Kashem
 ************************************************************************************************/
//! Merchant name normalization shared by connectors and the learner

/// Payment processor prefixes that hide the real merchant (`SQ *RAY S DINER`)
const PROCESSOR_PREFIXES: &[&str] = &[
    "sq *", "sq*", "tst*", "tst *", "sp *", "sp*", "ctlp*", "paypal *", "pp*", "mp**", "mp*",
    "sumup *", "zettle_*", "iz *", "pos ",
];

/// Words that carry no merchant identity
const STOP_WORDS: &[&str] = &[
    "the", "and", "inc", "ltd", "llc", "co", "of", "de", "la", "el",
];

/// Stable lookup key for a merchant, used for grouping and exact-match memory.
///
/// Lowercases, drops processor prefixes, and drops tokens with digits or `#` (store numbers,
/// terminal ids). `"SQ *RAY S DINER"` and `"Sq *Ray S Diner"` both give `"ray s diner"`.
pub fn merchant_key(name: &str) -> String {
    let mut s = name.trim().to_lowercase();
    for p in PROCESSOR_PREFIXES {
        if let Some(rest) = s.strip_prefix(p) {
            s = rest.trim_start().to_owned();
            break;
        }
    }
    s.split(|c: char| c.is_whitespace() || c == '*' || c == '/')
        .filter(|w| !w.is_empty())
        .filter(|w| !w.chars().any(|c| c.is_ascii_digit() || c == '#'))
        .map(|w| w.trim_matches(|c: char| !c.is_alphanumeric()))
        .filter(|w| !w.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
}

/// Content tokens of a merchant key, at least 2 chars and not a stop word
pub fn tokens(key: &str) -> Vec<String> {
    key.split(|c: char| !c.is_alphanumeric())
        .filter(|w| w.chars().count() >= 2 && !STOP_WORDS.contains(w))
        .map(str::to_owned)
        .collect()
}

/// First words of multi-word cities, so `"San Franc CA"` keeps `San` in the city
const CITY_LEADS: &[&str] = &[
    "san", "santa", "new", "los", "las", "st", "saint", "palo", "mountain", "rocky", "grand",
    "port", "fort", "north", "south", "east", "west", "el", "la",
];

/// Drop a foreign-currency tail like `"100.00 USD @ 1.400000"` from a descriptor
pub fn strip_fx_tail(desc: &str) -> String {
    let words: Vec<&str> = desc.split_whitespace().collect();
    let n = words.len();
    let is_fx = n >= 5
        && words[n - 2] == "@"
        && words[n - 3].len() == 3
        && words[n - 3].chars().all(|c| c.is_ascii_uppercase());
    let keep = if is_fx { n - 4 } else { n };
    words[..keep].join(" ")
}

/// Split a trailing `"CITY, PR"` or `"CITY PR"` location off a card descriptor.
///
/// Returns `(name, city)`. Descriptors truncate the city (`"San Franc"`), so this is a best
/// guess, the last word plus a known lead word (`San`, `New`, `Rocky`). A city with digits is
/// a phone number and gets dropped.
pub fn split_location(desc: &str) -> (String, Option<String>) {
    let d = strip_fx_tail(desc);
    let mut words: Vec<&str> = d.split_whitespace().collect();
    let is_region = |w: &str| w.len() == 2 && w.chars().all(|c| c.is_ascii_uppercase());
    if words.len() < 3 || !words.last().is_some_and(|w| is_region(w)) {
        return (d.clone(), None);
    }
    words.pop();
    let mut city: Vec<&str> = words.pop().into_iter().collect();
    if words.len() > 1
        && words
            .last()
            .is_some_and(|w| CITY_LEADS.contains(&w.to_lowercase().as_str()))
    {
        city.insert(0, words.pop().unwrap_or_default());
    }
    let city = city.join(" ").trim_end_matches(',').to_owned();
    let name = words.join(" ").trim_end_matches(',').to_owned();
    let city = (!city.chars().any(|c| c.is_ascii_digit())).then_some(city);
    (name, city)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn key_drops_processor_and_numbers() {
        assert_eq!(merchant_key("SQ *RAY S DINER"), "ray s diner");
        assert_eq!(merchant_key("TIM HORTONS #0001#QTH"), "tim hortons");
        assert_eq!(merchant_key("Mp**Dia 00001"), "dia");
        assert_eq!(merchant_key("SUBWAY 0001"), "subway");
    }

    #[test]
    fn tokens_skip_short_and_stop_words() {
        assert_eq!(tokens("the red corner bar"), vec!["red", "corner", "bar"]);
        assert_eq!(tokens("ray s diner"), vec!["ray", "diner"]);
    }

    #[test]
    fn fx_tail_stripped() {
        assert_eq!(
            strip_fx_tail("Spotify P000001 12.00 CAD @ 1.000000"),
            "Spotify P000001"
        );
        assert_eq!(
            strip_fx_tail("SOBEYS #0005 HALIFAX, NS"),
            "SOBEYS #0005 HALIFAX, NS"
        );
    }

    #[test]
    fn split_location_card_descriptor() {
        assert_eq!(
            split_location("BLUE TEA HALIFAX HALIFAX, NS"),
            ("BLUE TEA HALIFAX".to_owned(), Some("HALIFAX".to_owned()))
        );
        assert_eq!(
            split_location("SQ *RED BARN CAFE San Franc CA"),
            ("SQ *RED BARN CAFE".to_owned(), Some("San Franc".to_owned()))
        );
        assert_eq!(
            split_location("AMZN Mktp CA*AB12CD345 800-555-0100, ON"),
            ("AMZN Mktp CA*AB12CD345".to_owned(), None)
        );
        assert_eq!(
            split_location("TACO BELL 000006 SAN FRANCISCO, CA 10.00 USD @ 1.400000"),
            (
                "TACO BELL 000006".to_owned(),
                Some("SAN FRANCISCO".to_owned())
            )
        );
        assert_eq!(
            split_location("PURCHASE INTEREST"),
            ("PURCHASE INTEREST".to_owned(), None)
        );
    }
}
