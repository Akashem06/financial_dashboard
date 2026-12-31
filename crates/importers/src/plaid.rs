/// Plaid connector — links bank accounts via browser OAuth and syncs transactions.
///
/// Sign convention: Plaid reports positive = debit (money out), negative = credit (money in).
/// We invert to match fin's convention: negative = money out, positive = money in.
///
/// Pending transactions are skipped; only posted transactions are imported.
use anyhow::{anyhow, bail, Result};
use fin_core::pipeline::{import_file, BalancePoint, Connector, NewTransaction, RawRow, TxnMeta};
use fin_core::{secrets, Currency};
use rusqlite::{Connection, OptionalExtension};
use serde_json::Value;
use std::collections::BTreeMap;

// ── API client ────────────────────────────────────────────────────────────────

struct Client {
    client_id: String,
    secret: String,
    base: &'static str,
}

/// Days of history asked for on first link, Plaid's maximum. Fixed once an item exists
const MAX_HISTORY_DAYS: u32 = 730;

/// Full pagination passes tried before a sync gives up
const SYNC_ATTEMPTS: u32 = 5;

/// Plaid error code for data that changed between pages
const MUTATION_ERROR: &str = "TRANSACTIONS_SYNC_MUTATION_DURING_PAGINATION";

impl Client {
    fn new(client_id: &str, secret: &str, env: &str) -> Self {
        Self {
            client_id: client_id.into(),
            secret: secret.into(),
            base: if env == "sandbox" {
                "https://sandbox.plaid.com"
            } else {
                "https://production.plaid.com"
            },
        }
    }

    fn post(&self, path: &str, mut body: Value) -> Result<Value> {
        body["client_id"] = Value::String(self.client_id.clone());
        body["secret"] = Value::String(self.secret.clone());
        let url = format!("{}{}", self.base, path);

        let resp_text = match ureq::post(&url)
            .set("Content-Type", "application/json")
            .send_string(&body.to_string())
        {
            Ok(r) => r.into_string()?,
            Err(ureq::Error::Status(_, r)) => {
                let text = r.into_string().unwrap_or_default();
                let v: Value = serde_json::from_str(&text).unwrap_or_default();
                bail!(
                    "Plaid error {}: {}",
                    v["error_code"].as_str().unwrap_or("UNKNOWN"),
                    v["error_message"].as_str().unwrap_or(&text)
                );
            }
            Err(e) => bail!("Plaid network error at {path}: {e}"),
        };

        Ok(serde_json::from_str(&resp_text)?)
    }

    fn create_link_token(&self) -> Result<String> {
        let resp = self.post(
            "/link/token/create",
            serde_json::json!({
                "user": { "client_user_id": "fin-user" },
                "client_name": "fin",
                "products": ["transactions"],
                "transactions": { "days_requested": MAX_HISTORY_DAYS },
                "country_codes": ["CA", "US"],
                "language": "en"
            }),
        )?;
        resp["link_token"]
            .as_str()
            .map(|s| s.to_owned())
            .ok_or_else(|| anyhow!("no link_token in Plaid response"))
    }

    fn exchange_token(&self, public_token: &str) -> Result<(String, String)> {
        let resp = self.post(
            "/item/public_token/exchange",
            serde_json::json!({ "public_token": public_token }),
        )?;
        let access = resp["access_token"]
            .as_str()
            .ok_or_else(|| anyhow!("no access_token"))?
            .to_owned();
        let item = resp["item_id"]
            .as_str()
            .ok_or_else(|| anyhow!("no item_id"))?
            .to_owned();
        Ok((access, item))
    }

    fn get_accounts(&self, access_token: &str) -> Result<Value> {
        self.post(
            "/accounts/get",
            serde_json::json!({ "access_token": access_token }),
        )
    }

    fn sync_page(&self, access_token: &str, cursor: Option<&str>) -> Result<Value> {
        let mut body = serde_json::json!({ "access_token": access_token });
        if let Some(c) = cursor {
            body["cursor"] = Value::String(c.to_owned());
        }
        self.post("/transactions/sync", body)
    }

