use super::ComposedFreshAdmission;
use crate::durability::spell_items_abi::SpellItemCell;
use crate::foundation::{ChannelRuntimeV1, CommandRef, ExactActorRef};
use oteryn_gameplay_quests::quest::world_callbacks::CorpseTransform;

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(super) async fn project_corpse_outcome(
        &self,
        runtime: &mut ChannelRuntimeV1,
        actor: ExactActorRef,
        command: CommandRef,
        rule: &CorpseTransform,
        draw: u8,
        cell: SpellItemCell,
    ) -> Result<(), ()> {
        self.quests()
            .project_corpse_outcome(runtime, actor, command, rule, draw, cell)
            .await
    }
}
