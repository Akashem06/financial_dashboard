/************************************************************************************************
 * @file   categories.rs
 *
 * @brief  Add, rename, nest and merge categories
 *
 * @date   2026-12-19
 * @author Aryan Kashem
 ************************************************************************************************/
//! Add, rename, nest and merge categories

use crate::alerts::AlertConfig;
use anyhow::{anyhow, bail, Result};
use rusqlite::{Connection, OptionalExtension};
use serde::Serialize;

/// Transfer detection depends on this one, so it stays
const PROTECTED: &str = "Transfer";

/// A category with its place in the tree
#[derive(Debug, Serialize)]
pub struct Category {
    /// Row id
    pub id: i64,
    /// Display name
    pub name: String,
    /// expense, income or transfer
    pub kind: String,
    /// Parent category name
    pub parent: Option<String>,
    /// Transactions filed under it
    pub tx_count: i64,
    /// True when it cannot be renamed or merged away
    pub protected: bool,
}

/// Every category, by kind then name
///
/// # Errors
/// Returns an error if the query fails
pub fn list(conn: &Connection) -> Result<Vec<Category>> {
    let mut stmt = conn.prepare(
        "SELECT c.id, c.name, c.kind, p.name, COALESCE(c.builtin = ?1, 0),
                (SELECT COUNT(*) FROM transactions t WHERE t.category_id = c.id)
         FROM categories c LEFT JOIN categories p ON p.id = c.parent_id
         ORDER BY c.kind, c.name",
    )?;
    let rows = stmt
        .query_map([PROTECTED], |r| {
            Ok(Category {
                id: r.get(0)?,
                name: r.get(1)?,
                kind: r.get(2)?,
                parent: r.get(3)?,
                protected: r.get(4)?,
                tx_count: r.get(5)?,
            })
        })?
        .collect::<rusqlite::Result<_>>()?;
    Ok(rows)
}

fn id_kind(conn: &Connection, name: &str) -> Result<(i64, String)> {
    conn.query_row(
        "SELECT id, kind FROM categories WHERE name = ?1",
        [name],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )
    .optional()?
    .ok_or_else(|| anyhow!("no category named {name:?}"))
}

fn editable(conn: &Connection, name: &str) -> Result<(i64, String)> {
    let (id, kind) = id_kind(conn, name)?;
    let protected: bool = conn.query_row(
        "SELECT COALESCE(builtin = ?1, 0) FROM categories WHERE id = ?2",
        rusqlite::params![PROTECTED, id],
        |r| r.get(0),
    )?;
    if protected {
        bail!("{name} is used by transfer matching and cannot be changed");
    }
    Ok((id, kind))
}

fn clean_name(conn: &Connection, name: &str) -> Result<String> {
    let name = name.trim();
    if name.is_empty() || name.eq_ignore_ascii_case("uncategorized") {
        bail!("pick another category name");
    }
    let taken: bool = conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM categories WHERE name = ?1 COLLATE NOCASE)",
        [name],
        |r| r.get(0),
    )?;
    if taken {
        bail!("{name:?} already exists");
    }
    Ok(name.to_owned())
}

/// Add a category
///
/// # Errors
/// Returns an error if the name is taken or the kind is unknown
pub fn add(conn: &Connection, name: &str, kind: &str) -> Result<()> {
    if !matches!(kind, "expense" | "income" | "transfer") {
        bail!("unknown kind {kind:?}, use expense, income or transfer");
    }
    let name = clean_name(conn, name)?;
    conn.execute(
        "INSERT INTO categories(name, kind) VALUES (?1, ?2)",
        [&name, kind],
    )?;
    Ok(())
}

/// Rename a category everywhere it is used, plans and alert settings included
///
/// # Errors
/// Returns an error if the new name is taken or the category is protected
pub fn rename(conn: &Connection, from: &str, to: &str) -> Result<()> {
    let (id, _) = editable(conn, from)?;
    /* Changing only the case is fine */
    let to = if from.eq_ignore_ascii_case(to.trim()) {
        to.trim().to_owned()
    } else {
        clean_name(conn, to)?
    };
    let tx = conn.unchecked_transaction()?;
    tx.execute(
        "UPDATE categories SET name = ?1 WHERE id = ?2",
        rusqlite::params![to, id],
    )?;
    rename_text_uses(&tx, from, &to)?;
    tx.commit()?;
    Ok(())
}

