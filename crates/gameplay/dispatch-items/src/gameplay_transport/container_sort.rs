//! Container reorder composition: the item loop remains the only order writer.

use crate::foundation::{CommandId, CommandRef};
use crate::gameplay_transport::host::{ItemsHost, ItemsOwner};
use oteryn_gameplay_dispatch_core::gameplay_transport::connection::AdmittedSession;
use oteryn_gameplay_dispatch_core::gameplay_transport::item_ref_admission::NativeItemWeights;
use oteryn_protocol_oteryn::container_sort::Request;

pub async fn execute(
    owner: &ItemsOwner<'_, '_, '_, '_, impl ItemsHost>,
    admitted: AdmittedSession,
    id: u64,
    target: [u8; 16],
    request: Request,
) -> Option<bool> {
    let Some(fence) = admitted.item_fence else {
        return Some(false);
    };
    let Some(actor) = admitted.runtime_actor else {
        return Some(false);
    };
    let command = CommandRef::new(admitted.game_session_id, CommandId::new(id).ok()?);
    if let Some(found) = owner
        .root
        .read_item_loop_container_sort_receipt(
            owner.character,
            fence.character_id,
            command,
            Some(target),
            request,
        )
        .await
        .ok()?
    {
        return Some(found);
    }
    let permit = owner.host.optional_spell_lane_permit().await?;
    // Sorting a containing bag also changes the binding of any offered descendant.
    // Service exclusion rejects either participant while a physical offer is active.
    if !owner
        .states
        .player_trades
        .physical_service(admitted.game_session_id)
    {
        return Some(false);
    }
    let native = {
        let (runtime, states) = owner.runtime_with_spell_states().await;
        if fence.game_session_id != admitted.game_session_id
            || !oteryn_gameplay_dispatch_core::gameplay_transport::composed_admission::current_item_actor(&runtime, &states, actor, fence)
        {
            return Some(false);
        }
        oteryn_gameplay_dispatch_core::gameplay_transport::equipment_move::native_for_move(
            &runtime,
            owner.active_generation,
            states.is_dead(actor),
            states.has_pending_spell_commit(actor, admitted.game_session_id),
        )
    };
    let Some(native) = native else {
        return Some(false);
    };
    let changed = owner
        .root
        .sort_item_loop_container(
            &permit,
            owner.character,
            owner.holder,
            &fence,
            command,
            &NativeItemWeights(native),
            target,
            request,
        )
        .await
        .ok()?;
    let (runtime, states) = owner.runtime_with_spell_states().await;
    oteryn_gameplay_dispatch_core::gameplay_transport::composed_admission::current_item_actor(
        &runtime, &states, actor, fence,
    )
    .then_some(changed)
}
