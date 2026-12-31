//! The production `Stepper`: every session call the play task needs, served by `Session`.

use super::{Outbox, Stepper};
use crate::combat_input::{CombatCommand, CombatReport, run_combat};
use crate::spell::SpellFeedback;
use oteryn_client_runtime::{
    raw_feature::{FeatureCommand, GatedCommandResult},
    timed_item::{CAPABILITY_TIMED_ITEM_REFUSAL_REVISION_V1, CAPABILITY_TIMED_ITEM_V1},
};
use oteryn_session::{
    LogoutResult, Session, SessionError, SessionEvent, SessionStream, StepDirection, StepOutcome,
    WorldSpatialEntity,
};
use std::future::Future;
use std::time::Duration;

/// Hands the shell what the session pushed, and the visible entities when they changed.
pub(super) fn publish<T: Stepper>(
    session: &mut T,
    outbox: &Outbox,
    held: &mut Vec<WorldSpatialEntity>,
) -> bool {
    // A position without its step time would be drawn as a jump.
    super::mailbox::lock(&outbox.0).publishing = true;
    let scope_changed = publish_parts(session, outbox, held);
    super::mailbox::lock(&outbox.0).publishing = false;
    scope_changed
}

fn publish_parts<T: Stepper>(
    session: &mut T,
    outbox: &Outbox,
    held: &mut Vec<WorldSpatialEntity>,
) -> bool {
    if outbox.scope_publish(session) {
        *held = session.entities_changed(&[]).unwrap_or_default();
        return true;
    }
    outbox.own_identity(session.own_identity());
    outbox.hotkey_equip_items(session.hotkey_equip_items());
    outbox.hotkey_own_actor(session.hotkey_own_actor());
    outbox.chat_private_publish(session);
    outbox.targeting_refresh(session);
    outbox.achievement_notices_publish(session);
    outbox.guild_chat_publish(session);
    outbox.depot_publish(session);
    outbox.item_forge_publish(session);
    outbox.stash_publish(session);
    outbox.npc_purchases_publish(session);
    if let Some(inventory) = session.inventory() {
        outbox.browse_field_inventory(inventory);
    }
    outbox.vitals(session.actor_vitals());
    outbox.appearances(session.visible_appearances());
    if let Some(payload) = session.feature_snapshot(98) {
        outbox.cyclopedia_tracker_push(payload);
    }
    if let Some(entities) = session.entities_changed(held) {
        held.clone_from(&entities);
        outbox.entities(entities);
    }
    outbox.battle_publish(session.battle_state(), session.battle_floor(), held);
    if let Some((rooms, lines)) = session.chat_state() {
        outbox.chat_public_state(rooms, lines);
        outbox.chat_extras_publish(session);
    }
    false
}

pub(super) async fn exchange_feature<T: Stepper>(
    session: &mut T,
    outbox: &Outbox,
    held: &mut Vec<WorldSpatialEntity>,
    mut command: FeatureCommand,
) -> (FeatureCommand, Result<GatedCommandResult, SessionError>) {
    let mut result =
        if command.kind == oteryn_session::analyser_party::COMMAND_TYPE_ANALYSER_PARTY_RESET {
            outbox.exchange_party_hunt_reset(session, &command).await
        } else {
            session.feature(&command).await
        };
    if command.capability == CAPABILITY_TIMED_ITEM_V1
        && let Ok(reply) = &result
        && !publish(session, outbox, held)
        && !outbox.logout_pending()
        && session.feature_selected(CAPABILITY_TIMED_ITEM_REFUSAL_REVISION_V1)
        && let Some(retry) = outbox.timed_repair_retry(&command, reply)
    {
        result = session.feature(&retry).await;
        command = retry;
    }
    (command, result)
}

#[path = "session_adapter.rs"]
mod session_adapter;