    /// Fetch every page from `cursor` on, before any is applied. Restarts from `cursor` when
    /// the data changes mid-pagination, as Plaid requires
    fn sync_all(&self, access_token: &str, cursor: Option<&str>) -> Result<Vec<Value>> {
        for attempt in 1..=SYNC_ATTEMPTS {
            match self.sync_pages(access_token, cursor) {
                Err(e) if attempt < SYNC_ATTEMPTS && e.to_string().contains(MUTATION_ERROR) => {
                    std::thread::sleep(std::time::Duration::from_secs(2 * u64::from(attempt)));
                }
                r => return r,
            }
        }
        bail!("Plaid data kept changing during sync, try again in a few minutes")
    }

    /// One pass over all pages, stopping at the first error
    fn sync_pages(&self, access_token: &str, cursor: Option<&str>) -> Result<Vec<Value>> {
        let mut pages = Vec::new();
        let mut cursor = cursor.map(str::to_owned);
        loop {
            let resp = self.sync_page(access_token, cursor.as_deref())?;
            let has_more = resp["has_more"].as_bool().unwrap_or(false);
            cursor = resp["next_cursor"].as_str().map(str::to_owned);
            pages.push(resp);
            if !has_more {
                return Ok(pages);
            }
        }
    }
}

// ── Connector (used by pipeline rebuild) ─────────────────────────────────────

pub struct PlaidConnector;

impl PlaidConnector {
    pub fn new() -> Self {
        Self
    }
}

impl Default for PlaidConnector {
    fn default() -> Self {
        Self::new()
    }
}

impl Connector for PlaidConnector {
    fn id(&self) -> &'static str {
        "plaid"
    }

    fn detect(&self, bytes: &[u8]) -> bool {
        let s = std::str::from_utf8(bytes).unwrap_or("");
        s.contains("\"added\"") && s.contains("\"next_cursor\"")
    }

    fn parse(&self, bytes: &[u8]) -> Result<Vec<RawRow>> {
        let v: Value = serde_json::from_slice(bytes)?;
        let added = v["added"]
            .as_array()
            .ok_or_else(|| anyhow!("plaid: no 'added' array"))?;
        let modified = v["modified"].as_array().map_or(&[][..], Vec::as_slice);
        Ok(added
            .iter()
            .chain(modified)
            .enumerate()
            .map(|(i, t)| RawRow {
                row_index: i,
                payload: t.to_string(),
            })
            .collect())
    }

    /// Corrected and removed transactions, Plaid sends both with the original id
    fn retracted(&self, bytes: &[u8]) -> Result<Vec<String>> {
        let v: Value = serde_json::from_slice(bytes)?;
        Ok(["modified", "removed"]
            .iter()
            .filter_map(|k| v[*k].as_array())
            .flatten()
            .filter_map(|t| t["transaction_id"].as_str().map(str::to_owned))
            .collect())
    }

    fn normalize(&self, raw: &RawRow) -> Result<Option<NewTransaction>> {
        let v: Value = serde_json::from_str(&raw.payload)?;

        if v["pending"].as_bool().unwrap_or(false) {
            return Ok(None);
        }

        let date = v["date"].as_str().unwrap_or("");
        if date.is_empty() {
            return Ok(None);
        }

        // Plaid positive = debit (out), negative = credit (in) → invert
        let currency_str = v["iso_currency_code"]
            .as_str()
            .or_else(|| v["unofficial_currency_code"].as_str())
            .unwrap_or("CAD");
        let currency: Currency = currency_str.parse()?;
        let amount_minor = -currency.minor_from_f64(v["amount"].as_f64().unwrap_or(0.0));
        if amount_minor == 0 {
            return Ok(None);
        }

        let name = v["merchant_name"]
            .as_str()
            .or_else(|| v["name"].as_str())
            .unwrap_or("Unknown")
            .trim()
            .to_owned();

        Ok(Some(NewTransaction {
            posted_date: date.to_owned(),
            amount_minor,
            currency,
            description_raw: name,
            fingerprint: String::new(),
            meta: plaid_meta(&v),
        }))
    }

    /// Current balance of the batch's account on the sync date.
    ///
    /// Plaid reports credit and loan balances as amount owed (positive), we flip them to
    /// negative so they match the ledger sign convention.
    fn balances(&self, bytes: &[u8]) -> Result<Vec<BalancePoint>> {
        let v: Value = serde_json::from_slice(bytes)?;
        let Some(date) = v["balance_date"].as_str() else {
            return Ok(Vec::new());
        };
        let points = v["accounts"]
            .as_array()
            .map(|a| a.as_slice())
            .unwrap_or_default()
            .iter()
            .filter_map(|a| {
                let current = a["balances"]["current"].as_f64()?;
                let owed = matches!(a["type"].as_str(), Some("credit") | Some("loan"));
                let currency: Currency = a["balances"]["iso_currency_code"]
                    .as_str()
                    .unwrap_or("CAD")
                    .parse()
                    .ok()?;
                let minor = currency.minor_from_f64(current);
                Some(BalancePoint {
                    date: date.to_owned(),
                    balance_minor: if owed { -minor } else { minor },
                })
            })
            .collect();
        Ok(points)
    }
}

