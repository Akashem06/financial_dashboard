/************************************************************************************************
 * @file   csv_generic.rs
 *
 * @brief  Import any bank's CSV through a column mapping the user confirms
 *
 * @date   2026-12-19
 * @author Aryan Kashem
 *
 * @details `inspect` guesses a mapping, `preview` shows what it would import, and a saved mapping
 *          becomes a connector with id `csv:<profile id>` so rebuild can replay it. Any row that
 *          does not fit the mapping fails the whole import, nothing is dropped silently.
 *          Sign convention is set by the mapping, output is negative for money out.
 ************************************************************************************************/
//! Import any bank's CSV through a column mapping the user confirms

use anyhow::{anyhow, bail, Context, Result};
use chrono::{Datelike, NaiveDate};
use fin_core::pipeline::{BalancePoint, Connector, NewTransaction, RawRow, TxnMeta};
use fin_core::{Currency, Money};
use rusqlite::{Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// Connector id prefix, followed by the profile id
const ID_PREFIX: &str = "csv:";

/// Rows shown in a preview
const PREVIEW_ROWS: usize = 12;

/// Date layouts tried when guessing, ISO first
const DATE_FORMATS: &[&str] = &[
    "%Y-%m-%d",
    "%Y/%m/%d",
    "%Y%m%d",
    "%m/%d/%Y",
    "%d/%m/%Y",
    "%m-%d-%Y",
    "%d-%m-%Y",
    "%d.%m.%Y",
    "%m/%d/%y",
    "%d/%m/%y",
    "%d.%m.%y",
    "%d %b %Y",
    "%d-%b-%Y",
    "%b %d, %Y",
];

/// How the file says money in from money out
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "mode", rename_all = "snake_case")]
pub enum AmountMapping {
    /// One signed column
    Single {
        /// Amount column
        column: usize,
        /// True when purchases are listed as positive
        out_positive: bool,
    },
    /// Separate columns, signs in the file are ignored
    DebitCredit {
        /// Money out column
        debit: usize,
        /// Money in column
        credit: usize,
    },
    /// Unsigned amount plus a column that says which way it went
    TypeColumn {
        /// Amount column
        amount: usize,
        /// Direction column
        kind: usize,
        /// Text that marks money out, e.g. "debit"
        out_value: String,
    },
}

/// Where each field lives in one bank's CSV, columns count from 0
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Mapping {
    /// Field separator, one character
    pub delimiter: char,
    /// Lines before the header or first row
    pub skip_lines: usize,
    /// Whether the first line after that names the columns
    pub has_header: bool,
    /// Header names when the mapping was made, used to recognize the next file
    pub header: Vec<String>,
    /// Posted date column
    pub date: usize,
    /// strptime layout of the date
    pub date_format: String,
    /// Amount column or columns
    pub amount: AmountMapping,
    /// True when amounts look like 1.234,56
    pub decimal_comma: bool,
    /// Description columns, joined with a space
    pub description: Vec<usize>,
    /// Running balance after each row, when the bank gives one
    pub balance: Option<usize>,
    /// Bank's own category
    pub category: Option<usize>,
    /// Bank's unique transaction id
    pub external_id: Option<usize>,
    /// Currency of every amount
    pub currency: Currency,
}

// ── Reading ───────────────────────────────────────────────────────────────────

/// Decode a bank file, UTF-8 first, then Latin-1 which older exports still use
fn decode(bytes: &[u8]) -> String {
    let text = match std::str::from_utf8(bytes) {
        Ok(s) => s.to_owned(),
        Err(_) => bytes.iter().map(|b| char::from(*b)).collect(),
    };
    text.trim_start_matches('\u{feff}').to_owned()
}

