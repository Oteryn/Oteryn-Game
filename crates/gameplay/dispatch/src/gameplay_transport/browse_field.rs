//! I18: session-fenced tile observation for the existing ephemeral container owner.

use super::house_query::host::ComposedFreshAdmission;
use super::house_query::host::ItemKey;
use super::house_query::host::pinned_index;
use super::house_query::host::{ContainerObservation, browse_projection, browse_rules};
use super::item_view::ViewItem;
use crate::durability::item_transfer::CurrentCharacterItemFence;
use crate::foundation::ExactActorRef;
use crate::map::overlay::TilePos;
pub(super) use oteryn_gameplay_dispatch_core::gameplay_transport::browse_field::PARK_ON_FENCE_CONTENTION;
use oteryn_gameplay_dispatch_movement::gameplay_transport::loop_move as package;
use oteryn_protocol_oteryn::item_view::WorldTilePosition;

pub(super) async fn observe_with_retry(
    admission: &ComposedFreshAdmission<'_, '_, '_>,
    actor: ExactActorRef,
    fence: Option<CurrentCharacterItemFence>,
    key: ItemKey,
) -> Option<ContainerObservation> {
    // Retry after dropping the lane held by each individual observation.
    let retry = super::house_query::host::AdmissionRetryBudget::for_command(admission.root);
    loop {
        let observed = super::house_query::host::without_holder_wait(async {
            Ok(PARK_ON_FENCE_CONTENTION
                .scope((), observe(admission, actor, fence, key))
                .await)
        })
        .await;
        match observed {
            Ok(result) => return result,
            Err(_)
                if retry
                    .retries_unavailable(super::house_query::host::AdmissionRefusal::Unavailable)
                    .await => {}
            Err(_) => return None,
        }
    }
}

pub(super) async fn observe(
    admission: &ComposedFreshAdmission<'_, '_, '_>,
    actor: ExactActorRef,
    fence: Option<CurrentCharacterItemFence>,
    key: ItemKey,
) -> Option<ContainerObservation> {
    let ItemKey::BrowseField { x, y, floor } = key else {
        return None;
    };
    let fence = fence?;
    let position = WorldTilePosition { x, y, floor };
    let pos = TilePos {
        x: u16::try_from(x).ok()?,
        y: u16::try_from(y).ok()?,
        floor: i8::try_from(floor.checked_neg()?).ok()?,
    };
    if !(-15..=0).contains(&pos.floor) || !admission.ensure_source_map_initialized().await {
        return Some(ContainerObservation::Gone);
    }
    // What the live map shows needs neither the lane nor the write connection.
    if let Some(seen) = shown(admission, actor, fence, position, pos, true).await {
        use package::ViewSession;
        match package::prove_view_session(&admission.movement(), actor, fence).await {
            ViewSession::Gone => return Some(ContainerObservation::Gone),
            ViewSession::Here(at) => {
                let entries = match seen {
                    Ok(entries) => entries,
                    Err(refused) => return Some(refused),
                };
                let here = WorldTilePosition {
                    x: at.x,
                    y: at.y,
                    floor: -at.floor,
                };
                // Without the lane the actor may have walked away meanwhile.
                return match browse_rules::reach(here, position) {
                    browse_rules::Reach::Adjacent => published(admission, position, pos, entries),
                    browse_rules::Reach::Walk | browse_rules::Reach::WrongFloor => {
                        Some(ContainerObservation::TooFar)
                    }
                };
            }
            ViewSession::Unknown => {}
        }
    }
    // The lane serializes the actor's movement and Ground projection. It is not a
    // durable browse lock: each item move independently proves custody and its fence.
    // A guarded attempt cannot wait for a busy holder: it is flagged for its own retry.
    let _permit = if super::house_query::host::holder_wait_guarded() {
        super::house_query::host::flag_lane_checkout(
            admission.try_spell_lane_permit().await.checkout_outcome(),
        )?
    } else {
        admission.optional_spell_lane_permit().await?
    };
    if !current(admission, fence).await? {
        return Some(ContainerObservation::Gone);
    }
    let entries = match shown(admission, actor, fence, position, pos, false).await? {
        Ok(entries) => entries,
        Err(refused) => return Some(refused),
    };
    // Durable custody reads may wait while reconnect advances the generation.
    if !current(admission, fence).await?
        || admission
            .runtime
            .lock()
            .await
            .player_control_facts(actor, fence.game_session_id)
            .is_err()
    {
        return Some(ContainerObservation::Gone);
    }
    published(admission, position, pos, entries)
}

