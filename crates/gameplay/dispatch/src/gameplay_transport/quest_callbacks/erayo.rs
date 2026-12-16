//! Crystal 201189f data-global/scripts/quests/assassin_outfit/movements_erayo_house.lua.
use super::*;

const STAIRS: MovementLocalPosition = MovementLocalPosition {
    x: 32517,
    y: 32910,
    floor: 8,
};
const EJECTION: MovementLocalPosition = MovementLocalPosition {
    x: 32519,
    y: 32914,
    floor: 7,
};

pub(super) fn is_hut_entrance(
    map: &BundleMap,
    origin: MovementLocalPosition,
    entered: MovementLocalPosition,
) -> bool {
    entered == STAIRS
        && origin.floor == 7
        && origin.x.abs_diff(32517) <= 1
        && origin.y.abs_diff(32909) <= 1
        && map
            .overlay
            .base()
            .tile(32517, 32909, -7)
            .is_some_and(|tile| {
                (0..tile.depths().len()).any(|index| {
                    u8::try_from(index)
                        .ok()
                        .is_some_and(|i| tile.appearance(i) == Some(485))
                })
            })
}

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(super) async fn assassin_hut_entry(
        &self,
        permit: &SpellLanePermit,
        actor: ExactActorRef,
        session: GameSessionId,
        origin: MovementPositionSnapshot,
        entered: MovementPositionSnapshot,
        map: &BundleMap,
    ) -> MovementPositionSnapshot {
        let has_ring = if let Ok(Some(fence)) = self.current_quest_fence(session).await {
            self.root
                .read_item_use_inventory(self.character, self.holder, fence.item_fence())
                .await
                .is_ok_and(|items| {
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
                        .any(|item| item.definition.production_key == "oteryn:item.tibia.i3086")
                })
        } else {
            false
        };
        let policy = match self.special_movement_policy(permit, actor, session).await {
            Ok(policy) => policy,
            Err(busy) => {
                super::super::flag_busy(busy);
                return entered;
            }
        };
        let locks = tokio::time::timeout(std::time::Duration::from_secs(10), async {
            loop {
                let runtime = self.runtime.lock().await;
                if let Ok(states) = self.states.spell_states.try_lock() {
                    break (runtime, states);
                }
                drop(runtime);
                drop(self.states.spell_states.lock().await);
            }
        })
        .await;
        let Ok((mut runtime, mut states)) = locks else {
            return entered;
        };
        let now = self.owner_now();
        if runtime.read_actor_position(actor) != Ok(entered)
            || states.is_dead(actor)
            || states.has_pending_spell_commit(actor, session)
            || has_ring
            || states.native_actor_invisible(&runtime, actor, Some(session), now) == Some(true)
        {
            return entered;
        }
        let closed = crate::map::floor::BundleDoors(&map.facts);
        let blocked = super::super::pvp_live::pz_blocked(&states, actor, session, now);
        let proof = [EJECTION, origin.position()]
            .into_iter()
            .find_map(|destination| {
                crate::map::floor::prepare_quest_callback_teleport(
                    &runtime,
                    self.movement_cells(),
                    actor,
                    session,
                    entered,
                    destination,
                    blocked,
                    &closed,
                )
                .ok()
            });
        let Some(snapshot) = proof.and_then(|proof| runtime.commit_source_step(proof).ok()) else {
            return entered;
        };
        states.stage_special_movement_step(
            &runtime,
            map,
            actor,
            session,
            now.get(),
            Some(entered.position()),
            snapshot.position(),
            policy,
        );
        self.states.chat.push_quest_feedback(
            session,
            "Why are you sneaking around to my house? Think I don't see you?",
        );
        if let Some(at) = native(snapshot.position()) {
            let _ = map.facts.emit_movement_effect(at, 3);
        }
        snapshot
    }
}