fn records(text: &str, delimiter: char, skip_lines: usize) -> Result<Vec<Vec<String>>> {
    let delimiter = u8::try_from(delimiter).map_err(|_| anyhow!("bad separator {delimiter:?}"))?;
    let body: String = text.split_inclusive('\n').skip(skip_lines).collect();
    let mut rd = csv::ReaderBuilder::new()
        .delimiter(delimiter)
        .has_headers(false)
        .flexible(true)
        .trim(csv::Trim::All)
        .from_reader(body.as_bytes());
    let mut out = Vec::new();
    for rec in rd.records() {
        out.push(rec?.iter().map(str::to_owned).collect());
    }
    Ok(out)
}

fn cell(row: &[String], i: usize) -> &str {
    row.get(i).map_or("", String::as_str)
}

/// Parse a date, allowing a time after it
fn parse_date(s: &str, format: &str) -> Option<NaiveDate> {
    let (d, rest) = NaiveDate::parse_and_remainder(s.trim(), format).ok()?;
    let clean = rest.is_empty() || rest.starts_with([' ', 'T', ',']);
    (clean && (1990..2100).contains(&d.year())).then_some(d)
}

/// Parse "1,234.56", "(12.00)", "$5", "12.50-" or "1.234,56" to minor units. None when blank
fn parse_amount(s: &str, decimal_comma: bool, currency: Currency) -> Result<Option<i64>> {
    let t = s.trim();
    if t.is_empty() || t == "-" {
        return Ok(None);
    }
    let bad = || anyhow!("{s:?} is not an amount");
    let mut negative = t.starts_with('(') && t.ends_with(')');
    let mut letters = String::new();
    let mut num = String::new();
    let (decimal, thousands) = if decimal_comma {
        (',', '.')
    } else {
        ('.', ',')
    };
    for c in t.chars() {
        match c {
            '0'..='9' => num.push(c),
            _ if c == decimal => num.push('.'),
            '-' | '\u{2212}' => negative = true,
            _ if c == thousands => {}
            '(' | ')' | '+' | ' ' | '\u{a0}' | '\u{202f}' | '\'' => {}
            '$' | '\u{20ac}' | '\u{a3}' | '\u{a5}' | '\u{20b9}' => {}
            _ if c.is_ascii_alphabetic() => letters.push(c.to_ascii_uppercase()),
            _ => return Err(bad()),
        }
    }
    match letters.as_str() {
        "" | "CR" => {}
        "DR" => negative = true,
        code if code == currency.code() => {}
        _ => return Err(bad()),
    }
    let m = Money::from_decimal_str(&num, currency).map_err(|_| bad())?;
    Ok(Some(if negative {
        -m.amount_minor
    } else {
        m.amount_minor
    }))
}

impl Mapping {
    /// Signed amount of a row, negative for money out. None for a zero or blank amount
    fn signed_amount(&self, row: &[String]) -> Result<Option<i64>> {
        let get = |i: usize| parse_amount(cell(row, i), self.decimal_comma, self.currency);
        let v = match &self.amount {
            AmountMapping::Single {
                column,
                out_positive,
            } => get(*column)?.map(|v| if *out_positive { -v } else { v }),
            AmountMapping::DebitCredit { debit, credit } => {
                let money_out = get(*debit)?.unwrap_or(0).abs();
                let money_in = get(*credit)?.unwrap_or(0).abs();
                Some(money_in - money_out)
            }
            AmountMapping::TypeColumn {
                amount,
                kind,
                out_value,
            } => {
                let is_out = cell(row, *kind).eq_ignore_ascii_case(out_value.trim());
                get(*amount)?.map(|v| if is_out { -v.abs() } else { v.abs() })
            }
        };
        Ok(v.filter(|v| *v != 0))
    }

