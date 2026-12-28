//! The NPC trades of `oteryn-gameplay-dispatch-npc`.
use super::ComposedFreshAdmission;
use super::connection::{AdmittedSession, UseCommand};
use crate::durability::npc_trade::NpcTradeError;
use crate::foundation::{CommandRef, ExactActorRef};
use oteryn_protocol_oteryn::npc_service::NpcTradeIntent;

pub(super) use oteryn_gameplay_dispatch_npc::gameplay_transport::npc_trade_command::*;

pub(super) async fn recover_packed_trade(
    admission: &ComposedFreshAdmission<'_, '_, '_>,
    lost: &AdmittedSession,
) -> Option<()> {
    oteryn_gameplay_dispatch_npc::gameplay_transport::npc_trade_command::recover_packed_trade(
        &admission.npc(),
        lost,
    )
    .await
}

pub(super) async fn npc_trade(
    admission: &ComposedFreshAdmission<'_, '_, '_>,
    actor: ExactActorRef,
    command: UseCommand,
    intent: NpcTradeIntent,
    packed: bool,
) -> NpcTradeStep {
    oteryn_gameplay_dispatch_npc::gameplay_transport::npc_trade_command::npc_trade(
        &admission.npc(),
        actor,
        command,
        intent,
        packed,
    )
    .await
}

pub(super) async fn resume_trade(
    admission: &ComposedFreshAdmission<'_, '_, '_>,
    fence: crate::durability::item_transfer::CurrentCharacterItemFence,
    command: CommandRef,
    intent: &NpcTradeIntent,
    mode: Mode,
) -> Result<Option<SoldUnits>, NpcTradeError> {
    oteryn_gameplay_dispatch_npc::gameplay_transport::npc_trade_command::resume_trade(
        &admission.npc(),
        fence,
        command,
        intent,
        mode,
    )
    .await
}
