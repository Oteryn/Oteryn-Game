//! Fail-closed admin agent: pinned policy, verification, durable stores and outbound channel.
pub mod channel;
pub mod config;
#[cfg(target_os = "linux")]
pub mod host_lifecycle;
mod node_admin;
pub mod placement_settlement;
pub mod policy;
mod read;
pub mod startup;
pub mod store;
pub mod verifier;

#[cfg(test)]
mod tests;
