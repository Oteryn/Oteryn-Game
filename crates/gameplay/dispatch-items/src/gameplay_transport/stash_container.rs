//! Part of `gameplay_transport::stash_container`, moved unchanged from `oteryn-gameplay-dispatch`.

use crate::durability::DurabilityError;
use crate::durability::character_stash::container::{Admission, Request, ResultView};
use crate::foundation::{CommandId, CommandRef};
use crate::gameplay_transport::host::{ItemsHost, ItemsOwner};
use oteryn_gameplay_dispatch_core::gameplay_transport::connection::AdmittedSession;

pub async fn execute(
    owner: &ItemsOwner<'_, '_, '_, '_, impl ItemsHost>,
    admitted: AdmittedSession,
    id: u64,
    request: Request,
) -> Result<Option<ResultView>, DurabilityError> {
    let (Some(fence), Some(actor)) = (admitted.item_fence, admitted.runtime_actor) else {
        return Ok(None);
    };
    let Some(permit) = owner.host.optional_spell_lane_permit().await else {
        return Err(DurabilityError::Unavailable);
    };
    let (native, reachable) = {
        let mut runtime = owner.runtime.lock().await;
        let states = owner.states.spell_states.lock().await;
        let live = runtime
            .player_control_facts(actor, admitted.game_session_id)
            .is_ok_and(|facts| facts.control_loss.is_none())
            && !owner.states.player_trades.open(admitted.game_session_id)
            && oteryn_gameplay_dispatch_core::gameplay_transport::equipment_move::native_for_move(
                &runtime,
                owner.active_generation,
                states.is_dead(actor),
                states.has_pending_spell_commit(actor, admitted.game_session_id),
            )
            .is_some();
        let reachable = live
            && oteryn_gameplay_dispatch_core::gameplay_transport::bundle_map_position::bundle_map_position(&mut runtime, owner.movement_cells(), actor)
                .as_ref()
                .and_then(oteryn_gameplay_dispatch_core::gameplay_transport::depot::locker)
                .is_some();
        (
            owner
                .active_generation
                .and_then(|generation| generation.native_gameplay()),
            reachable,
        )
    };
    let Some(native) = native else {
        return Ok(None);
    };
    // A container stash may complete a quest step and advance the root revision.
    let mut slot = owner.revision_sequencer.acquire(fence.character_id).await;
    let result = owner
        .root
        .stash_container(
            Admission {
                permit: &permit,
                recovery: owner.character,
                node: owner.holder,
                fence,
                command: CommandRef::new(
                    admitted.game_session_id,
                    CommandId::new(id).map_err(|_| DurabilityError::InvalidStoredState)?,
                ),
                reachable,
            },
            request,
            native,
            &oteryn_gameplay_dispatch_core::gameplay_transport::item_ref_admission::NativeItemWeights(native),
        )
        .await;
    slot.observe_committed_action();
    drop(slot);
    let result = result?;
    drop(permit);
    if result.as_ref().is_some_and(|view| {
        matches!(
            view.reply,
            oteryn_protocol_oteryn::container_batch::Reply::Committed(_)
        )
    }) {
        Box::pin(
            owner
                .host
                .refresh_quest_session(admitted.game_session_id, false),
        )
        .await;
    }
    Ok(result)
}
