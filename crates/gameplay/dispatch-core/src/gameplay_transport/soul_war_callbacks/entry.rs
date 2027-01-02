//! Core part of `gameplay_transport::soul_war_callbacks::entry`, moved unchanged from `oteryn-gameplay-dispatch`.

use super::*;

impl SoulWarCallbacks {
    /// Retain only Content's exact XML plan while the fresh source Instance is
    /// empty. The committed handoff below remains the physical activation owner.
    pub fn prepare_ambient_entry(
        &mut self,
        active: &crate::content::ActiveGeneration,
        room: &QualifiedNativeEntryRoom,
    ) -> Result<(), ()> {
        use crate::content::bosses::activity_template::PinnedActivitySourceRoom as Room;
        if !matches!(
            room.pinned_activity_source_room(),
            Some(
                Room::GoshnarsSpite
                    | Room::GoshnarsHatred
                    | Room::GoshnarsCruelty
                    | Room::GoshnarsMegalomania
            )
        ) {
            return Ok(());
        }
        let policy = active
            .qualify_ambient_xml_spawn_policy(room)
            .map_err(|_| ())?;
        self.entry_state.prepare_ambient(policy)
    }
}
