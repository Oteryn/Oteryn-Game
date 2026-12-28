//! Core part of `gameplay_transport::hotkey_equip`, moved unchanged from `oteryn-gameplay-dispatch`.

use super::connection::UseCommand;
use crate::foundation::ExactActorRef;
use oteryn_protocol_oteryn::item_view::ItemMoveOutcome;

/// The dispatch stage that produced the existing wire rejection.
#[derive(Clone, Copy)]
pub enum RejectionStage {
    Payload,
    Throttled,
    InputUnavailable,
    Superseded,
    ItemView,
    AuthorityUnavailable,
    TierRequiresCarried,
    EquipmentReplayConflict,
    ContainerReplayConflict,
    ItemFence,
    Condition,
    ActionGate,
    AmmunitionCondition,
    AmmunitionTrade,
    AmmunitionCommit,
    EquipmentItemFence,
    EquipmentHouse,
    EquipmentTrade,
    EquipmentCondition,
    EquipmentAvailability,
    EquipmentHouseDigest,
    EquipmentCommandId,
    EquipmentRequest,
    EquipmentCommit,
}

impl RejectionStage {
    pub fn token(self) -> &'static str {
        match self {
            Self::Payload => "payload",
            Self::Throttled => "throttled",
            Self::InputUnavailable => "input_unavailable",
            Self::Superseded => "superseded",
            Self::ItemView => "item_view",
            Self::AuthorityUnavailable => "authority_unavailable",
            Self::TierRequiresCarried => "tier_requires_carried",
            Self::EquipmentReplayConflict => "equipment_replay_conflict",
            Self::ContainerReplayConflict => "container_replay_conflict",
            Self::ItemFence => "item_fence",
            Self::Condition => "condition",
            Self::ActionGate => "action_gate",
            Self::AmmunitionCondition => "ammunition_condition",
            Self::AmmunitionTrade => "ammunition_trade",
            Self::AmmunitionCommit => "ammunition_commit",
            Self::EquipmentItemFence => "equipment_item_fence",
            Self::EquipmentHouse => "equipment_house",
            Self::EquipmentTrade => "equipment_trade",
            Self::EquipmentCondition => "equipment_condition",
            Self::EquipmentAvailability => "equipment_availability",
            Self::EquipmentHouseDigest => "equipment_house_digest",
            Self::EquipmentCommandId => "equipment_command_id",
            Self::EquipmentRequest => "equipment_request",
            Self::EquipmentCommit => "equipment_commit",
        }
    }

    pub fn log(self, command_id: u64) {
        let stage = self.token();
        super::operator_event(&format!(
            "event=hotkey_equip_rejected stage={stage} command_id={command_id}"
        ));
    }

    pub fn outcome(self, command: UseCommand) -> ItemMoveOutcome {
        self.log(command.command_id);
        ItemMoveOutcome::Rejected
    }
}

pub fn condition_allows_equip(
    runtime: &crate::foundation::ChannelRuntimeV1,
    actor: ExactActorRef,
    session: crate::foundation::GameSessionId,
    now: u64,
) -> bool {
    runtime
        .actor_conditions(actor, Some(session))
        .is_ok_and(|store| {
            store.accepts_time(now) && !store.has_status(crate::foundation::StatusKind::Feared, now)
        })
}