/// Structured fields from a Plaid transaction (merchant, location, PFC detailed category)
fn plaid_meta(v: &Value) -> TxnMeta {
    let s = |x: &Value| {
        x.as_str()
            .map(str::trim)
            .filter(|t| !t.is_empty())
            .map(str::to_owned)
    };
    TxnMeta {
        merchant: s(&v["merchant_name"]).or_else(|| s(&v["name"])),
        merchant_city: s(&v["location"]["city"]),
        merchant_country: s(&v["location"]["country"]),
        source_category: s(&v["personal_finance_category"]["detailed"]),
        source_type: s(&v["payment_channel"]),
        external_id: s(&v["transaction_id"]),
    }
}

// ── Link flow ─────────────────────────────────────────────────────────────────

pub struct LinkResult {
    pub access_token: String,
    pub item_id: String,
    pub institution: String,
}

/// Run the full Plaid Link OAuth flow in the system browser.
/// Starts a local HTTP server, opens the browser, and waits for the callback.
pub fn run_link(client_id: &str, secret: &str, env: &str) -> Result<LinkResult> {
    let client = Client::new(client_id, secret, env);
    let link_token = client.create_link_token()?;
    let (public_token, institution) = serve_link_ui(&link_token)?;
    let (access_token, item_id) = client.exchange_token(&public_token)?;
    Ok(LinkResult {
        access_token,
        item_id,
        institution,
    })
}

/// Create a Plaid link token for use in the Tauri frontend (Plaid Link JS runs in WebView2).
pub fn create_link_token(client_id: &str, secret: &str, env: &str) -> Result<String> {
    Client::new(client_id, secret, env).create_link_token()
}

/// Exchange a public_token from Plaid Link JS, store the item, and create fin accounts.
pub fn exchange_and_store(
    conn: &Connection,
    client_id: &str,
    secret: &str,
    env: &str,
    public_token: &str,
    institution: &str,
) -> Result<()> {
    let client = Client::new(client_id, secret, env);
    let (access_token, item_id) = client.exchange_token(public_token)?;
    let result = LinkResult {
        access_token,
        item_id,
        institution: institution.to_owned(),
    };
    store_item(conn, client_id, secret, env, &result)
}

