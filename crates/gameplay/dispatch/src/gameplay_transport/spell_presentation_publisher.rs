//! Production sound fan-out and retained SPELL-PRESENT-0 publisher candidate.
//! It consumes the actual Channel outbox,
//! canonical same-TX current-session source and the existing VIS-2 index/settings. It does
//! not install a capability, emit a protocol envelope, query a second spatial index, or
//! infer a frame conversion for native floors outside the existing VIS-2 0..15 contract.
#![allow(
    dead_code,
    reason = "candidate transport helpers retained alongside the production sound publisher"
)]
#[cfg(test)]
use super::spell_presentations::SpellPresentationOwner;
#[cfg(test)]
use crate::durability::spell_item_transaction::SpellItemError;
#[cfg(test)]
use crate::foundation::{ChannelRuntimeV1, ExactActorRef, GameSessionId, MovementLocalPosition};
#[cfg(test)]
use crate::movement::interest::{InterestIndex, VisibilityPosition, VisibilitySettings};
#[cfg(test)]
use oteryn_protocol_oteryn::spell_presentation_candidate as wire;
#[cfg(test)]
#[allow(unused_imports)]
use oteryn_protocol_oteryn::{
    presentation::{PresentationEventKind, PresentationSource},
    world_spatial::ActorPosition,
};
#[cfg(test)]
use sqlx::{Postgres, Transaction};

pub(super) use oteryn_gameplay_dispatch_core::gameplay_transport::spell_presentation_publisher::damage_color;
#[cfg(test)]
pub use oteryn_gameplay_dispatch_core::gameplay_transport::spell_presentation_publisher::{
    Error, SoundPublisher,
};
#[cfg(test)]
use oteryn_gameplay_dispatch_core::gameplay_transport::spell_presentation_publisher::{
    ScopeContext, view, wire_position,
};

#[cfg(test)]
pub use oteryn_gameplay_dispatch_combat::gameplay_transport::spell_presentation_publisher::{
    CandidatePresentationTurn, CandidateSessionPublisher, ObserverSource,
};
#[cfg(test)]
use oteryn_gameplay_dispatch_combat::gameplay_transport::spell_presentation_publisher::{
    Observer, current_observer, owned_observer, plane_distance, selected_events,
};
pub(super) use oteryn_gameplay_dispatch_core::gameplay_transport::spell_presentation_publisher::ambient_sounds;

#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
#[path = "spell_presentation_publisher_tests.rs"]
mod tests;

// Retain the historical candidate's unit coverage without compiling its probe logic into the server.
#[cfg(test)]
#[path = "spell_presentation_cooldowns.rs"]
mod cooldowns;
