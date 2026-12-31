//! Check possession under the current Item fence before reserving a native
//! actor. The durable transition rechecks carried custody under the same lease.
use super::*;
use oteryn_gameplay_content::content::visit_spawn;
use oteryn_gameplay_dispatch_core::gameplay_transport::quest_callbacks::PendingCallbacks;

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

/// The gate admits the defender before the durable step reads level, Premium and
/// progress. A refusal there must not leave a defender behind in an unclaimed room.
/// An interrupted commit still reserves its defender until recovery.
pub(crate) fn release_refused(
    callbacks: &PendingCallbacks,
    runtime: &mut ChannelRuntimeV1,
    callback: &Callback,
) {
    let Some([monster]) = (callback.key == visit_spawn::ENTRY)
        .then_some(callback.effects.encounter.as_ref())
        .flatten()
        .map(|room| room.monsters.as_slice())
    else {
        return;
    };
    if !callbacks.native_visit_occupied(runtime)
        && let Some(defender) =
            runtime.creature_spawn_actor(&monster.creature, local(monster.position))
        && !runtime.actor_spell_reserved(defender)
        && !callbacks.native_defender_claimed(runtime, defender)
    {
        let _ = runtime.dismiss_visit_defender(defender);
    }
}
