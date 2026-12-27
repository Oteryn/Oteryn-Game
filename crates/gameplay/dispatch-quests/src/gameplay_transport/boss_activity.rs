//! Boss lever commands compose authored content, native participants and the
//! shared scope handoff. A client key never supplies an actor, position or grant.

pub mod source_extra;
pub mod staged_room_admission;

use crate::durability::DurabilityError;
use crate::durability::activity_handoff::ActivityRefusal;
use crate::foundation::{CommandStatus, MovementLocalPosition};
use oteryn_protocol_oteryn::boss_encounter as wire;

#[cfg(any(test, feature = "test-support"))]
tokio::task_local! {
    pub static PRIMAL_ROOM_LOOKUP: (
        std::sync::Arc<tokio::sync::Notify>,
        std::sync::Arc<tokio::sync::Notify>,
    );
}

pub type BossActivityResult = Option<(CommandStatus, Vec<u8>)>;

pub fn activity_unavailable<T>(stage: &str) -> Option<T> {
    oteryn_gameplay_dispatch_core::gameplay_transport::operator_event(&format!(
        "event=boss_activity_unavailable stage={stage}"
    ));
    None
}

pub fn boss_room_read_error(
    kind: u32,
    id: u64,
    error: DurabilityError,
    detail_selected: bool,
) -> BossActivityResult {
    if kind == wire::COMMAND_TYPE_BOSS_LEVER {
        oteryn_gameplay_dispatch_core::gameplay_transport::operator_event(&format!(
            "event=boss_activity_unavailable phase=room_read error={error:?} command_id={id}",
        ));
        if oteryn_gameplay_dispatch_core::gameplay_transport::transient_preparation(&error) {
            return activity_refusal(ActivityRefusal::Busy, detail_selected);
        }
    }
    activity_unavailable("room_read")
}

/// A transient read refusal is the typed Busy outcome; anything else is unavailable.
pub fn boss_read_refusal(
    phase: &'static str,
    id: u64,
    error: &DurabilityError,
    detail_selected: bool,
) -> BossActivityResult {
    oteryn_gameplay_dispatch_core::gameplay_transport::operator_event(&format!(
        "event=boss_activity_unavailable phase={phase} error={error:?} command_id={id}",
    ));
    if oteryn_gameplay_dispatch_core::gameplay_transport::transient_preparation(error) {
        activity_refusal(ActivityRefusal::Busy, detail_selected)
    } else {
        None
    }
}

pub fn activity_refusal(reason: ActivityRefusal, detail_selected: bool) -> BossActivityResult {
    use oteryn_protocol_oteryn::boss_encounter::BossActivityRefusal as Refusal;
    let reason = match reason {
        ActivityRefusal::Busy if detail_selected => {
            return Some((CommandStatus::Rejected, wire::COMMAND_BUSY_REFUSAL.to_vec()));
        }
        ActivityRefusal::Busy => Refusal::ContentUnavailable,
        ActivityRefusal::InvalidInput => Refusal::InvalidInput,
        ActivityRefusal::AuthorityRejected => Refusal::AuthorityRejected,
        ActivityRefusal::NoCapacity => Refusal::NoCapacity,
        ActivityRefusal::ContentUnavailable => Refusal::ContentUnavailable,
        ActivityRefusal::ContentChanged => Refusal::ContentChanged,
        ActivityRefusal::ReplayConflict => Refusal::ReplayConflict,
        ActivityRefusal::NotDue => Refusal::NotDue,
        ActivityRefusal::AlreadyReturned => Refusal::AlreadyReturned,
        ActivityRefusal::OwnerStillCurrent => Refusal::OwnerStillCurrent,
        ActivityRefusal::PartyCount => Refusal::PartyCount,
        ActivityRefusal::Position => Refusal::Position,
        ActivityRefusal::Level => Refusal::Level,
        ActivityRefusal::Cooldown => Refusal::Cooldown,
    };
    Some((
        CommandStatus::Rejected,
        wire::encode_boss_activity_reply(&wire::BossActivityReply::Refused(reason))
            .ok()
            .or_else(|| activity_unavailable("refusal_encoding"))?,
    ))
}

#[cfg(any(test, feature = "test-support"))]
tokio::task_local! {
    pub static BOSS_ROOM_READ_DEADLINE: ();
    pub static PRE_BOSS_PAD_QUALIFICATION: oteryn_gameplay_dispatch_core::gameplay_transport::logout::RetryBarrier;
}

pub const HERALD_BOSS: &str = "oteryn:boss.herald_of_fire";

pub fn herald_lever_in_reach(
    at: MovementLocalPosition,
    lever: crate::content::LogicalCell,
) -> bool {
    oteryn_gameplay_items::reach::within_reach(
        (at.x, at.y, i32::from(at.floor)),
        (lever.x, lever.y, lever.z),
    )
}