/// Plans and alert settings refer to categories by name
fn rename_text_uses(conn: &Connection, from: &str, to: &str) -> Result<()> {
    /* A plan that already budgets the target keeps its own line plus this one */
    conn.execute(
        "UPDATE plan_expenses SET amount_per_month_minor = amount_per_month_minor + (
             SELECT s.amount_per_month_minor FROM plan_expenses s
             WHERE s.plan_id = plan_expenses.plan_id AND s.category = ?1 COLLATE NOCASE
               AND s.currency = plan_expenses.currency)
         WHERE category = ?2 COLLATE NOCASE AND ?1 != ?2 COLLATE NOCASE
           AND EXISTS (SELECT 1 FROM plan_expenses s
             WHERE s.plan_id = plan_expenses.plan_id AND s.category = ?1 COLLATE NOCASE
               AND s.currency = plan_expenses.currency)",
        [from, to],
    )?;
    conn.execute(
        "DELETE FROM plan_expenses WHERE category = ?1 COLLATE NOCASE AND ?1 != ?2 COLLATE NOCASE
           AND EXISTS (SELECT 1 FROM plan_expenses k WHERE k.plan_id = plan_expenses.plan_id
                         AND k.category = ?2 COLLATE NOCASE AND k.currency = plan_expenses.currency)",
        [from, to],
    )?;
    let clash: bool = conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM plan_expenses a JOIN plan_expenses b
             ON a.plan_id = b.plan_id AND a.id != b.id
             WHERE a.category = ?1 COLLATE NOCASE AND b.category = ?2 COLLATE NOCASE
               AND ?1 != ?2 COLLATE NOCASE)",
        [from, to],
        |r| r.get(0),
    )?;
    if clash {
        bail!("a plan budgets {from} and {to} in different currencies, change one of them first");
    }
    conn.execute(
        "UPDATE plan_expenses SET category = ?2 WHERE category = ?1 COLLATE NOCASE",
        [from, to],
    )?;
    let mut cfg = AlertConfig::load(conn)?;
    let mut changed = false;
    for c in cfg
        .budget_ignore
        .iter_mut()
        .filter(|c| c.eq_ignore_ascii_case(from))
    {
        *c = to.to_owned();
        changed = true;
    }
    if changed {
        cfg.save(conn)?;
    }
    Ok(())
}

/// Nest a category under another one of the same kind, or make it top level with None.
/// One level only, so a parent cannot itself be nested
///
/// # Errors
/// Returns an error if that would make a second level or mix kinds
pub fn set_parent(conn: &Connection, name: &str, parent: Option<&str>) -> Result<()> {
    let (id, kind) = id_kind(conn, name)?;
    let parent_id = match parent {
        None => None,
        Some(p) => {
            let (pid, pkind) = id_kind(conn, p)?;
            if pid == id {
                bail!("a category cannot be its own parent");
            }
            if pkind != kind {
                bail!("{p} is {pkind}, {name} is {kind}, both must be the same kind");
            }
            let nested: bool = conn.query_row(
                "SELECT EXISTS(SELECT 1 FROM categories WHERE id = ?1 AND parent_id IS NOT NULL)
                     OR EXISTS(SELECT 1 FROM categories WHERE parent_id = ?2)",
                [pid, id],
                |r| r.get(0),
            )?;
            if nested {
                bail!("categories nest one level deep");
            }
            Some(pid)
        }
    };
    conn.execute(
        "UPDATE categories SET parent_id = ?1 WHERE id = ?2",
        rusqlite::params![parent_id, id],
    )?;
    Ok(())
}