/// Store a linked item in the DB and auto-create fin accounts for all Plaid accounts.
pub fn store_item(
    conn: &Connection,
    client_id: &str,
    secret: &str,
    env: &str,
    result: &LinkResult,
) -> Result<()> {
    /* Token goes to the credential store first, so the DB never holds it */
    secrets::set(&token_key(&result.item_id), &result.access_token)?;
    conn.execute(
        "INSERT OR IGNORE INTO plaid_items(item_id, access_token, institution)
         VALUES (?1, ?2, ?3)",
        rusqlite::params![result.item_id, secrets::MARKER, result.institution],
    )?;
    let item_row_id: i64 = conn.query_row(
        "SELECT id FROM plaid_items WHERE item_id = ?1",
        [&result.item_id],
        |r| r.get(0),
    )?;

    let client = Client::new(client_id, secret, env);
    let accts_resp = client.get_accounts(&result.access_token)?;
    let accts = accts_resp["accounts"]
        .as_array()
        .ok_or_else(|| anyhow!("no accounts in Plaid response"))?;

    for acct in accts {
        let plaid_acct_id = acct["account_id"].as_str().unwrap_or("");
        let name = acct["name"].as_str().unwrap_or("Account");
        let mask = acct["mask"].as_str().unwrap_or("");
        let ptype = acct["type"].as_str().unwrap_or("depository");
        let psubtype = acct["subtype"].as_str().unwrap_or("");
        let currency = acct["balances"]["iso_currency_code"]
            .as_str()
            .unwrap_or("CAD");

        let kind = plaid_account_kind(ptype, psubtype);
        let fin_name = if mask.is_empty() {
            format!("{} {}", result.institution, name)
        } else {
            format!("{} {} (...{})", result.institution, name, mask)
        };

        conn.execute(
            "INSERT OR IGNORE INTO accounts(name, institution, kind, currency)
             VALUES (?1, ?2, ?3, ?4)",
            rusqlite::params![fin_name, result.institution, kind, currency],
        )?;
        let account_id: i64 = conn.query_row(
            "SELECT id FROM accounts WHERE name = ?1",
            [&fin_name],
            |r| r.get(0),
        )?;

        conn.execute(
            "INSERT OR IGNORE INTO plaid_account_map(plaid_account_id, account_id, plaid_item_id)
             VALUES (?1, ?2, ?3)",
            rusqlite::params![plaid_acct_id, account_id, item_row_id],
        )?;

        println!("  → account: {fin_name} ({kind}, {currency})");
    }

    Ok(())
}

/// Revoke a linked item at Plaid and forget it locally. Its fin accounts and transactions are kept
///
/// `key` is the Plaid item id or the institution name. Returns the institution name
pub fn unlink(
    conn: &Connection,
    client_id: &str,
    secret: &str,
    env: &str,
    key: &str,
) -> Result<String> {
    let (row_id, item_id, stored, institution): (i64, String, String, String) = conn
        .query_row(
            "SELECT id, item_id, access_token, institution FROM plaid_items
             WHERE item_id = ?1 OR institution = ?1 COLLATE NOCASE",
            [key],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
        )
        .map_err(|_| anyhow!("no linked Plaid item matches '{key}'"))?;

    let token = access_token(conn, &item_id, stored)?;
    Client::new(client_id, secret, env)
        .post("/item/remove", serde_json::json!({ "access_token": token }))?;

    conn.execute(
        "DELETE FROM plaid_account_map WHERE plaid_item_id = ?1",
        [row_id],
    )?;
    conn.execute("DELETE FROM plaid_items WHERE id = ?1", [row_id])?;
    secrets::remove(&token_key(&item_id))?;
    Ok(institution)
}

/// Credential store name of an item's access token
fn token_key(item_id: &str) -> String {
    format!("plaid:{item_id}")
}

/// Access token of a linked item. Tokens stored in the DB by older versions move to the
/// credential store on first use
fn access_token(conn: &Connection, item_id: &str, stored: String) -> Result<String> {
    let key = token_key(item_id);
    if stored != secrets::MARKER {
        secrets::set(&key, &stored)?;
        conn.execute(
            "UPDATE plaid_items SET access_token = ?1 WHERE item_id = ?2",
            [secrets::MARKER, item_id],
        )?;
        return Ok(stored);
    }
    secrets::get(&key)?
        .ok_or_else(|| anyhow!("the access token for this bank is missing, link it again"))
}