fn published(
    admission: &ComposedFreshAdmission<'_, '_, '_>,
    position: WorldTilePosition,
    pos: TilePos,
    entries: Vec<ViewItem>,
) -> Option<ContainerObservation> {
    let (entries, lease) = admission.states.browse_fields.observe(
        admission.bundle_map()?.overlay.base().digest(),
        admission.reset_epoch,
        pos,
        entries,
    )?;
    Some(ContainerObservation::BrowseField {
        position,
        entries,
        lease: Some(lease),
    })
}

/// The stack on `pos`, or why it is not shown. The caller proves the session. `live`: from the
/// Ground that memory has, and `None` while it has none.
async fn shown(
    admission: &ComposedFreshAdmission<'_, '_, '_>,
    actor: ExactActorRef,
    fence: CurrentCharacterItemFence,
    position: WorldTilePosition,
    pos: TilePos,
    live: bool,
) -> Option<Result<Vec<ViewItem>, ContainerObservation>> {
    if admission.states.spell_states.lock().await.is_dead(actor) {
        return Some(Err(ContainerObservation::Gone));
    }
    let map = admission.bundle_map()?;
    let index = {
        let mut runtime = admission.runtime.lock().await;
        if runtime
            .player_control_facts(actor, fence.game_session_id)
            .is_err()
        {
            return Some(Err(ContainerObservation::Gone));
        }
        let at = super::house_query::host::bundle_map_position(
            &mut runtime,
            admission.movement_cells(),
            actor,
        )?;
        let here = WorldTilePosition {
            x: at.at.x,
            y: at.at.y,
            floor: -at.at.floor,
        };
        match browse_rules::reach(here, position) {
            browse_rules::Reach::Adjacent => {}
            browse_rules::Reach::Walk | browse_rules::Reach::WrongFloor => {
                return Some(Err(ContainerObservation::TooFar));
            }
        }
        pinned_index(&runtime, admission.active_generation)?
    };
    if map.overlay.base().tile(pos.x, pos.y, pos.floor).is_none() {
        return Some(Err(ContainerObservation::Gone));
    }
    let native = admission.active_generation?.native_gameplay()?;
    let base = map.overlay.base();
    let ground = if live {
        super::loop_move::live_ground::live_ground(admission, base, index).await?
    } else {
        super::house_query::host::loop_ground(admission, base, Some(index)).await?
    };
    let facts = map.facts.pinned();
    let entries = browse_projection::project(
        ground.overlay(),
        &ground.facts(&facts),
        native,
        index,
        pos,
        admission.reset_epoch,
    )?;
    if entries.len() > usize::from(u16::MAX) {
        return Some(Err(ContainerObservation::Gone));
    }
    Some(Ok(entries))
}

#[cfg(test)]
tokio::task_local! {
    pub(super) static FENCE_READ_BARRIER: (
        usize,
        std::cell::Cell<usize>,
        std::sync::Arc<(tokio::sync::Notify, tokio::sync::Notify)>,
    );
}

async fn current(
    admission: &ComposedFreshAdmission<'_, '_, '_>,
    fence: CurrentCharacterItemFence,
) -> Option<bool> {
    #[cfg(test)]
    if super::house_query::host::PARK_COMMAND
        .try_with(|_| ())
        .is_ok()
        && FENCE_READ_BARRIER
            .try_with(|(pause_at, reads, _)| {
                let count = reads.get() + 1;
                reads.set(count);
                count == *pause_at
            })
            .unwrap_or(false)
    {
        let barrier = FENCE_READ_BARRIER.with(|(_, _, barrier)| std::sync::Arc::clone(barrier));
        barrier.0.notify_one();
        barrier.1.notified().await;
    }
    let session = super::house_query::host::FreshAdmissionStore::from_root(admission.root.clone())
        .current_session_at(fence.game_session_id)
        .await
        .inspect_err(|error| {
            let _ = PARK_ON_FENCE_CONTENTION
                .try_with(|()| super::house_query::host::flag_checkout_ref(error));
        })
        .ok()?
        .0;
    Some(
        session.session_state() == super::house_query::host::GameSessionState::Active
            && super::house_query::host::item_fence_of(session) == Some(fence),
    )
}