    /// Turn one row into a transaction. None for blank rows and zero amounts
    fn row(&self, row: &[String]) -> Result<Option<NewTransaction>> {
        if row.iter().all(|c| c.is_empty()) {
            return Ok(None);
        }
        let raw_date = cell(row, self.date);
        let date = parse_date(raw_date, &self.date_format)
            .ok_or_else(|| anyhow!("{raw_date:?} is not a date like {}", self.date_format))?;
        let Some(amount_minor) = self.signed_amount(row)? else {
            return Ok(None);
        };
        let description = self
            .description
            .iter()
            .map(|i| cell(row, *i))
            .filter(|s| !s.is_empty())
            .collect::<Vec<_>>()
            .join(" ");
        if description.is_empty() {
            bail!("no description");
        }
        let opt = |i: Option<usize>| {
            i.map(|i| cell(row, i))
                .filter(|s| !s.is_empty())
                .map(str::to_owned)
        };
        Ok(Some(NewTransaction {
            posted_date: date.format("%Y-%m-%d").to_string(),
            amount_minor,
            currency: self.currency,
            description_raw: description,
            fingerprint: String::new(),
            meta: TxnMeta {
                source_category: opt(self.category),
                external_id: opt(self.external_id),
                ..TxnMeta::default()
            },
        }))
    }

    /// Data rows of a file, header removed
    fn data(&self, bytes: &[u8]) -> Result<Vec<Vec<String>>> {
        let mut rows = records(&decode(bytes), self.delimiter, self.skip_lines)?;
        if self.has_header && !rows.is_empty() {
            rows.remove(0);
        }
        Ok(rows)
    }

    /// Reject a mapping that could not import anything sensible
    fn validate(&self) -> Result<()> {
        if self.description.is_empty() {
            bail!("pick at least one description column");
        }
        match &self.amount {
            AmountMapping::DebitCredit { debit, credit } if debit == credit => {
                bail!("money out and money in need different columns")
            }
            AmountMapping::TypeColumn { out_value, .. } if out_value.trim().is_empty() => {
                bail!("say which value means money out, e.g. debit")
            }
            _ => {}
        }
        /* An unknown layout makes write! fail instead of panicking like to_string */
        use std::fmt::Write;
        let probe = NaiveDate::from_ymd_opt(2026, 12, 19).context("probe date")?;
        let mut text = String::new();
        if write!(text, "{}", probe.format(&self.date_format)).is_err()
            || parse_date(&text, &self.date_format) != Some(probe)
        {
            bail!("{:?} is not a full date layout", self.date_format);
        }
        Ok(())
    }
}

// ── Guessing ──────────────────────────────────────────────────────────────────

/// First look at an unknown file, with a best-guess mapping for the user to confirm
#[derive(Debug, Serialize)]
pub struct Inspection {
    /// Column titles, "Column 1" and so on when the file has no header
    pub columns: Vec<String>,
    /// First data rows as text
    pub sample: Vec<Vec<String>>,
    /// Best guess, None when no date or amount column was found
    pub mapping: Option<Mapping>,
    /// Every date layout that fits all rows of the guessed date column
    pub date_formats: Vec<String>,
    /// True when day and month could be swapped, the user has to choose
    pub date_ambiguous: bool,
}

/// Guess how a CSV is laid out
///
/// # Errors
/// Returns an error if the file has no rows to read
pub fn inspect(bytes: &[u8], currency: Currency) -> Result<Inspection> {
    let text = decode(bytes);
    let (delimiter, skip_lines) =
        sniff(&text).ok_or_else(|| anyhow!("this does not look like a CSV file"))?;
    let mut rows = records(&text, delimiter, skip_lines)?;
    let width = rows.iter().map(Vec::len).max().unwrap_or(0);

    let has_header = rows.first().is_some_and(|r| !looks_like_data(r, currency));
    let header = if has_header {
        rows.remove(0)
    } else {
        Vec::new()
    };
    rows.retain(|r| r.iter().any(|c| !c.is_empty()));
    if rows.is_empty() {
        bail!("the file has no transactions");
    }
    let columns: Vec<String> = (0..width)
        .map(|i| match header.get(i) {
            Some(h) if !h.is_empty() => h.clone(),
            _ => format!("Column {}", i + 1),
        })
        .collect();

    let (date, date_formats) = guess_date(&rows, &columns);
    let decimal_comma = guess_decimal_comma(&rows);
    let mapping = date.and_then(|date| {
        let amount = guess_amount(&rows, &columns, date, decimal_comma, currency)?;
        let used = used_columns(date, &amount);
        let find = |names: &[&str]| find_column(&columns, names, &used);
        let balance = find(&["balance", "saldo", "solde"]);
        let external_id = find(&["transaction id", "reference", "fitid", "id"]);
        let category = find(&["category", "categoria"]);
        let described = find(&[
            "description",
            "payee",
            "merchant",
            "name",
            "details",
            "concepto",
            "memo",
            "narrative",
        ]);
        let taken =
            |i: &usize| used.contains(i) || [balance, external_id, category].contains(&Some(*i));
        let description = described.or_else(|| longest_text(&rows, width, taken))?;
        Some(Mapping {
            delimiter,
            skip_lines,
            has_header,
            header: header.clone(),
            date,
            date_format: date_formats.first()?.clone(),
            amount,
            decimal_comma,
            description: vec![description],
            balance,
            category,
            external_id,
            currency,
        })
    });
    let has = |p: &str| date_formats.iter().any(|f| f.starts_with(p));
    Ok(Inspection {
        date_ambiguous: (has("%m/%d") && has("%d/%m")) || (has("%m-%d") && has("%d-%m")),
        sample: rows.into_iter().take(PREVIEW_ROWS).collect(),
        columns,
        mapping,
        date_formats,
    })
}

