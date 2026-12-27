use super::*;
use crate::map::facts::QuestCallbackProjection;
use crate::map::view::EntryFacts;
pub(super) use oteryn_gameplay_dispatch_quests::gameplay_transport::quest_callbacks::effects::facing;

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(super) fn prepare_quest_projection(
        &self,
        map: &BundleMap,
        callback: &Callback,
        close: bool,
        after: &mut EntryFacts,
    ) -> Result<Option<QuestCallbackProjection>, UseDisposition> {
        self.quests()
            .prepare_quest_projection(map, callback, close, after)
    }
}
