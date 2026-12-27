//! Literal Rotten Blood source recipes through the shared native handoff owner.
use super::ComposedFreshAdmission;
use crate::content::bosses::activity_template::{
    PinnedActivitySourceRoom as Room, QualifiedActivityRoomTemplate,
};
use crate::durability::activity_handoff::ActivityRefusal;
#[cfg(test)]
#[allow(unused_imports)]
pub(super) use oteryn_gameplay_dispatch_quests::gameplay_transport::rotten_blood_entry::soul_war_source;
use oteryn_gameplay_dispatch_quests::gameplay_transport::rotten_blood_entry::source;

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(super) fn rotten_blood_template(
        &self,
        key: &str,
    ) -> Result<QualifiedActivityRoomTemplate, ActivityRefusal> {
        let kind = source(key).ok_or(ActivityRefusal::ContentUnavailable)?;
        let active = self
            .active_generation
            .ok_or(ActivityRefusal::ContentUnavailable)?;
        let room = self
            .activity_runtimes
            .source_room(kind)
            .ok_or(ActivityRefusal::ContentUnavailable)?;
        let revision = active
            .native_gameplay()
            .and_then(|n| n.training_formula())
            .map(|f| f.content_revision())
            .ok_or(ActivityRefusal::ContentUnavailable)?;
        if matches!(kind, Room::Vemiath | Room::Ichgahal) {
            let [x, y, z] = kind
                .rotten_exit_arrival()
                .ok_or(ActivityRefusal::ContentUnavailable)?;
            let raw = crate::content::LogicalCell { x, y, z };
            let effective = crate::map::floor::resolve_teleport_arrival(room.movement_cells(), raw)
                .map_err(|_| ActivityRefusal::ContentUnavailable)?;
            if kind == Room::Vemiath {
                active.qualify_vemiath_activity_template(room, revision, effective)
            } else {
                active.qualify_ichgahal_activity_template(room, revision, effective)
            }
            .map_err(|_| ActivityRefusal::ContentUnavailable)
        } else {
            active
                .qualify_rotten_blood_activity_template(room, revision, kind)
                .map_err(|_| ActivityRefusal::ContentUnavailable)
        }
    }
}
