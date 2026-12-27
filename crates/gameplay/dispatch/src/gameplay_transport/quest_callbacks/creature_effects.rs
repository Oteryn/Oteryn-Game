//! Realize source creature effects with the current Channel's native policies.
use super::*;
use crate::durability::item_transfer::CurrentCharacterItemFence;
use oteryn_gameplay_quests::quest::reward_callbacks::TemporaryCreature;

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(super) fn prepare_quest_spawn(&self, runtime: &mut ChannelRuntimeV1) -> bool {
        self.quests().prepare_quest_spawn(runtime)
    }

    pub(in crate::gameplay_transport) fn spawn_quest_creatures(
        &self,
        runtime: &mut ChannelRuntimeV1,
        origin: MovementLocalPosition,
        keys: &[&str],
    ) -> Vec<ExactActorRef> {
        self.quests().spawn_quest_creatures(runtime, origin, keys)
    }
}

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(in crate::gameplay_transport) fn reserve_carried_quest_creature(
        &self,
        actor: ExactActorRef,
        command: CommandRef,
        fence: CurrentCharacterItemFence,
        effect: TemporaryCreature,
    ) -> Option<bool> {
        self.quests()
            .reserve_carried_quest_creature(actor, command, fence, effect)
    }

    pub(in crate::gameplay_transport) async fn resume_carried_quest_creature(
        &self,
        command: CommandRef,
        actor: ExactActorRef,
    ) -> Result<(), ()> {
        self.quests()
            .resume_carried_quest_creature(command, actor)
            .await
    }

    pub(in crate::gameplay_transport) async fn settle_carried_quest_creature(
        &self,
        command: CommandRef,
        actor: ExactActorRef,
        committed: bool,
    ) {
        self.quests()
            .settle_carried_quest_creature(command, actor, committed)
            .await;
    }

    pub(super) fn drain_temporary_quest_creatures(&self, runtime: &mut ChannelRuntimeV1) {
        self.quests().drain_temporary_quest_creatures(runtime);
    }
}
