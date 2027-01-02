//! One command stream per GameSession, retained by the Channel across transport loss.
//!
//! Family writers still own their atomic durable effects. An uncertain pending command
//! is never re-executed here: without terminal truth that session cannot resume.
#[cfg(test)]
#[allow(unused_imports)]
use super::capabilities::SelectedCapabilities;
use super::connection::AdmittedSession;
#[cfg(test)]
#[allow(unused_imports)]
use crate::durability::command_replay::CommittedCommandProof;
#[cfg(test)]
#[allow(unused_imports)]
use crate::foundation::{CommandId, FoundationProtocolError, GameSessionId};
#[cfg(test)]
use base64::Engine;
#[cfg(test)]
use sha2::Digest;
#[cfg(test)]
#[allow(unused_imports)]
use std::{
    collections::HashMap,
    sync::{Arc, Mutex},
};

#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
#[path = "session_ingress/buffered_step_tests.rs"]
mod buffered_step_tests;
#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
#[path = "session_ingress/native_tests.rs"]
mod native_tests;
#[path = "session_ingress/replay_visibility.rs"]
mod replay_visibility;
#[cfg(test)]
pub(super) use oteryn_gameplay_dispatch_core::gameplay_transport::session_ingress::WriteState;
#[path = "session_ingress/pending_use.rs"]
mod pending_use;
#[path = "session_ingress/receipt_recovery.rs"]
mod receipt_recovery;
#[cfg(test)]
pub(super) use pending_use::MapPickupReply;
pub(super) use pending_use::{
    ItemMutationReceipt, RotationReply, TerrainQuestController, TimedReply, UseReceipt,
};

pub(crate) use oteryn_gameplay_dispatch_core::gameplay_transport::session_ingress::SessionCommandStream;
pub use oteryn_gameplay_dispatch_core::gameplay_transport::session_ingress::SessionCommands;
#[cfg(test)]
#[allow(unused_imports)]
use oteryn_gameplay_dispatch_core::gameplay_transport::session_ingress::SessionIngress;
pub(super) use oteryn_gameplay_dispatch_core::gameplay_transport::session_ingress::{
    CommandAction, RetainedLook, RetainedReply, encode_map_resync,
};

#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
mod player_trade_tests;
#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
mod tests;
