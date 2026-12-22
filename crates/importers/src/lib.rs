pub mod cibc_ca;
pub mod cibc_us;
pub mod csv_generic;
pub mod plaid;
pub mod wise;

use anyhow::Result;
use fin_core::pipeline::{Connector, RebuildResult};
use rusqlite::Connection;

/// All known connectors, in detection-priority order.
pub fn all_connectors() -> Vec<Box<dyn Connector>> {
    vec![
        Box::new(cibc_ca::CibcCaCreditCard::new()), // 5-col before 4-col
        Box::new(cibc_ca::CibcCaChequing::new()),
        Box::new(cibc_us::CibcUsChecking::new()),
        Box::new(wise::WiseConnector::new()),
        Box::new(plaid::PlaidConnector::new()),
    ]
}

/// Look up a connector by its ID string (used by rebuild).
pub fn connector_by_id(id: &str) -> Option<Box<dyn Connector>> {
    all_connectors().into_iter().find(|c| c.id() == id)
}

/// Built-in connectors plus the ledger's saved CSV mappings
pub struct Registry(Vec<Box<dyn Connector>>);

impl Registry {
    /// Load every connector this ledger can use
    ///
    /// # Errors
    /// Returns an error if a saved mapping cannot be read
    pub fn load(conn: &Connection) -> Result<Self> {
        let mut all = all_connectors();
        for p in csv_generic::profiles(conn)? {
            all.push(Box::new(csv_generic::CsvConnector::new(p.id, p.mapping)));
        }
        Ok(Self(all))
    }

    /// First connector that recognizes the file, built-ins before saved mappings
    pub fn detect(&self, bytes: &[u8]) -> Option<&dyn Connector> {
        self.0.iter().find(|c| c.detect(bytes)).map(|c| c.as_ref())
    }

    /// Connector by id
    pub fn get(&self, id: &str) -> Option<&dyn Connector> {
        self.0.iter().find(|c| c.id() == id).map(|c| c.as_ref())
    }
}

/// Replay every raw import, saved CSV mappings included
///
/// # Errors
/// Returns an error if a file no longer parses, the old ledger is kept
pub fn rebuild(conn: &Connection) -> Result<RebuildResult> {
    let saved = csv_generic::profiles(conn)?;
    fin_core::pipeline::rebuild(conn, |id| {
        connector_by_id(id).or_else(|| {
            let p = saved.iter().find(|p| format!("csv:{}", p.id) == id)?;
            let c = csv_generic::CsvConnector::new(p.id, p.mapping.clone());
            Some(Box::new(c))
        })
    })
}
