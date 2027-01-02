//! Part of `gameplay_transport::managed_container_move`, moved unchanged from `oteryn-gameplay-dispatch`.

use crate::durability::item_loop_move::managed_container_move::{Admission, Request, ResultView};
use crate::foundation::{CommandId, CommandRef};
use crate::gameplay_transport::host::{ItemsHost, ItemsOwner};
use oteryn_gameplay_dispatch_core::gameplay_transport::connection::AdmittedSession;

#[allow(clippy::result_unit_err)]
pub async fn execute(
    owner: &ItemsOwner<'_, '_, '_, '_, impl ItemsHost>,
    admitted: AdmittedSession,
    id: u64,
    request: Request,
) -> Result<Option<ResultView>, ()> {
    let (Some(fence), Some(actor)) = (admitted.item_fence, admitted.runtime_actor) else {
        return Ok(None);
    };
    let Some(permit) = owner.host.optional_spell_lane_permit().await else {
        return Err(());
    };
    let premium = owner
        .host
        .session_premium_gate(admitted.game_session_id)
        .await
        .require()
        .is_ok();
    let allowed = {
        let runtime = owner.runtime.lock().await;
        let states = owner.states.spell_states.lock().await;
        premium
            && runtime
                .player_control_facts(actor, admitted.game_session_id)
                .is_ok_and(|facts| facts.control_loss.is_none())
            && !owner.states.player_trades.open(admitted.game_session_id)
            && oteryn_gameplay_dispatch_core::gameplay_transport::equipment_move::native_for_move(
                &runtime,
                owner.active_generation,
                states.is_dead(actor),
                states.has_pending_spell_commit(actor, admitted.game_session_id),
            )
            .is_some()
    };
    let Some(native) = owner
        .active_generation
        .and_then(|generation| generation.native_gameplay())
    else {
        return Ok(None);
    };
    owner
        .root
        .move_to_managed_containers(
            Admission {
                permit: &permit,
                recovery: owner.character,
                node: owner.holder,
                fence,
                command: CommandRef::new(
                    admitted.game_session_id,
                    CommandId::new(id).map_err(|_| ())?,
                ),
                allowed,
            },
            request,
            &oteryn_gameplay_dispatch_core::gameplay_transport::item_ref_admission::NativeItemWeights(native),
        )
        .await
        .map_err(|_| ())
}
