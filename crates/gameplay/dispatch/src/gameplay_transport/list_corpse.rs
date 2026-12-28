//! The body of a dead creature between its death and the commit that mints its corpse, and the
//! body of a corpse whose time is over. Both follow memory while the list of the Channel is on.
use super::ComposedFreshAdmission;
use super::world_spatial::ChannelEntity;
#[cfg(test)]
use crate::domain::loot_data::LootDefinitionRef;
use crate::foundation::ChannelRuntimeV1;
use oteryn_gameplay_entities::carrier::VisibleRuntimeActor;

#[cfg(test)]
#[allow(unused_imports)]
pub(super) use oteryn_gameplay_dispatch_core::gameplay_transport::list_corpse::hide_due_corpses;
pub(super) use oteryn_gameplay_dispatch_monsters::gameplay_transport::list_corpse::NotKnown;
use oteryn_gameplay_dispatch_monsters::gameplay_transport::list_corpse::body;

impl ComposedFreshAdmission<'_, '_, '_> {
    /// The body that `dead` leaves, from its kind and the reward table; `None` if it leaves none.
    pub(super) fn left_by(
        &self,
        runtime: &ChannelRuntimeV1,
        dead: &VisibleRuntimeActor,
    ) -> Result<Option<ChannelEntity>, NotKnown> {
        let actor = dead.actor;
        if runtime.is_tibiadrome(actor) || runtime.soulpit_variant(actor).is_some() {
            return Ok(None);
        }
        if runtime.pending_source_corpse_actor() == Some(actor)
            || runtime.source_creature_death_pending(actor).unwrap_or(true)
        {
            return Err(NotKnown);
        }
        let Ok(creature) = runtime.companion_snapshot_including_dead(actor) else {
            return Err(NotKnown);
        };
        let policy = &creature.state.policy;
        if creature.state.master.is_some() || policy.is_familiar {
            return Ok(None);
        }
        let rewards = self.reward_table();
        Ok(rewards
            .row(&policy.definition_key)
            .ok()
            .or_else(|| rewards.reward_boss_corpse(&policy.definition_key))
            .and_then(|row| {
                let corpse = row.corpse_item.as_ref()?;
                body(runtime, self.active_generation, dead, corpse)
            }))
    }
}

#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use crate::content::native_gameplay::test_support::activated_with_item_keys;
    use crate::foundation::{ChannelId, MovementLocalPosition, NodeId};
    use crate::gameplay_transport::item_ref_admission::visible_corpses;
    use oteryn_gameplay_content::content::channel_content_pin::ChannelContentPin;

    const KEYS: &[u8] =
        include_bytes!("../../../../../tools/content-schema/native-gameplay/item-keys.json");
    const CORPSE: &str = "oteryn:item.tibia.i1000";
    const ITEM: [u8; 16] = [0x01, 0x90, 0, 0, 0, 1, 0x70, 0, 0x80, 0, 0, 0, 0, 0, 0, 1];

    fn uuid(tag: u8) -> [u8; 16] {
        [
            0x01, 0x90, 0, 0, 0, tag, 0x70, 0, 0x80, 0, 0, 0, 0, 0, 0, tag,
        ]
    }

    /// One creature dies. Its body from memory equals the corpse after the commit in every field,
    /// a corpse that the pinned index does not name has no body, and at its time it is gone.
    #[test]
    fn a_body_is_the_corpse_before_its_commit_and_leaves_at_its_time() {
        let controller = activated_with_item_keys(Some(KEYS));
        let generation = controller.active().unwrap();
        let identity = generation.identity();
        let pin = ChannelContentPin::from_activation(
            identity.world_id(),
            1,
            identity.server_artifact_digest(),
            identity.client_artifact_digest(),
            [3; 32],
            [4; 32],
            (100, 100, 7),
        );
        let mut runtime = ChannelRuntimeV1::from_committed_assignment(
            identity.world_id(),
            ChannelId::decode(&uuid(0x61)).unwrap(),
            NodeId::decode(&uuid(0x62)).unwrap(),
            1,
            1,
            1,
            "runtime-scope-assignment:1",
            4,
            pin,
        )
        .unwrap();
        let creature = runtime
            .admit_pinned_test_creature(MovementLocalPosition {
                x: 101,
                y: 100,
                floor: 7,
            })
            .unwrap();
        runtime
            .commit_monster_lab_damage(creature, b"list-corpse", 20)
            .unwrap();
        let mut death = runtime.borrow_combat_death();
        let receipt = death.committed_lethal_receipt(creature).unwrap();
        death.project_committed_lethal(receipt).unwrap();

        let dead = runtime.projected_death_actor(creature).unwrap();
        let named = LootDefinitionRef::new("Item", CORPSE, "definition-r1");
        let shown = body(&runtime, Some(generation), &dead, &named).unwrap();
        assert!(runtime.bound_corpse(shown.identity).is_none());
        let unnamed = LootDefinitionRef::new("Item", "oteryn:item.unknown", "definition-r1");
        assert!(body(&runtime, Some(generation), &dead, &unnamed).is_none());
        assert!(body(&runtime, None, &dead, &named).is_none());

        runtime
            .bind_corpse_item(creature, ITEM, "Item", CORPSE, "definition-r1")
            .unwrap();
        assert_eq!(visible_corpses(&runtime, Some(generation)), [shown]);

        assert!(!hide_due_corpses(&mut runtime, &[uuid(9)]));
        assert_eq!(visible_corpses(&runtime, Some(generation)).len(), 1);
        assert!(hide_due_corpses(&mut runtime, &[ITEM]));
        assert!(visible_corpses(&runtime, Some(generation)).is_empty());
        assert!(runtime.bound_corpse(shown.identity).is_none());
        assert!(!hide_due_corpses(&mut runtime, &[ITEM]));
    }
}
