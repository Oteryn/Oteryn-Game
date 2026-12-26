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

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
#[cfg(test)]
#[allow(unused_imports)]
use oteryn_foundation::CancellationToken;
#[cfg(test)]
#[allow(unused_imports)]
use oteryn_protocol_oteryn::chat::ChatDisposition;
use sqlx::Executor as _;
use sqlx::Row as _;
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
use super::chat_intent::host::operator_event;
#[cfg(test)]
#[allow(unused_imports)]
use crate::chat::ChatText;
#[cfg(test)]
#[allow(unused_imports)]
use crate::chat::relay::{RelayDestination, ReplayWindow, channel_name};
use crate::chat::relay::{RelayKey, RelayKeyRing};
#[cfg(test)]
#[allow(unused_imports)]
use crate::domain::character_name::CharacterName;
use crate::durability::SlotMember;

pub use oteryn_gameplay_dispatch_core::gameplay_transport::chat_relay::{
    ChatRelay, RelayConfigError,
};
#[cfg(test)]
#[allow(unused_imports)]
use oteryn_gameplay_dispatch_core::gameplay_transport::chat_relay::{
    PIN_LOGGING_OFF, POOL_CONNECTIONS, TICK_TIMEOUT, logs_nothing, notify_quietly,
    sent_or_unavailable, uuid_text,
};

/// The environment variable naming the relay key file: one key per line,
/// `<key_id> <activate_at_micros> <base64 of 32 bytes>`. Unset means no relay.
pub const KEYS_FILE_ENV: &str = "OTERYN_CHAT_RELAY_KEYS_FILE";
const KEYS_FILE_MAX_BYTES: usize = 4_096;

/// Parses the relay key file.
pub fn parse_keys(content: &[u8]) -> Result<RelayKeyRing, RelayConfigError> {
    let text = std::str::from_utf8(content).map_err(|_| RelayConfigError::Format)?;
    let mut keys = Vec::new();
    for line in text.lines().map(str::trim).filter(|line| !line.is_empty()) {
        let mut fields = line.split_ascii_whitespace();
        let (Some(id), Some(activate), Some(key), None) =
            (fields.next(), fields.next(), fields.next(), fields.next())
        else {
            return Err(RelayConfigError::Format);
        };
        let id = id.parse::<u8>().map_err(|_| RelayConfigError::Format)?;
        let activate = activate
            .parse::<u64>()
            .map_err(|_| RelayConfigError::Format)?;
        let key: [u8; 32] = STANDARD
            .decode(key)
            .ok()
            .and_then(|bytes| bytes.try_into().ok())
            .ok_or(RelayConfigError::Format)?;
        keys.push(RelayKey::new(id, activate, key));
    }
    RelayKeyRing::new(keys).map_err(|_| RelayConfigError::Ring)
}

/// The relay of World `world` from the configured key file or the legacy environment setting.
/// Unusable configuration is reported once, by reason only.
pub fn configured(
    world: [u8; 16],
    (options, member): (Option<PgConnectOptions>, SlotMember),
    keys_file: Option<&std::path::Path>,
) -> Option<ChatRelay> {
    let env_path;
    let path = match keys_file {
        Some(path) => path,
        None => {
            env_path = std::env::var_os(KEYS_FILE_ENV)?;
            std::path::Path::new(&env_path)
        }
    };
    let relay = crate::secure_file::read_checked(
        path,
        crate::secure_file::FileClass::Secret,
        crate::secure_file::effective_uid(),
        KEYS_FILE_MAX_BYTES,
    )
    .map_err(|_| RelayConfigError::File)
    .and_then(|content| parse_keys(&content))
    .and_then(|ring| {
        let options = options.ok_or(RelayConfigError::Endpoint)?;
        ChatRelay::of_member(ring, world, options, member)
    });
    match relay {
        Ok(relay) => Some(relay),
        Err(error) => {
            operator_event(&format!("chat_relay_disabled reason={error}"));
            None
        }
    }
}

#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
#[allow(clippy::expect_used, clippy::panic, reason = "test fixtures")]
mod tests;

#[cfg(test)]
#[path = "postgres_tests/chat_relay_holder/case.rs"]
pub(super) mod holder_test;
