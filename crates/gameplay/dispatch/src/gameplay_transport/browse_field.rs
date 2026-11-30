//! I18: session-fenced tile observation for the existing ephemeral container owner.

use super::ComposedFreshAdmission;
use super::container_view::{ContainerObservation, browse_projection, browse_rules};
use super::item_ref_admission::pinned_index;
use super::item_view::ItemKey;
use super::loop_move::{container_ground, container_read};
use crate::durability::item_transfer::CurrentCharacterItemFence;
use crate::foundation::{ChannelRuntimeV1, ExactActorRef, RuntimeScopeRefV1};
use crate::spell::source_map_initialization::CurrentNativeMapInitialization;
use crate::map::overlay::TilePos;
use oteryn_protocol_oteryn::item_view::WorldTilePosition;

pub(super) async fn observe(
    admission: &ComposedFreshAdmission<'_, '_, '_>,
    actor: ExactActorRef,
    fence: Option<CurrentCharacterItemFence>,
    key: ItemKey,
) -> Option<ContainerObservation> {
    let ItemKey::BrowseField { x, y, floor } = key else { return None; };
    let fence = fence?;
    let position = WorldTilePosition { x, y, floor };
    let pos = TilePos { x: u16::try_from(x).ok()?, y: u16::try_from(y).ok()?, floor: i8::try_from(floor.checked_neg()?).ok()? };
    if !(-15..=0).contains(&pos.floor) {
        return Some(ContainerObservation::Gone);
    }
    let Some(sequence) = admission.spell_lane.idle_sequence() else {
        return Some(ContainerObservation::Retry);
    };
    if !container_read!(current(admission, fence)) { return Some(ContainerObservation::Gone); }
    let map = admission.bundle_map()?;
    let index = {
        let mut runtime = admission.runtime.lock().await;
        match super::loop_move::container_actor_current(admission, &runtime, actor, fence) {
            Some(true) => {}
            Some(false) => return Some(ContainerObservation::Gone),
            None => return Some(ContainerObservation::Retry),
        }
        if let Err(outcome) = source_ready(admission, &runtime) {
            return Some(outcome);
        }
        let at = super::bundle_map_position(&mut runtime, admission.movement_cells(), actor)?;
        let here = WorldTilePosition { x: at.at.x, y: at.at.y, floor: -at.at.floor };
        match browse_rules::reach(here, position) {
            browse_rules::Reach::Adjacent => {},
            browse_rules::Reach::Walk | browse_rules::Reach::WrongFloor => return Some(ContainerObservation::TooFar),
        }
        pinned_index(&runtime, admission.active_generation)?
    };
    if map.overlay.base().tile(pos.x, pos.y, pos.floor).is_none() {
        return Some(ContainerObservation::Gone);
    }
    let native = admission.active_generation?.native_gameplay()?;
    let ground_epoch = admission.states.loop_ground.epoch()?;
    let ground = container_read!(container_ground(admission, map.overlay.base(), index));
    let facts = map.facts.pinned();
    let entries = browse_projection::project(ground.overlay(), &ground.facts(&facts), native, index, pos, admission.reset_epoch)?;
    if entries.len() > usize::from(u16::MAX) { return Some(ContainerObservation::Gone); }
    // Durable custody reads may wait while reconnect advances the generation.
    let current = container_read!(current(admission, fence));
    let mut runtime = admission.runtime.lock().await;
    let Some(_snapshot) = admission.spell_lane.try_observe(sequence) else {
        return Some(ContainerObservation::Retry);
    };
    let Some(actor_current) = super::loop_move::container_actor_current(admission, &runtime, actor, fence) else {
        return Some(ContainerObservation::Retry);
    };
    if !current || !actor_current {
        return Some(ContainerObservation::Gone);
    }
    if let Err(outcome) = source_ready(admission, &runtime) {
        return Some(outcome);
    }
    if admission.states.loop_ground.epoch()? != ground_epoch {
        return Some(ContainerObservation::Retry);
    }
    let at = super::bundle_map_position(&mut runtime, admission.movement_cells(), actor)?;
    if at.map.overlay.base().digest() != map.overlay.base().digest()
        || pinned_index(&runtime, admission.active_generation).is_none()
    {
        return Some(ContainerObservation::Gone);
    }
    let here = WorldTilePosition { x: at.at.x, y: at.at.y, floor: -at.at.floor };
    if browse_rules::reach(here, position) != browse_rules::Reach::Adjacent {
        return Some(ContainerObservation::TooFar);
    }
    let (entries, lease) = admission.states.browse_fields.observe(
        map.overlay.base().digest(), admission.reset_epoch, pos, entries,
    )?;
    Some(ContainerObservation::BrowseField { position, entries, lease: Some(lease) })
}

async fn current(admission: &ComposedFreshAdmission<'_, '_, '_>, fence: CurrentCharacterItemFence) -> Result<bool, crate::durability::DurabilityError> {
    let sessions = super::FreshAdmissionStore::from_root(admission.root.clone());
    let (session, _) = sessions.current_session_at(fence.game_session_id).await?;
    Ok(session.session_state() == super::GameSessionState::Active && super::item_fence_of(session) == Some(fence))
}


// The source owner initializes placements on its regular cycle. A view command
// only observes that readiness and can safely cancel its read at its deadline.
fn source_ready(
    admission: &ComposedFreshAdmission<'_, '_, '_>,
    runtime: &ChannelRuntimeV1,
) -> Result<(), ContainerObservation> {
    let Some(room) = admission.rooms().gate_source_map_initialization() else {
        return Ok(());
    };
    let Some(source) = room.source_world() else {
        return Ok(());
    };
    let native = admission.active_generation.and_then(|generation| generation.native_gameplay())
        .ok_or(ContainerObservation::Gone)?;
    if matches!(runtime.binding().runtime_scope(), RuntimeScopeRefV1::Instance { .. }) {
        return CurrentNativeMapInitialization::qualify_static_instance(runtime, room, native)
            .map_err(|_| ContainerObservation::Gone);
    }
    let binding = CurrentNativeMapInitialization::qualify_current_binding(runtime, room, native)
        .map_err(|_| ContainerObservation::Gone)?;
    let states = admission.states.spell_states.try_lock().map_err(|_| ContainerObservation::Retry)?;
    if !source.pending_mutable_placements().is_empty()
        && states.source_map_initialized.as_ref() != Some(&binding)
    {
        return Err(ContainerObservation::Retry);
    }
    Ok(())
}
