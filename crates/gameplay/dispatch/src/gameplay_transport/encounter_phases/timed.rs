//! Physical adapter for authored timed phases on the native encounter registry.
use super::*;
use crate::gameplay_transport::{
    ComposedFreshAdmission,
    connection::{UseCommand, UseOutcome},
};

pub(super) use oteryn_gameplay_dispatch_core::gameplay_transport::encounter_phases::timed::TimedFight;

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(in crate::gameplay_transport) async fn use_dream_catcher(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        intent: &oteryn_protocol_oteryn::world_object::UseIntent,
        source: Option<super::super::item_view::ItemKey>,
        visible_target: bool,
    ) -> Option<UseOutcome> {
        self.quests()
            .use_dream_catcher(actor, command, intent, source, visible_target)
            .await
    }
}