/// A header has no cell that reads as a date or an amount
fn looks_like_data(row: &[String], currency: Currency) -> bool {
    row.iter().any(|c| {
        let is_date = DATE_FORMATS.iter().any(|f| parse_date(c, f).is_some());
        is_date
            || [false, true]
                .iter()
                .any(|comma| matches!(parse_amount(c, *comma, currency), Ok(Some(_))))
    })
}

/// Pick the separator giving the most consistent width, and skip leading lines of another width
fn sniff(text: &str) -> Option<(char, usize)> {
    let lines: Vec<&str> = text.lines().take(200).collect();
    let mut best: Option<(usize, usize, char, usize)> = None;
    for d in [',', ';', '\t', '|'] {
        let widths: Vec<usize> = lines
            .iter()
            .map(|l| {
                records(l, d, 0)
                    .ok()
                    .and_then(|r| r.first().map(Vec::len))
                    .unwrap_or(0)
            })
            .collect();
        let mut counts: BTreeMap<usize, usize> = BTreeMap::new();
        for w in widths.iter().filter(|w| **w >= 2) {
            *counts.entry(*w).or_default() += 1;
        }
        let Some((&width, &n)) = counts.iter().max_by_key(|(w, n)| (**n, **w)) else {
            continue;
        };
        let skip = widths.iter().position(|w| *w == width).unwrap_or(0);
        if best.is_none_or(|b| (n, width) > (b.0, b.1)) {
            best = Some((n, width, d, skip));
        }
    }
    best.map(|(_, _, d, skip)| (d, skip))
}

/// Column whose every value is a date, with each layout that fits it
fn guess_date(rows: &[Vec<String>], columns: &[String]) -> (Option<usize>, Vec<String>) {
    let fits = |i: usize| -> Vec<String> {
        DATE_FORMATS
            .iter()
            .filter(|f| rows.iter().all(|r| parse_date(cell(r, i), f).is_some()))
            .map(|f| (*f).to_owned())
            .collect()
    };
    let mut found: Vec<(usize, Vec<String>)> = (0..columns.len())
        .map(|i| (i, fits(i)))
        .filter(|(_, f)| !f.is_empty())
        .collect();
    /* Posted date beats transaction date, it is what balances follow */
    found.sort_by_key(|(i, _)| !columns[*i].to_lowercase().contains("post"));
    match found.into_iter().next() {
        Some((i, f)) => (Some(i), f),
        None => (None, Vec::new()),
    }
}

