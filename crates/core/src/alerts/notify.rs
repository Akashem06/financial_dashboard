/************************************************************************************************
 * @file   notify.rs
 *
 * @brief  Alert delivery channels (ntfy push, generic webhook) and dispatch
 *
 * @date   2026-12-19
 * @author Aryan Kashem
 ************************************************************************************************/
//! Alert delivery channels (ntfy push, generic webhook) and dispatch

use super::{Severity, StoredAlert};
use crate::secrets;
use anyhow::{anyhow, bail, Result};
use rusqlite::Connection;
use serde::{Deserialize, Serialize};

/// Sends that failed this many times stop retrying
const MAX_ATTEMPTS: i64 = 5;

/// Alerts older than this are not pushed, so a new channel does not get the whole history
const PUSH_WINDOW_DAYS: i64 = 7;

/// How much of an alert a channel receives
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Detail {
    /// Title only, no amounts or merchants
    Title,
    /// Title and body
    Full,
}

/// A configured delivery channel
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Channel {
    /// Row id, 0 for a channel not yet saved
    #[serde(default)]
    pub id: i64,
    /// Unique name, e.g. "phone"
    pub name: String,
    /// Notifier kind, ntfy or webhook
    pub kind: String,
    /// Kind specific settings, see `NtfyConfig` and `WebhookConfig`
    pub config: serde_json::Value,
    /// Quietest severity this channel receives
    pub min_severity: Severity,
    /// How much of each alert to send
    pub detail: Detail,
    /// Disabled channels are skipped
    pub enabled: bool,
}

/// What a notifier is asked to send
#[derive(Debug, Clone, Serialize)]
pub struct Message {
    /// Push-safe line
    pub title: String,
    /// Full detail, None when the channel is title-only
    pub body: Option<String>,
    /// How loud it is
    pub severity: Severity,
    /// Check id
    pub kind: String,
}

/// One delivery channel kind. Adding email or Telegram later is one impl plus a line in
/// `notifier_for`, checks do not change
pub trait Notifier {
    /// Send one message
    ///
    /// # Errors
    /// Returns an error if the send fails, it is retried on the next run
    fn send(&self, msg: &Message) -> Result<()>;
}

/// ntfy settings, url is the full topic url like https://ntfy.sh/my-topic
#[derive(Debug, Deserialize)]
pub struct NtfyConfig {
    /// Topic url
    pub url: String,
    /// Access token (tk_...) for protected topics
    pub token: Option<String>,
}

/// ntfy push, https://docs.ntfy.sh/publish/
pub struct Ntfy(NtfyConfig);

impl Notifier for Ntfy {
    fn send(&self, msg: &Message) -> Result<()> {
        let priority = match msg.severity {
            Severity::Info => "low",
            Severity::Warn => "default",
            Severity::Critical => "high",
        };
        /* ntfy headers must be latin-1, so non-ASCII titles go in the body */
        let (title, body) = if msg.title.is_ascii() {
            (
                msg.title.clone(),
                msg.body.clone().unwrap_or_else(|| msg.title.clone()),
            )
        } else {
            let b = msg.body.as_ref().map(|b| format!("{}\n{b}", msg.title));
            ("fin".to_owned(), b.unwrap_or_else(|| msg.title.clone()))
        };
        let mut req = ureq::post(&self.0.url)
            .set("Title", &title)
            .set("Priority", priority)
            .set("Tags", "moneybag");
        if let Some(t) = &self.0.token {
            req = req.set("Authorization", &format!("Bearer {t}"));
        }
        req.send_string(&body).map_err(http_error)?;
        Ok(())
    }
}

/// Webhook settings. format picks the JSON shape, generic, discord or slack
#[derive(Debug, Deserialize)]
pub struct WebhookConfig {
    /// Endpoint url
    pub url: String,
    /// Payload shape, generic by default
    #[serde(default)]
    pub format: Option<String>,
}

/// POST a JSON payload, covers Discord, Slack, Home Assistant and anything else with a url
pub struct Webhook(WebhookConfig);

impl Notifier for Webhook {
    fn send(&self, msg: &Message) -> Result<()> {
        let text = match &msg.body {
            Some(b) => format!("{}\n{b}", msg.title),
            None => msg.title.clone(),
        };
        let payload = match self.0.format.as_deref().unwrap_or("generic") {
            "discord" => serde_json::json!({ "content": text }),
            "slack" => serde_json::json!({ "text": text }),
            "generic" => serde_json::to_value(msg)?,
            other => bail!("unknown webhook format {other:?}, use generic, discord or slack"),
        };
        ureq::post(&self.0.url)
            .set("Content-Type", "application/json")
            .send_string(&payload.to_string())
            .map_err(http_error)?;
        Ok(())
    }
}