/// Move everything filed under `from` into `into`, then delete `from`
///
/// # Errors
/// Returns an error if either is missing, they differ in kind, or `from` is protected
pub fn merge(conn: &Connection, from: &str, into: &str) -> Result<()> {
    let (from_id, from_kind) = editable(conn, from)?;
    let (into_id, into_kind) = id_kind(conn, into)?;
    if from_id == into_id {
        bail!("pick two different categories");
    }
    if from_kind != into_kind {
        bail!("{from} is {from_kind} and {into} is {into_kind}, both must be the same kind");
    }
    let tx = conn.unchecked_transaction()?;
    for (table, col) in [
        ("transactions", "category_id"),
        ("transactions", "suggested_category_id"),
        ("splits", "category_id"),
        ("rules", "category_id"),
        ("category_overrides", "category_id"),
        ("source_category_map", "category_id"),
    ] {
        tx.execute(
            &format!("UPDATE {table} SET {col} = ?1 WHERE {col} = ?2"),
            [into_id, from_id],
        )?;
    }
    tx.execute(
        "UPDATE categories SET parent_id = NULL WHERE parent_id = ?1",
        [from_id],
    )?;
    /* Same currency budgets add up, otherwise the target's own budget stays */
    tx.execute(
        "UPDATE budgets SET amount_minor = amount_minor + (SELECT b.amount_minor FROM budgets b
             WHERE b.category_id = ?2 AND b.currency = budgets.currency)
         WHERE category_id = ?1 AND EXISTS (SELECT 1 FROM budgets b
             WHERE b.category_id = ?2 AND b.currency = budgets.currency)",
        [into_id, from_id],
    )?;
    tx.execute(
        "UPDATE OR IGNORE budgets SET category_id = ?1 WHERE category_id = ?2",
        [into_id, from_id],
    )?;
    rename_text_uses(&tx, from, into)?;
    tx.execute("DELETE FROM categories WHERE id = ?1", [from_id])?;
    tx.commit()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::alerts::checks::testutil::{ledger, txn};
    use crate::db;

    fn cat_of(c: &Connection, id: i64) -> String {
        c.query_row(
            "SELECT c.name FROM transactions t JOIN categories c ON c.id = t.category_id WHERE t.id = ?1",
            [id],
            |r| r.get(0),
        )
        .unwrap()
    }

    #[test]
    fn rename_survives_migrate_and_updates_settings() {
        let c = ledger();
        rename(&c, "Rent", "Housing").unwrap();
        db::migrate(&c).unwrap();
        let names: Vec<String> = list(&c).unwrap().into_iter().map(|c| c.name).collect();
        assert!(names.contains(&"Housing".into()) && !names.contains(&"Rent".into()));
        assert_eq!(
            AlertConfig::load(&c).unwrap().budget_ignore,
            vec!["Housing"]
        );
        assert!(rename(&c, "Transfer", "X").is_err());
        assert!(rename(&c, "Housing", "groceries").is_err());
    }

    #[test]
    fn merge_moves_rows_and_budgets() {
        let c = ledger();
        let t = txn(&c, "2026-12-01", -500, "Cafe", Some("Restaurants"));
        c.execute_batch(
            "INSERT INTO budgets SELECT id, 1000, 'CAD' FROM categories
             WHERE name IN ('Restaurants', 'Groceries')",
        )
        .unwrap();
        merge(&c, "Restaurants", "Groceries").unwrap();
        assert_eq!(cat_of(&c, t), "Groceries");
        let b: i64 = c
            .query_row("SELECT SUM(amount_minor) FROM budgets", [], |r| r.get(0))
            .unwrap();
        assert_eq!(b, 2000);
        assert!(merge(&c, "Groceries", "Income").is_err());
    }

    #[test]
    fn nests_one_level() {
        let c = ledger();
        add(&c, "Food", "expense").unwrap();
        set_parent(&c, "Groceries", Some("Food")).unwrap();
        assert!(set_parent(&c, "Food", Some("Other")).is_err());
        assert!(set_parent(&c, "Rent", Some("Groceries")).is_err());
        assert!(set_parent(&c, "Rent", Some("Income")).is_err());
        set_parent(&c, "Groceries", None).unwrap();
    }
}
