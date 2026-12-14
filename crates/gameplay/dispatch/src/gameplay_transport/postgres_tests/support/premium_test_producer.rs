//! The Platform Premium mTLS producer fixture, mounted once for every PostgreSQL case
//! (clippy::duplicate_mod rejects one `#[path]` mount per case).

#[allow(dead_code, reason = "each case uses a different part of the shared fixture")]
#[path = "../../../../../social/src/premium/test_producer.rs"]
pub(super) mod producer;