fn http_error(e: ureq::Error) -> anyhow::Error {
    match e {
        ureq::Error::Status(code, r) => {
            let text = r.into_string().unwrap_or_default();
            anyhow!(
                "HTTP {code}: {}",
                text.chars().take(200).collect::<String>()
            )
        }
        other => anyhow!("network error: {other}"),
    }
}

/// Build the notifier for a channel
///
/// # Errors
/// Returns an error for an unknown kind or a config missing its fields
pub fn notifier_for(ch: &Channel) -> Result<Box<dyn Notifier>> {
    let mut config = ch.config.clone();
    for field in SECRET_FIELDS {
        if config[field].as_str() == Some(secrets::MARKER) {
            let v = secrets::get(&secret_key(&ch.name, field))?
                .ok_or_else(|| anyhow!("channel {:?} lost its {field}, add it again", ch.name))?;
            config[field] = v.into();
        }
    }
    let bad = |e: serde_json::Error| anyhow!("channel {:?} config: {e}", ch.name);
    Ok(match ch.kind.as_str() {
        "ntfy" => Box::new(Ntfy(serde_json::from_value(config).map_err(bad)?)),
        "webhook" => Box::new(Webhook(serde_json::from_value(config).map_err(bad)?)),
        other => bail!("unknown channel kind {other:?}, use ntfy or webhook"),
    })
}

/// Message for an alert at a channel's detail level
pub fn message(a: &StoredAlert, detail: Detail) -> Message {
    Message {
        title: a.title.clone(),
        body: (detail == Detail::Full).then(|| a.body.clone()),
        severity: a.severity,
        kind: a.kind.clone(),
    }
}

/// Config fields that carry credentials. Discord and Slack put the secret in the url itself
const SECRET_FIELDS: [&str; 2] = ["url", "token"];

/// Credential store name of a channel field
fn secret_key(channel: &str, field: &str) -> String {
    format!("channel:{channel}:{field}")
}

// ── Channel storage ───────────────────────────────────────────────────────────

fn row_to_channel(r: &rusqlite::Row<'_>) -> rusqlite::Result<Channel> {
    let cfg: String = r.get(3)?;
    let detail: String = r.get(5)?;
    Ok(Channel {
        id: r.get(0)?,
        name: r.get(1)?,
        kind: r.get(2)?,
        config: serde_json::from_str(&cfg).unwrap_or_default(),
        min_severity: Severity::parse(&r.get::<_, String>(4)?),
        detail: if detail == "full" {
            Detail::Full
        } else {
            Detail::Title
        },
        enabled: r.get(6)?,
    })
}

/// Every channel, by name
///
/// # Errors
/// Returns an error if the query fails
pub fn list_channels(conn: &Connection) -> Result<Vec<Channel>> {
    let mut stmt = conn.prepare(
        "SELECT id, name, kind, config_json, min_severity, detail, enabled
         FROM alert_channels ORDER BY name",
    )?;
    let rows = stmt
        .query_map([], row_to_channel)?
        .collect::<rusqlite::Result<_>>()?;
    Ok(rows)
}

/// Insert or update a channel by name, after checking its config builds a notifier
///
/// # Errors
/// Returns an error for a bad kind or config, or if the write fails
pub fn save_channel(conn: &Connection, ch: &Channel) -> Result<()> {
    notifier_for(ch)?;
    let mut config = ch.config.clone();
    for field in SECRET_FIELDS {
        if let Some(v) = config[field].as_str().filter(|v| *v != secrets::MARKER) {
            secrets::set(&secret_key(&ch.name, field), v)?;
            config[field] = secrets::MARKER.into();
        }
    }
    conn.execute(
        "INSERT INTO alert_channels(name, kind, config_json, min_severity, detail, enabled)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6)
         ON CONFLICT(name) DO UPDATE SET kind = excluded.kind, config_json = excluded.config_json,
             min_severity = excluded.min_severity, detail = excluded.detail,
             enabled = excluded.enabled",
        rusqlite::params![
            ch.name,
            ch.kind,
            config.to_string(),
            ch.min_severity.as_str(),
            if ch.detail == Detail::Full {
                "full"
            } else {
                "title"
            },
            ch.enabled
        ],
    )?;
    Ok(())
}

/// Delete a channel by name. Returns whether it existed
///
/// # Errors
/// Returns an error if the delete fails
pub fn remove_channel(conn: &Connection, name: &str) -> Result<bool> {
    for field in SECRET_FIELDS {
        secrets::remove(&secret_key(name, field))?;
    }
    Ok(conn.execute("DELETE FROM alert_channels WHERE name = ?1", [name])? > 0)
}

