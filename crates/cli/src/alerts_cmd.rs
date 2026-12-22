/************************************************************************************************
 * @file   alerts_cmd.rs
 *
 * @brief  `fin check` and `fin alerts` commands, inbox, channels and thresholds
 *
 * @date   2026-12-19
 * @author Aryan Kashem
 ************************************************************************************************/
//! `fin check` and `fin alerts` commands, inbox, channels and thresholds

use anyhow::{bail, Result};
use clap::Subcommand;
use fin_core::alerts::notify::{self, Channel, Detail};
use fin_core::alerts::{self, AlertConfig, RunReport, Severity, StoredAlert};
use rusqlite::Connection;

/// `fin alerts` subcommands
#[derive(Subcommand)]
pub enum AlertsCmd {
    /// Show the inbox (open alerts), --all for dismissed ones too
    List {
        #[arg(long)]
        all: bool,
    },
    /// Dismiss an alert by id, or every open one with `all`
    Ack { id: String },
    /// Hide an alert for some days
    Snooze {
        id: i64,
        #[arg(long, default_value = "7")]
        days: i64,
    },
    /// List the checks and whether each is on
    Checks,
    /// Show thresholds, or change one, e.g. `config stale_days 14`
    Config {
        field: Option<String>,
        /// JSON value, e.g. 14, '["Rent"]' or '{"CIBC Chequing": 50000}'
        value: Option<String>,
    },
    /// Manage push channels
    Channel {
        #[command(subcommand)]
        action: ChannelCmd,
    },
}

/// `fin alerts channel` subcommands
#[derive(Subcommand)]
pub enum ChannelCmd {
    /// Add or replace a channel
    Add {
        name: String,
        /// ntfy or webhook
        #[arg(long)]
        kind: String,
        /// ntfy topic url (https://ntfy.sh/your-topic) or webhook url
        #[arg(long)]
        url: String,
        /// ntfy access token, for protected topics
        #[arg(long)]
        token: Option<String>,
        /// Webhook payload shape, generic, discord or slack
        #[arg(long)]
        format: Option<String>,
        /// Quietest severity sent, info, warn or critical
        #[arg(long, default_value = "warn")]
        min_severity: String,
        /// Send amounts and merchants too (default sends the title only)
        #[arg(long)]
        full: bool,
    },
    /// List channels
    List,
    /// Remove a channel
    Remove { name: String },
    /// Send a test message
    Test { name: String },
    /// Turn a channel on or off
    Enable {
        name: String,
        #[arg(long)]
        off: bool,
    },
}

fn today() -> chrono::NaiveDate {
    chrono::Local::now().date_naive()
}

/// `fin check`, run every check, store and push new alerts
pub fn cmd_check(conn: &Connection, dry_run: bool, no_send: bool) -> Result<()> {
    if dry_run {
        let (found, errors) = alerts::preview(conn, today())?;
        println!(
            "{} alert(s) would be raised (nothing stored or sent):",
            found.len()
        );
        for a in &found {
            println!("  [{}] {}\n      {}", sev(a.severity), a.title, a.body);
        }
        print_errors(&errors);
        return Ok(());
    }
    let r = alerts::run(conn, today(), !no_send)?;
    print_report(&r);
    Ok(())
}

/// Short summary of a run, shared with the sync commands
pub fn print_report(r: &RunReport) {
    println!("Alerts {} new, {} already known", r.new.len(), r.repeats);
    for a in &r.new {
        println!("  [{}] {}", sev(a.severity), a.title);
    }
    let d = &r.delivery;
    if d.sent + d.failed > 0 {
        println!("Pushed {} ({} failed)", d.sent, d.failed);
    }
    if let Some(e) = &d.last_error {
        println!("  last push error {e}");
    }
    print_errors(&r.errors);
}

fn print_errors(errors: &[(String, String)]) {
    for (id, e) in errors {
        println!("  check {id} failed, {e}");
    }
}

fn sev(s: Severity) -> &'static str {
    match s {
        Severity::Info => "info",
        Severity::Warn => "WARN",
        Severity::Critical => "CRIT",
    }
}