/// True when more amounts end in ",dd" than in ".dd"
fn guess_decimal_comma(rows: &[Vec<String>]) -> bool {
    let ends = |c: &str, sep: char| {
        c.rsplit_once(sep).is_some_and(|(a, b)| {
            b.len() == 2
                && b.bytes().all(|x| x.is_ascii_digit())
                && a.ends_with(|x: char| x.is_ascii_digit())
                && !a.contains(|x: char| x.is_alphabetic())
        })
    };
    let count = |sep| rows.iter().flatten().filter(|c| ends(c, sep)).count();
    count(',') > count('.')
}

/// First column matching a name. Short names like "id" must match exactly
fn find_column(columns: &[String], names: &[&str], used: &[usize]) -> Option<usize> {
    names.iter().find_map(|n| {
        columns.iter().enumerate().position(|(i, c)| {
            let c = c.to_lowercase();
            !used.contains(&i) && (c == *n || (n.len() > 3 && c.contains(n)))
        })
    })
}

/// A column index with its parsed amounts, None for blank cells
type NumericColumn = (usize, Vec<Option<i64>>);

fn guess_amount(
    rows: &[Vec<String>],
    columns: &[String],
    date: usize,
    decimal_comma: bool,
    currency: Currency,
) -> Option<AmountMapping> {
    let parsed = |i: usize| -> Option<Vec<Option<i64>>> {
        rows.iter()
            .map(|r| parse_amount(cell(r, i), decimal_comma, currency).ok())
            .collect()
    };
    let numeric: Vec<NumericColumn> = (0..columns.len())
        .filter(|i| *i != date)
        .filter_map(|i| parsed(i).map(|v| (i, v)))
        .filter(|(_, v)| v.iter().any(Option::is_some))
        .collect();
    let find = |names: &[&str]| {
        names.iter().find_map(|n| {
            numeric
                .iter()
                .map(|(i, _)| *i)
                .find(|i| columns[*i].to_lowercase().contains(n))
        })
    };
    let debit = find(&["debit", "withdraw", "money out", "paid out", "cargo"]);
    let credit = find(&["credit", "deposit", "money in", "paid in", "abono"]);
    if let (Some(debit), Some(credit)) = (debit, credit) {
        if debit != credit {
            return Some(AmountMapping::DebitCredit { debit, credit });
        }
    }
    if let Some(column) = find(&["amount", "importe", "montant", "betrag", "value"]) {
        return Some(single_or_typed(rows, columns, column, date, &numeric));
    }
    /* Two columns where exactly one is filled on every row are debit and credit */
    for (a, (i, x)) in numeric.iter().enumerate() {
        for (j, y) in &numeric[a + 1..] {
            if x.iter().zip(y).all(|(p, q)| p.is_some() != q.is_some()) {
                return Some(AmountMapping::DebitCredit {
                    debit: *i,
                    credit: *j,
                });
            }
        }
    }
    let full = numeric
        .iter()
        .find(|(_, v)| v.iter().all(Option::is_some))?;
    Some(single_or_typed(rows, columns, full.0, date, &numeric))
}

/// A single amount column, or unsigned plus a debit/credit word column when there is one
fn single_or_typed(
    rows: &[Vec<String>],
    columns: &[String],
    column: usize,
    date: usize,
    numeric: &[NumericColumn],
) -> AmountMapping {
    let signed = numeric
        .iter()
        .find(|(i, _)| *i == column)
        .is_some_and(|(_, v)| v.iter().flatten().any(|a| *a < 0));
    if !signed {
        for i in (0..columns.len()).filter(|i| *i != column && *i != date) {
            let word = rows
                .iter()
                .map(|r| cell(r, i))
                .find(|c| c.eq_ignore_ascii_case("debit") || c.eq_ignore_ascii_case("dr"));
            if let Some(w) = word {
                return AmountMapping::TypeColumn {
                    amount: column,
                    kind: i,
                    out_value: w.to_owned(),
                };
            }
        }
    }
    AmountMapping::Single {
        column,
        out_positive: false,
    }
}

fn used_columns(date: usize, amount: &AmountMapping) -> Vec<usize> {
    match amount {
        AmountMapping::Single { column, .. } => vec![date, *column],
        AmountMapping::DebitCredit { debit, credit } => vec![date, *debit, *credit],
        AmountMapping::TypeColumn { amount, kind, .. } => vec![date, *amount, *kind],
    }
}