/// Send a test message through one channel, ignoring its severity filter
///
/// # Errors
/// Returns an error if the channel is unknown or the send fails
pub fn test_channel(conn: &Connection, name: &str) -> Result<()> {
    let ch = list_channels(conn)?
        .into_iter()
        .find(|c| c.name == name)
        .ok_or_else(|| anyhow!("no channel named {name:?}"))?;
    notifier_for(&ch)?.send(&Message {
        title: "fin alerts are connected".into(),
        body: (ch.detail == Detail::Full)
            .then(|| "Full detail is on, amounts and merchants will show here.".into()),
        severity: Severity::Info,
        kind: "test".into(),
    })
}

// ── Dispatch ──────────────────────────────────────────────────────────────────

/// Sends done by one dispatch
#[derive(Debug, Default, Clone, Serialize)]
pub struct DeliveryStats {
    /// Messages delivered
    pub sent: usize,
    /// Messages that failed, retried next run
    pub failed: usize,
    /// Last error seen, for display
    pub last_error: Option<String>,
}

/// Send every open, recent, unsnoozed alert each enabled channel has not received yet
///
/// # Errors
/// Returns an error if the DB cannot be read or written. Send failures are counted, not raised
pub fn dispatch(conn: &Connection) -> Result<DeliveryStats> {
    let mut stats = DeliveryStats::default();
    for ch in list_channels(conn)?.into_iter().filter(|c| c.enabled) {
        let notifier = match notifier_for(&ch) {
            Ok(n) => n,
            Err(e) => {
                stats.last_error = Some(e.to_string());
                continue;
            }
        };
        for a in pending(conn, ch.id)?
            .iter()
            .filter(|a| a.severity >= ch.min_severity)
        {
            let result = notifier.send(&message(a, ch.detail));
            let err = result.as_ref().err().map(|e| e.to_string());
            conn.execute(
                "INSERT INTO alert_deliveries(alert_id, channel_id, attempts, sent_at, last_error)
                 VALUES (?1, ?2, 1, CASE WHEN ?3 IS NULL THEN datetime('now') END, ?3)
                 ON CONFLICT(alert_id, channel_id) DO UPDATE SET attempts = attempts + 1,
                     sent_at = CASE WHEN ?3 IS NULL THEN datetime('now') END, last_error = ?3",
                rusqlite::params![a.id, ch.id, err],
            )?;
            match err {
                None => stats.sent += 1,
                Some(e) => {
                    stats.failed += 1;
                    stats.last_error = Some(format!("{}: {e}", ch.name));
                }
            }
        }
    }
    Ok(stats)
}

/// Alerts a channel still owes, oldest first
fn pending(conn: &Connection, channel_id: i64) -> Result<Vec<StoredAlert>> {
    let mut stmt = conn.prepare(&format!(
        "{} a WHERE a.acked_at IS NULL
           AND (a.snoozed_until IS NULL OR a.snoozed_until <= date('now', 'localtime'))
           AND a.created_at >= datetime('now', '-{PUSH_WINDOW_DAYS} days')
           AND NOT EXISTS (SELECT 1 FROM alert_deliveries d
                           WHERE d.alert_id = a.id AND d.channel_id = ?1
                             AND (d.sent_at IS NOT NULL OR d.attempts >= {MAX_ATTEMPTS}))
         ORDER BY a.created_at, a.id",
        super::SELECT_ALERT
    ))?;
    let rows = stmt
        .query_map([channel_id], super::row_to_alert)?
        .collect::<rusqlite::Result<_>>()?;
    Ok(rows)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db;
    use std::path::Path;

    #[test]
    fn channel_secrets_never_reach_the_db() {
        let c = db::open(Path::new(":memory:")).unwrap();
        db::migrate(&c).unwrap();
        let ch = Channel {
            id: 0,
            name: "t".into(),
            kind: "ntfy".into(),
            config: serde_json::json!({ "url": "https://ntfy.sh/hush", "token": "tk_1" }),
            min_severity: Severity::Warn,
            detail: Detail::Title,
            enabled: true,
        };
        save_channel(&c, &ch).unwrap();
        let raw: String = c
            .query_row("SELECT config_json FROM alert_channels", [], |r| r.get(0))
            .unwrap();
        assert!(!raw.contains("hush") && !raw.contains("tk_1"));
        /* Saving what we read back keeps the stored secret */
        let mut back = list_channels(&c).unwrap().remove(0);
        back.enabled = false;
        save_channel(&c, &back).unwrap();
        assert_eq!(
            secrets::get("channel:t:url").unwrap().as_deref(),
            Some("https://ntfy.sh/hush")
        );
        remove_channel(&c, "t").unwrap();
        assert!(secrets::get("channel:t:url").unwrap().is_none());
    }
}
