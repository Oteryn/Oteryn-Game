//! The World chat relay of one node (CHAT-0 §5, CHAT-2B).
//!
//! Room and private lines cross the nodes of a World over one PostgreSQL `LISTEN`/`NOTIFY`
//! channel per World, `oteryn_chat_<hex>`. Each line is sealed with the World relay key ring
//! (`crate::chat::relay`) and sent with `pg_notify` in autocommit; every listener of the World
//! opens it, refuses a stale, replayed or unleased line and delivers it to its own sessions.
//! Delivery is at most once: the sender's `OK` means "sent", never "delivered".
//!
//! The relay runs on a small pool of its own, outside the WP3 durability root (the root is one
//! physical connection on its own runtime and carries durability work only). The pool takes the
//! root's verified endpoint and credentials. So that no sealed line reaches a server log, every
//! connection the pool opens pins statement and bind-parameter logging off with session `SET`s
//! ([`PIN_LOGGING_OFF`], CP decision D1400) before it carries anything. A session value outranks
//! the configuration file, so a later configuration reload cannot turn that logging back on for a
//! relay session. The relay's role needs `GRANT SET ON PARAMETER` on the settings that are not
//! user-settable (the provisioning note is in migration 0122). If any `SET` is refused, the relay refuses to start:
//! it is never ready, answers `CHAT_UNAVAILABLE`, and reports `chat_relay_disabled
//! reason=log_pin_refused` once. There is no fallback to operator-provisioned settings.
//! As a backstop the relay also reads the pinned values on every listener tick and in each
//! `pg_notify` statement. A node that is not listening, or whose notification queue is over half
//! full, refuses room and private lines the same way.
//!
//! Nothing here logs or stores chat text, sender or recipient (FND-02 §20): failures are counted
//! and reported as numbers only.

#[cfg(test)]
#[allow(unused_imports)]
use std::time::{Duration, Instant};

#[cfg(test)]
use base64::Engine as _;
#[cfg(test)]
use base64::engine::general_purpose::STANDARD;
#[cfg(test)]
#[allow(unused_imports)]
use oteryn_foundation::CancellationToken;
#[cfg(test)]
#[allow(unused_imports)]
use oteryn_protocol_oteryn::chat::ChatDisposition;
#[cfg(test)]
use sqlx::Executor as _;
#[cfg(test)]
use sqlx::Row as _;
#[cfg(test)]
use sqlx::postgres::PgConnectOptions;
#[cfg(test)]
#[allow(unused_imports)]
use sqlx::postgres::{PgListener, PgPool};

#[cfg(test)]
#[allow(unused_imports)]
use super::chat_intent::ChatRuntime;
#[cfg(test)]
#[allow(unused_imports)]
use super::chat_intent::host::first;
#[cfg(test)]
#[allow(unused_imports)]
use crate::chat::ChatText;
#[cfg(test)]
use crate::chat::relay::RelayKeyRing;
#[cfg(test)]
#[allow(unused_imports)]
use crate::chat::relay::{RelayDestination, ReplayWindow, channel_name};
#[cfg(test)]
#[allow(unused_imports)]
use crate::domain::character_name::CharacterName;

#[cfg(test)]
pub use oteryn_gameplay_dispatch_core::gameplay_transport::chat_relay::{
    ChatRelay, RelayConfigError,
};
#[cfg(test)]
#[allow(unused_imports)]
use oteryn_gameplay_dispatch_core::gameplay_transport::chat_relay::{
    PIN_LOGGING_OFF, POOL_CONNECTIONS, TICK_TIMEOUT, logs_nothing, notify_quietly,
    sent_or_unavailable, uuid_text,
};
pub use oteryn_gameplay_dispatch_social::gameplay_transport::chat_relay::configured;
#[cfg(test)]
pub use oteryn_gameplay_dispatch_social::gameplay_transport::chat_relay::parse_keys;

#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
#[allow(clippy::expect_used, clippy::panic, reason = "test fixtures")]
mod tests;

#[cfg(test)]
#[path = "postgres_tests/chat_relay_holder/case.rs"]
pub(super) mod holder_test;