fn longest_text(
    rows: &[Vec<String>],
    width: usize,
    taken: impl Fn(&usize) -> bool,
) -> Option<usize> {
    (0..width)
        .filter(|i| !taken(i))
        .max_by_key(|i| rows.iter().map(|r| cell(r, *i).len()).sum::<usize>())
}

// ── Preview ───────────────────────────────────────────────────────────────────

/// One row as it would be imported
#[derive(Debug, Serialize)]
pub struct PreviewRow {
    /// YYYY-MM-DD
    pub date: String,
    /// Signed minor units, negative is money out
    pub amount_minor: i64,
    /// Description text
    pub description: String,
}

/// What a mapping would do to a file
#[derive(Debug, Default, Serialize)]
pub struct Preview {
    /// First rows
    pub rows: Vec<PreviewRow>,
    /// Transactions in the file
    pub count: usize,
    /// Blank or zero rows left out
    pub skipped: usize,
    /// Sum of money in, minor units
    pub total_in: i64,
    /// Sum of money out, minor units, negative
    pub total_out: i64,
    /// Rows that do not fit, the import is refused while there are any
    pub errors: Vec<String>,
}

/// Apply a mapping without storing anything
///
/// # Errors
/// Returns an error for an unusable mapping
pub fn preview(bytes: &[u8], mapping: &Mapping) -> Result<Preview> {
    mapping.validate()?;
    let mut p = Preview::default();
    for (i, row) in mapping.data(bytes)?.iter().enumerate() {
        match mapping.row(row) {
            Ok(Some(t)) => {
                p.count += 1;
                if t.amount_minor > 0 {
                    p.total_in += t.amount_minor;
                } else {
                    p.total_out += t.amount_minor;
                }
                if p.rows.len() < PREVIEW_ROWS {
                    p.rows.push(PreviewRow {
                        date: t.posted_date,
                        amount_minor: t.amount_minor,
                        description: t.description_raw,
                    });
                }
            }
            Ok(None) => p.skipped += 1,
            Err(e) => p.errors.push(format!("row {}, {e}", i + 1)),
        }
    }
    Ok(p)
}

// ── Connector ─────────────────────────────────────────────────────────────────

/// A saved mapping acting as a connector
pub struct CsvConnector {
    /// `csv:<profile id>`
    id: &'static str,
    /// Column mapping of the profile
    mapping: Mapping,
}

impl CsvConnector {
    /// Connector for a stored profile
    pub fn new(profile_id: i64, mapping: Mapping) -> Self {
        Self {
            /* Connector ids are static. Profiles are few, so leaking one short string is fine */
            id: Box::leak(format!("{ID_PREFIX}{profile_id}").into_boxed_str()),
            mapping,
        }
    }
}

impl Connector for CsvConnector {
    fn id(&self) -> &'static str {
        self.id
    }

    /// Recognizes files with the same header the profile was made from
    fn detect(&self, bytes: &[u8]) -> bool {
        let m = &self.mapping;
        m.has_header
            && records(&decode(bytes), m.delimiter, m.skip_lines)
                .is_ok_and(|r| r.first() == Some(&m.header))
    }

    fn parse(&self, bytes: &[u8]) -> Result<Vec<RawRow>> {
        self.mapping
            .data(bytes)?
            .iter()
            .enumerate()
            .map(|(i, row)| {
                Ok(RawRow {
                    row_index: i,
                    payload: serde_json::to_string(row)?,
                })
            })
            .collect()
    }

    fn normalize(&self, raw: &RawRow) -> Result<Option<NewTransaction>> {
        let row: Vec<String> = serde_json::from_str(&raw.payload)?;
        self.mapping
            .row(&row)
            .map_err(|e| anyhow!("row {}, {e}", raw.row_index + 1))
    }

    /// Last running balance of each day. Needs to know whether the file is oldest or newest
    /// first, so a single-day file gives nothing
    fn balances(&self, bytes: &[u8]) -> Result<Vec<BalancePoint>> {
        let m = &self.mapping;
        let Some(col) = m.balance else {
            return Ok(Vec::new());
        };
        let mut points: Vec<(String, i64)> = Vec::new();
        for row in m.data(bytes)? {
            let date = parse_date(cell(&row, m.date), &m.date_format);
            let balance = parse_amount(cell(&row, col), m.decimal_comma, m.currency)?;
            if let (Some(d), Some(b)) = (date, balance) {
                points.push((d.format("%Y-%m-%d").to_string(), b));
            }
        }
        if let (Some(first), Some(last)) = (points.first(), points.last()) {
            if first.0 == last.0 {
                return Ok(Vec::new());
            }
            if first.0 > last.0 {
                points.reverse();
            }
        }
        let by_day: BTreeMap<String, i64> = points.into_iter().collect();
        Ok(by_day
            .into_iter()
            .map(|(date, balance_minor)| BalancePoint {
                date,
                balance_minor,
            })
            .collect())
    }
}

