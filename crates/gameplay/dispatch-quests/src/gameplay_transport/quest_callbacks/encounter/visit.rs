//! Check possession under the current Item fence before reserving a native
//! actor. The durable transition rechecks carried custody under the same lease.
use super::*;
use oteryn_gameplay_content::content::visit_spawn;

impl<H: QuestHost> QuestOwner<'_, '_, '_, '_, H> {
    pub(crate) async fn carries_visit_item(
        &self,
        fence: crate::durability::character_progression::CurrentCharacterGameplayFence,
    ) -> bool {
        let Ok(items) = self
            .root
            .read_item_use_inventory(self.character, self.holder, fence.item_fence())
            .await
        else {
            return false;
        };
        items
            .equipment
            .iter()
            .chain(
                items
                    .backpack
                    .iter()
                    .flat_map(|bag| bag.entries.iter().map(|entry| &entry.item)),
            )
            .chain(items.nested.iter().map(|(_, entry)| &entry.item))
            .any(|item| item.definition.production_key == visit_spawn::REQUIRED_ITEM)
    }
}

pub(crate) fn admit(
    runtime: &mut ChannelRuntimeV1,
    actor: ExactActorRef,
    callback: &Callback,
) -> bool {
    let Some(room) = callback.effects.encounter.as_ref() else {
        return false;
    };
    let ([member], [monster]) = (room.players.as_slice(), room.monsters.as_slice()) else {
        return false;
    };
    monster.creature == visit_spawn::CREATURE
        && runtime
            .read_actor_position(actor)
            .is_ok_and(|at| at.position() == local(member.from))
        && runtime
            .admit_visit_defender(local(monster.position))
            .is_ok()
}
