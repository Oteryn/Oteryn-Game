//! Reachable native locker -> existing Character item fence -> stash conversion.
use super::ComposedFreshAdmission;
pub(super) mod browse;
use super::connection::UseCommand;
use super::equipment_move::native_for_move;
use super::item_view::ItemKey;
use crate::durability::DurabilityError;
use crate::foundation::ExactActorRef;
#[cfg(test)]
pub(super) use oteryn_gameplay_dispatch_core::gameplay_transport::stash::commit_fault;
use oteryn_protocol_oteryn::stash::*;

pub(crate) use oteryn_gameplay_dispatch_core::gameplay_transport::stash::encode_command_reply;
pub(super) use oteryn_gameplay_dispatch_core::gameplay_transport::stash::rejected_reply;
pub(super) use oteryn_gameplay_dispatch_items::gameplay_transport::stash::receipt_reply;

pub(super) async fn execute(
    admission: &ComposedFreshAdmission<'_, '_, '_>,
    actor: ExactActorRef,
    command: UseCommand,
    intent: StashIntent,
    filter: Option<StashFilter>,
    selected: Option<ItemKey>,
    row_open: bool,
) -> Result<StashReply, DurabilityError> {
    oteryn_gameplay_dispatch_items::gameplay_transport::stash::execute(
        &admission.items(),
        actor,
        command,
        intent,
        filter,
        selected,
        row_open,
    )
    .await
}

pub(super) async fn access<'g>(
    admission: &ComposedFreshAdmission<'g, '_, '_>,
    actor: ExactActorRef,
    command: UseCommand,
) -> Result<
    (
        Option<&'g crate::content::native_gameplay::NativeGameplayState>,
        bool,
        Option<[u8; 16]>,
    ),
    DurabilityError,
> {
    let hireling =
        super::npc_command::hireling_services::stash_access(admission, actor, command).await?;
    let (native, reachable) = {
        let mut runtime = admission.runtime.lock().await;
        let states = admission.states.spell_states.lock().await;
        let live = runtime
            .house_player_control_facts(actor, command.game_session_id)
            .or_else(|_| runtime.player_control_facts(actor, command.game_session_id))
            .is_ok_and(|facts| facts.control_loss.is_none());
        if !live {
            return Ok((None, false, None));
        }
        (
            native_for_move(
                &runtime,
                admission.active_generation,
                states.is_dead(actor),
                states.has_pending_spell_commit(actor, command.game_session_id),
            ),
            super::bundle_map_position(&mut runtime, admission.movement_cells(), actor)
                .as_ref()
                .and_then(super::depot::locker)
                .is_some(),
        )
    };
    Ok((native, reachable, hireling))
}

pub(super) async fn row_action(
    admission: &ComposedFreshAdmission<'_, '_, '_>,
    actor: ExactActorRef,
    command: UseCommand,
    intent: StashRowIntent,
    row_open: bool,
) -> Result<Option<std::num::NonZeroU32>, crate::durability::DurabilityError> {
    oteryn_gameplay_dispatch_items::gameplay_transport::stash::row_action(
        &admission.items(),
        actor,
        command,
        intent,
        row_open,
    )
    .await
}
