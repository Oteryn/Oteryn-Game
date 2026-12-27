use super::*;
use crate::map::facts::QuestCallbackProjection;
pub(super) use oteryn_gameplay_dispatch_quests::gameplay_transport::quest_callbacks::scene::{
    closes_scene, player_pads_occupied, visible_scene_placement,
};

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(super) fn prepare_quest_scene(
        &self,
        map: &BundleMap,
        callback: &Callback,
        close: bool,
    ) -> Result<Option<QuestCallbackProjection>, UseDisposition> {
        self.quests().prepare_quest_scene(map, callback, close)
    }
}
