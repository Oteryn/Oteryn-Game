//! Explicit local operator publication; no web identity, distribution or gameplay authority.
#[cfg(test)]
use std::path::PathBuf;

pub use oteryn_gameplay_dispatch_core::gameplay_transport::bulletin::BulletinSource;

#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
mod tests;