// ── Profiles ──────────────────────────────────────────────────────────────────

/// A saved mapping
#[derive(Debug, Serialize)]
pub struct Profile {
    /// Row id
    pub id: i64,
    /// Unique name
    pub name: String,
    /// The mapping itself
    pub mapping: Mapping,
    /// Files imported with it, a used profile cannot be deleted
    pub imports: i64,
}

/// Every saved mapping
///
/// # Errors
/// Returns an error if the query fails or a stored mapping does not parse
pub fn profiles(conn: &Connection) -> Result<Vec<Profile>> {
    let mut stmt = conn.prepare(
        "SELECT p.id, p.name, p.mapping_json,
                (SELECT COUNT(*) FROM raw_imports r WHERE r.connector = 'csv:' || p.id)
         FROM csv_profiles p ORDER BY p.name",
    )?;
    let rows: Vec<(i64, String, String, i64)> = stmt
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))?
        .collect::<rusqlite::Result<_>>()?;
    rows.into_iter()
        .map(|(id, name, json, imports)| {
            Ok(Profile {
                mapping: serde_json::from_str(&json)
                    .with_context(|| format!("CSV mapping {name:?} is damaged"))?,
                id,
                name,
                imports,
            })
        })
        .collect()
}

/// Save a new mapping, returns its id. Saving the same mapping under its own name is a no-op
///
/// # Errors
/// Returns an error for an unusable mapping, or a name already used for a different one
pub fn save_profile(conn: &Connection, name: &str, mapping: &Mapping) -> Result<i64> {
    mapping.validate()?;
    let name = name.trim();
    if name.is_empty() {
        bail!("the mapping needs a name");
    }
    let old: Option<(i64, String)> = conn
        .query_row(
            "SELECT id, mapping_json FROM csv_profiles WHERE name = ?1",
            [name],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()?;
    if let Some((id, json)) = old {
        if serde_json::from_str::<Mapping>(&json).ok().as_ref() == Some(mapping) {
            return Ok(id);
        }
        bail!("there is already a mapping named {name:?}, pick another name");
    }
    conn.execute(
        "INSERT INTO csv_profiles(name, mapping_json) VALUES (?1, ?2)",
        rusqlite::params![name, serde_json::to_string(mapping)?],
    )?;
    Ok(conn.last_insert_rowid())
}

/// Delete an unused mapping
///
/// # Errors
/// Returns an error if files were imported with it, rebuild still needs it
pub fn delete_profile(conn: &Connection, id: i64) -> Result<()> {
    let used: bool = conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM raw_imports WHERE connector = ?1)",
        [format!("{ID_PREFIX}{id}")],
        |r| r.get(0),
    )?;
    if used {
        bail!("files were imported with this mapping, rebuild still needs it");
    }
    conn.execute("DELETE FROM csv_profiles WHERE id = ?1", [id])?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const CAD: Currency = Currency::CAD;

    #[test]
    fn amounts() {
        let plain = |s: &str| parse_amount(s, false, CAD).unwrap();
        assert_eq!(plain("1,234.56"), Some(123456));
        assert_eq!(plain("(12.00)"), Some(-1200));
        assert_eq!(plain("-$5"), Some(-500));
        assert_eq!(plain("12.50 DR"), Some(-1250));
        assert_eq!(plain("CAD 3.10"), Some(310));
        assert_eq!(plain(""), None);
        assert_eq!(parse_amount("1.234,56-", true, CAD).unwrap(), Some(-123456));
        assert!(parse_amount("USD 3", false, CAD).is_err());
        assert!(parse_amount("n/a", false, CAD).is_err());
    }

    #[test]
    fn guesses_debit_credit_with_preamble() {
        let csv = b"Account 123\nExported today\nDate,Description,Withdrawals,Deposits,Balance\n\
            2026-12-01,Coffee,4.50,,95.50\n2026-12-02,Pay,,\"1,000.00\",\"1,095.50\"\n";
        let m = inspect(csv, CAD).unwrap().mapping.unwrap();
        assert_eq!((m.skip_lines, m.has_header, m.date), (2, true, 0));
        assert_eq!(
            m.amount,
            AmountMapping::DebitCredit {
                debit: 2,
                credit: 3
            }
        );
        assert_eq!((m.description.as_slice(), m.balance), (&[1][..], Some(4)));
        let p = preview(csv, &m).unwrap();
        assert_eq!((p.count, p.total_in, p.total_out), (2, 100_000, -450));
    }

    #[test]
    fn guesses_european_layout() {
        let csv = "Fecha;Concepto;Importe;Saldo\n03.12.2026;Caf\u{e9};-4,50;1.095,50\n\
                   14.12.2026;N\u{f3}mina;1.000,00;2.095,50\n";
        let m = inspect(csv.as_bytes(), Currency::EUR)
            .unwrap()
            .mapping
            .unwrap();
        assert_eq!((m.delimiter, m.decimal_comma), (';', true));
        assert_eq!(m.date_format, "%d.%m.%Y");
        let p = preview(csv.as_bytes(), &m).unwrap();
        assert_eq!(p.rows[0].amount_minor, -450);
        assert_eq!(p.rows[1].amount_minor, 100_000);
    }

    #[test]
    fn flags_ambiguous_dates_and_reads_type_column() {
        let csv = b"Date,Name,Type,Amount\n01/02/2026,A,debit,5.00\n03/04/2026,B,credit,6.00\n";
        let i = inspect(csv, CAD).unwrap();
        assert!(i.date_ambiguous);
        let p = preview(csv, &i.mapping.unwrap()).unwrap();
        assert_eq!((p.total_in, p.total_out), (600, -500));
        let clear = b"Date,Name,Amount\n01/22/2026,A,-5.00\n";
        assert!(!inspect(clear, CAD).unwrap().date_ambiguous);
    }

    #[test]
    fn bad_rows_are_reported() {
        let good = b"Date,Name,Amount\n2026-12-01,A,-5.00\n2026-12-02,B,-6.00\n";
        let m = inspect(good, CAD).unwrap().mapping.unwrap();
        let broken = b"Date,Name,Amount\n2026-12-01,A,-5.00\nTotal,,x\n";
        let p = preview(broken, &m).unwrap();
        assert_eq!(p.count, 1);
        assert!(p.errors[0].starts_with("row 2, "));
    }

    #[test]
    fn newest_first_balances() {
        let csv = b"Date,Name,Amount,Balance\n2026-12-02,C,-1.00,7.00\n2026-12-02,B,-2.00,8.00\n\
            2026-12-01,A,-3.00,10.00\n";
        let m = inspect(csv, CAD).unwrap().mapping.unwrap();
        let b = CsvConnector::new(1, m).balances(csv).unwrap();
        let got: Vec<i64> = b.iter().map(|p| p.balance_minor).collect();
        assert_eq!(got, vec![1000, 700]);
    }
}