fn plaid_account_kind(plaid_type: &str, subtype: &str) -> &'static str {
    match (plaid_type, subtype) {
        ("depository", "checking") | ("depository", "chequing") => "chequing",
        ("depository", _) => "savings",
        ("credit", _) => "credit_card",
        ("investment", _) => "investment",
        ("loan", _) => "loan",
        _ => "savings",
    }
}

// ── Sync ──────────────────────────────────────────────────────────────────────

/// Outcome of a Plaid sync
pub struct SyncResult {
    /// New transactions written to the ledger
    pub inserted: usize,
    /// What the categorize pass did afterwards
    pub stats: fin_core::classify::RunStats,
}

/// Change lists in a sync page
const CHANGE_KINDS: [&str; 3] = ["added", "modified", "removed"];

/// One account's part of a sync page, by change kind
type Changes = BTreeMap<&'static str, Vec<Value>>;

/// Plaid account of a transaction we already hold, removed entries may leave it out
fn account_of(conn: &Connection, txn_id: Option<&str>) -> Result<String> {
    Ok(conn
        .query_row(
            "SELECT m.plaid_account_id FROM transactions t
             JOIN plaid_account_map m ON m.account_id = t.account_id WHERE t.external_id = ?1",
            [txn_id.unwrap_or("")],
            |r| r.get(0),
        )
        .optional()?
        .unwrap_or_default())
}

/// Sync all linked Plaid items, importing new transactions into the ledger.
pub fn run_sync(conn: &Connection, client_id: &str, secret: &str, env: &str) -> Result<SyncResult> {
    struct Item {
        id: i64,
        item_id: String,
        stored_token: String,
        cursor: Option<String>,
        institution: String,
    }

    let mut stmt =
        conn.prepare("SELECT id, access_token, cursor, institution, item_id FROM plaid_items")?;
    let items: Vec<Item> = stmt
        .query_map([], |r| {
            Ok(Item {
                id: r.get(0)?,
                stored_token: r.get(1)?,
                item_id: r.get(4)?,
                cursor: r.get(2)?,
                institution: r.get(3)?,
            })
        })?
        .collect::<rusqlite::Result<_>>()?;

    if items.is_empty() {
        return Ok(SyncResult {
            inserted: 0,
            stats: fin_core::classify::RunStats::default(),
        });
    }

    let client = Client::new(client_id, secret, env);
    let connector = PlaidConnector::new();
    let mut total_inserted = 0usize;

    for item in &items {
        let token = access_token(conn, &item.item_id, item.stored_token.clone())?;

        let pages = client.sync_all(&token, item.cursor.as_deref())?;
        let status = pages
            .last()
            .and_then(|p| p["transactions_update_status"].as_str())
            .unwrap_or("TRANSACTIONS_UPDATE_STATUS_UNKNOWN")
            .to_owned();

        /* Sync pages only list accounts that have transactions on that page, so balances come from here */
        let accounts = client.get_accounts(&token)?["accounts"]
            .as_array()
            .cloned()
            .unwrap_or_default();

        for resp in pages {
            let next_cursor = resp["next_cursor"].as_str().unwrap_or("").to_owned();
            let has_more = resp["has_more"].as_bool().unwrap_or(false);

            /* Split each change list by Plaid account, every account maps to its own fin account */
            let mut by_acct: BTreeMap<String, Changes> = BTreeMap::new();
            for kind in CHANGE_KINDS {
                for txn in resp[kind].as_array().into_iter().flatten() {
                    let aid = match txn["account_id"].as_str() {
                        Some(a) => a.to_owned(),
                        None => account_of(conn, txn["transaction_id"].as_str())?,
                    };
                    let acct = by_acct.entry(aid).or_default();
                    acct.entry(kind).or_default().push(txn.clone());
                }
            }

            /* On the last page, make sure every account gets a batch so its balance is stored */
            if !has_more {
                for a in &accounts {
                    if let Some(aid) = a["account_id"].as_str() {
                        by_acct.entry(aid.to_owned()).or_default();
                    }
                }
            }
            let today = chrono::Local::now().format("%Y-%m-%d").to_string();

            for (plaid_acct_id, changes) in &by_acct {
                let account_id: Option<i64> = conn
                    .query_row(
                        "SELECT account_id FROM plaid_account_map WHERE plaid_account_id = ?1",
                        [plaid_acct_id],
                        |r| r.get(0),
                    )
                    .ok();
                let Some(account_id) = account_id else {
                    continue;
                };

                let acct: Vec<&Value> = if has_more {
                    Vec::new()
                } else {
                    accounts
                        .iter()
                        .filter(|a| a["account_id"].as_str() == Some(plaid_acct_id.as_str()))
                        .collect()
                };
                let list = |k: &str| changes.get(k).cloned().unwrap_or_default();
                let batch = serde_json::json!({
                    "added": list("added"),
                    "modified": list("modified"),
                    "removed": list("removed"),
                    "next_cursor": next_cursor,
                    "has_more": false,
                    "accounts": acct,
                    "balance_date": today,
                });
                let bytes = batch.to_string().into_bytes();
                let ts = chrono::Utc::now().format("%Y%m%d%H%M%S");
                let filename = format!("plaid_{plaid_acct_id}_{ts}.json");

                let res = import_file(conn, &connector, account_id, &filename, &bytes)?;
                total_inserted += res.inserted;
            }

            if !next_cursor.is_empty() {
                conn.execute(
                    "UPDATE plaid_items SET cursor = ?1, last_synced = datetime('now') WHERE id = ?2",
                    rusqlite::params![next_cursor, item.id],
                )?;
            }
        }

        eprintln!("  synced: {} ({status})", item.institution);
    }

    Ok(SyncResult {
        inserted: total_inserted,
        stats: fin_core::classify::run(conn)?,
    })
}