/// `fin alerts ...`
pub fn cmd_alerts(conn: &Connection, action: AlertsCmd) -> Result<()> {
    match action {
        AlertsCmd::List { all } => print_inbox(&alerts::inbox(conn, today(), all)?),
        AlertsCmd::Ack { id } => {
            let n = if id == "all" {
                alerts::ack(conn, None)?
            } else {
                alerts::ack(conn, Some(id.parse()?))?
            };
            println!("Dismissed {n}.");
        }
        AlertsCmd::Snooze { id, days } => {
            let until = today() + chrono::Duration::days(days);
            alerts::snooze(conn, id, until)?;
            println!("Snoozed #{id} until {until}.");
        }
        AlertsCmd::Checks => {
            let cfg = AlertConfig::load(conn)?;
            for c in alerts::checks::registry() {
                let on = if cfg.disabled.iter().any(|d| d == c.id()) {
                    "off"
                } else {
                    "on "
                };
                println!("{on} {:<20} {}", c.id(), c.describe());
            }
            println!("\nTurn one off with `fin alerts config disabled '[\"id\"]'`.");
        }
        AlertsCmd::Config { field, value } => {
            let mut cfg = AlertConfig::load(conn)?;
            match (field, value) {
                (Some(f), Some(v)) => {
                    cfg.set_field(&f, &v)?;
                    cfg.save(conn)?;
                    println!("Set {f}.");
                }
                (Some(_), None) => bail!("give a value, e.g. `fin alerts config stale_days 14`"),
                _ => println!("{}", serde_json::to_string_pretty(&cfg)?),
            }
        }
        AlertsCmd::Channel { action } => cmd_channel(conn, action)?,
    }
    Ok(())
}

fn print_inbox(rows: &[StoredAlert]) {
    if rows.is_empty() {
        println!("Inbox is empty.");
        return;
    }
    for a in rows {
        let state = match (&a.acked_at, &a.snoozed_until) {
            (Some(_), _) => " (dismissed)",
            (None, Some(_)) => " (snoozed)",
            _ => "",
        };
        println!("#{:<4} [{}] {}{state}", a.id, sev(a.severity), a.title);
        println!(
            "       {}  {}",
            &a.created_at[..10.min(a.created_at.len())],
            a.body
        );
    }
}

fn cmd_channel(conn: &Connection, action: ChannelCmd) -> Result<()> {
    match action {
        ChannelCmd::Add {
            name,
            kind,
            url,
            token,
            format,
            min_severity,
            full,
        } => {
            let config = match kind.as_str() {
                "ntfy" => serde_json::json!({ "url": url, "token": token }),
                _ => serde_json::json!({ "url": url, "format": format }),
            };
            let min = match min_severity.as_str() {
                "info" | "warn" | "critical" => Severity::parse(&min_severity),
                other => bail!("unknown severity {other:?}, use info, warn or critical"),
            };
            let ch = Channel {
                id: 0,
                name: name.clone(),
                kind,
                config,
                min_severity: min,
                detail: if full { Detail::Full } else { Detail::Title },
                enabled: true,
            };
            notify::save_channel(conn, &ch)?;
            println!("Saved channel {name:?}. Try it with `fin alerts channel test {name}`.");
        }
        ChannelCmd::List => {
            for c in notify::list_channels(conn)? {
                let url = c.config["url"].as_str().unwrap_or("");
                println!(
                    "{:<12} {:<8} {:<8} {:<6} {:<4} {url}",
                    c.name,
                    c.kind,
                    c.min_severity.as_str(),
                    if c.detail == Detail::Full {
                        "full"
                    } else {
                        "title"
                    },
                    if c.enabled { "on" } else { "off" }
                );
            }
        }
        ChannelCmd::Remove { name } => {
            if !notify::remove_channel(conn, &name)? {
                bail!("no channel named {name:?}");
            }
            println!("Removed {name:?}.");
        }
        ChannelCmd::Test { name } => {
            notify::test_channel(conn, &name)?;
            println!("Sent.");
        }
        ChannelCmd::Enable { name, off } => {
            let mut ch = notify::list_channels(conn)?
                .into_iter()
                .find(|c| c.name == name)
                .ok_or_else(|| anyhow::anyhow!("no channel named {name:?}"))?;
            ch.enabled = !off;
            notify::save_channel(conn, &ch)?;
            println!("{name} {}.", if off { "off" } else { "on" });
        }
    }
    Ok(())
}
