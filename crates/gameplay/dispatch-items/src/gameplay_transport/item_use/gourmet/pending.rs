//! A native USE whose outcome is unknown retains its exact prepared successor.
//! The shared pending-spell gate freezes conflicting owner writes until replay.

use crate::durability::item_use::{ItemUseError, ItemUseOutcome};
use crate::foundation::{ExactActorRef, GameSessionId};
use crate::gameplay_transport::host::{ItemsHost, ItemsOwner};
use crate::gameplay_transport::item_use::gourmet::{current, remember};
use crate::spell::actor_conditions::gourmet_conditions;
use oteryn_gameplay_dispatch_core::gameplay_transport::actor_spell::ChannelSpellStates;
use oteryn_gameplay_domain::domain::hireling::food::GourmetConditions;
use oteryn_protocol_oteryn::world_object::UseDisposition;

/// The caller holds the runtime and spell owner locks. Only a known commit
/// installs the retained successor, exactly once; uncertainty leaves the marker.
pub fn finish(
    states: &mut ChannelSpellStates,
    actor: ExactActorRef,
    session: GameSessionId,
    result: Result<ItemUseOutcome, ItemUseError>,
    now_us: u64,
) -> Option<UseDisposition> {
    let index = states
        .pending_gourmet
        .iter()
        .position(|p| p.actor == actor && p.session == session)?;
    let pending = &states.pending_gourmet[index];
    let disposition = match result {
        Ok(_) => UseDisposition::Committed,
        Err(ItemUseError::Cooldown) => UseDisposition::Exhausted,
        Err(ItemUseError::StaleState) => UseDisposition::StaleState,
        Err(ItemUseError::Unavailable(_)) => return None,
        Err(_) => UseDisposition::Rejected,
    };
    let state_index = states
        .actors
        .iter()
        .position(|(a, s, _)| *a == actor && *s == session)?;
    if states.actors[state_index].2.revision() != pending.before_revision {
        return None;
    }
    let pending = states.pending_gourmet.swap_remove(index);
    if disposition == UseDisposition::Committed {
        let saved = gourmet_conditions(&pending.prepared, now_us);
        states.actors[state_index].2 = pending.prepared;
        remember(states, actor, session, saved, now_us);
        // If an unknown outcome lasted until expiry, persist the clear rather
        // than abandoning the receipt's older positive duration on disk.
        if saved == GourmetConditions::default() && pending.request.conditions != saved {
            states.gourmet_checkpoints.push((actor, session, saved, 0));
        }
    }
    if let Some((_, _, gate)) = states
        .item_uses
        .0
        .iter_mut()
        .find(|(a, s, _)| *a == actor && *s == session)
    {
        gate.unspendable
            .retain(|id| *id != pending.request.item.source_item_instance_id);
        gate.settle(pending.request.item.command_id, disposition, &[]);
    }
    Some(disposition)
}

pub async fn resolve(
    owner: &ItemsOwner<'_, '_, '_, '_, impl ItemsHost>,
    actor: ExactActorRef,
    session: GameSessionId,
) -> bool {
    if !owner
        .states
        .spell_states
        .lock()
        .await
        .pending_gourmet
        .iter()
        .any(|p| p.actor == actor && p.session == session)
    {
        return true;
    }
    let Some(_permit) = owner.host.optional_spell_lane_permit().await else {
        return false;
    };
    let runtime = owner.runtime.lock().await;
    let mut states = owner.states.spell_states.lock().await;
    let Some(pending) = states
        .pending_gourmet
        .iter()
        .find(|p| p.actor == actor && p.session == session)
        .cloned()
    else {
        return true;
    };
    if !current(&runtime, actor, session, pending.fence, true) {
        return false;
    }
    // Same CommandRef, immutable source, source quantity and prepared condition
    // snapshot. The native owner first returns any committed receipt; otherwise
    // it rechecks current authority and executes at most one physical burn.
    let result = owner
        .root
        .commit_gourmet_use(
            owner.character,
            owner.holder,
            pending.fence,
            pending.request,
        )
        .await;
    finish(&mut states, actor, session, result, owner.owner_now().get()).is_some()
}