// ── Local HTTP server for Link flow ──────────────────────────────────────────

fn serve_link_ui(link_token: &str) -> Result<(String, String)> {
    use std::net::TcpListener;

    let listener = TcpListener::bind("127.0.0.1:0")?;
    let port = listener.local_addr()?.port();
    let url = format!("http://127.0.0.1:{port}/");

    let html = format!(
        r#"<!DOCTYPE html>
<html>
<head>
<meta charset="utf-8">
<title>Connect Bank — fin</title>
<style>
  *{{box-sizing:border-box}}
  body{{font-family:system-ui,sans-serif;display:flex;align-items:center;
        justify-content:center;height:100vh;margin:0;background:#0f0f0f;color:#eee}}
  .card{{text-align:center;max-width:400px;padding:40px}}
  h2{{font-size:1.4rem;margin:0 0 10px}}
  p{{color:#888;margin:0 0 28px;font-size:.9rem;line-height:1.5}}
  button{{background:#2563eb;color:#fff;border:none;padding:14px 32px;
          border-radius:8px;font-size:1rem;font-weight:600;cursor:pointer}}
  button:hover{{background:#1d4ed8}}
  button:disabled{{background:#334155;cursor:default;color:#888}}
  #err{{color:#f87171;font-size:.85rem;margin-top:16px}}
</style>
</head>
<body>
<div class="card">
  <h2>Connect your bank</h2>
  <p>Click the button below to securely log in through Plaid.</p>
  <button id="btn" onclick="openLink()" disabled>Loading…</button>
  <div id="err"></div>
</div>
<script>
var handler = null;
function initHandler() {{
  try {{
    handler = Plaid.create({{
      token: '{link_token}',
      onSuccess: function(pt, meta) {{
        document.querySelector('.card').innerHTML =
          '<h2>&#x2713; Connected</h2>' +
          '<p style="color:#4ade80">Linked to ' + meta.institution.name +
          '.<br>You may close this window.</p>';
        fetch('/callback', {{
          method: 'POST',
          headers: {{'Content-Type': 'application/json'}},
          body: JSON.stringify({{public_token: pt, institution: meta.institution.name}})
        }});
      }},
      onExit: function(err) {{
        document.getElementById('btn').disabled = false;
        if (err) document.getElementById('err').textContent = err.error_message || 'Cancelled';
      }}
    }});
    document.getElementById('btn').disabled = false;
    document.getElementById('btn').textContent = 'Connect bank account';
  }} catch(e) {{
    document.getElementById('err').textContent = 'Plaid error: ' + e.message;
  }}
}}
function plaidFailed() {{
  document.getElementById('err').textContent =
    'Could not load Plaid SDK, check internet connection.';
}}
function openLink() {{
  if (!handler) return;
  document.getElementById('btn').disabled = true;
  handler.open();
}}
</script>
<script src="https://cdn.plaid.com/link/v2/stable/link-initialize.js"
  onload="initHandler()" onerror="plaidFailed()"></script>
</body>
</html>"#
    );

    println!("\nOpening bank login…");
    println!("If the browser doesn't open, paste this URL into Chrome: {url}\n");
    open_browser(&url);

    // Request loop — serve HTML at "/" and wait for /callback.
    use std::io::{BufRead, BufReader, Read, Write};
    loop {
        let (stream, _) = listener.accept()?;
        let mut write_stream = stream.try_clone()?;
        let mut reader = BufReader::new(stream);

        let mut req_line = String::new();
        reader.read_line(&mut req_line)?;
        let parts: Vec<&str> = req_line.split_whitespace().collect();
        let method = parts.first().copied().unwrap_or("GET");
        let path = parts.get(1).copied().unwrap_or("/");

        let mut content_length = 0usize;
        loop {
            let mut line = String::new();
            reader.read_line(&mut line)?;
            if line.trim().is_empty() {
                break;
            }
            if line.to_lowercase().starts_with("content-length:") {
                content_length = line
                    .split_once(':')
                    .map(|(_, v)| v.trim().parse().unwrap_or(0))
                    .unwrap_or(0);
            }
        }

        let body = if method == "POST" && content_length > 0 {
            let mut buf = vec![0u8; content_length];
            reader.read_exact(&mut buf)?;
            String::from_utf8_lossy(&buf).into_owned()
        } else {
            String::new()
        };

        match path {
            "/" => {
                let resp = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\n\r\n{}",
                    html.len(), html
                );
                write_stream.write_all(resp.as_bytes())?;
            }
            "/callback" if method == "POST" => {
                write_stream.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 0\r\n\r\n")?;
                let v: Value = serde_json::from_str(&body).unwrap_or_default();
                let pt = v["public_token"].as_str().unwrap_or("").to_owned();
                let inst = v["institution"].as_str().unwrap_or("").to_owned();
                if !pt.is_empty() {
                    return Ok((pt, inst));
                }
            }
            "/exit" => {
                write_stream.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 0\r\n\r\n")?;
                bail!("Plaid Link flow was cancelled");
            }
            _ => {
                write_stream.write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\n\r\n")?;
            }
        }
    }
}

fn open_browser(url: &str) {
    #[cfg(target_os = "windows")]
    {
        // Open in --app mode (no extensions, no uBlock) if Chrome/Edge is available.
        // Fall back to default browser via `start`.
        let chrome_paths = [
            r"C:\Program Files\Google\Chrome\Application\chrome.exe",
            r"C:\Program Files (x86)\Google\Chrome\Application\chrome.exe",
            r"C:\Program Files\Microsoft\Edge\Application\msedge.exe",
            r"C:\Program Files (x86)\Microsoft\Edge\Application\msedge.exe",
        ];
        for path in chrome_paths {
            if std::path::Path::new(path).exists() {
                let result = std::process::Command::new(path)
                    .arg(format!("--app={url}")) // must be --app=URL, not --app URL
                    .arg("--new-window")
                    .spawn();
                if result.is_ok() {
                    return;
                }
            }
        }
        // Fallback: default browser
        std::process::Command::new("cmd")
            .args(["/c", "start", "", url])
            .spawn()
            .ok();
    }
    #[cfg(target_os = "macos")]
    {
        std::process::Command::new("open").arg(url).spawn().ok();
    }
    #[cfg(target_os = "linux")]
    {
        std::process::Command::new("xdg-open").arg(url).spawn().ok();
    }
}
