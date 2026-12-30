//! The switch and its reward boss share one runtime turn. A subsequent
//! operator joins the same live actor, even after it has left its spawn cell.
use super::*;
use oteryn_gameplay_encounter_rules::boss::lever_census;

impl<H: QuestHost> QuestOwner<'_, '_, '_, '_, H> {
    /// Only a fresh spawn continues into the authored escort attempts.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn project_lever_census(
        &self,
        runtime: &mut ChannelRuntimeV1,
        actor: ExactActorRef,
        session: GameSessionId,
        map: &BundleMap,
        encounter: &world_callbacks::Encounter,
        census: &[(
            ExactActorRef,
            MovementPositionSnapshot,
            Option<GameSessionId>,
        )],
        key: u64,
        expected: u64,
        after: EntryFacts,
        close: bool,
    ) -> Option<UseDisposition> {
        let refused = Some(UseDisposition::Rejected);
        let Some(source) = encounter
            .monsters
            .iter()
            .find(|m| lever_census(&m.creature))
        else {
            return refused;
        };
        if runtime.bound_attacker_lease(actor, session).is_err() {
            return refused;
        }
        let Ok(attack) = self.states.attack.try_lock() else {
            return refused;
        };
        let queue = attack.kills().clone();
        drop(attack);
        let project = || {
            map.facts
                .apply_quest_callback(key, expected, after, &[], &[], close, None)
        };
        let live = census.iter().find(|(who, at, _)| {
            room_contains(encounter, at.position())
                && runtime.matches_live_creature_identity(*who, source.creature.as_bytes())
        });
        if close || live.is_some() {
            if !project() {
                return refused;
            }
            if let Some((boss, _, _)) = live {
                queue.register_boss_pull(runtime, *boss, actor, session);
            }
            return Some(UseDisposition::Committed);
        }
        let at = local(source.position);
        if census.iter().any(|(_, pos, _)| pos.position() == at)
            || self.movement_cells.index().lookup(
                self.movement_cells.scope(),
                LogicalCell {
                    x: at.x,
                    y: at.y,
                    z: i32::from(at.floor),
                },
            ) != Ok(CollisionClass::Walkable)
            || map
                .facts
                .quest_callback_blocked(map.overlay.base(), tile(source.position), false)
        {
            return refused;
        }
        let Ok(policy) = runtime.companion_policy(&source.creature) else {
            return refused;
        };
        if policy.reward_boss != Some(true) {
            return refused;
        }
        let Ok(spawned) = runtime.commit_quest_creature_spawn_with_projection(
            &[(source.creature.as_str(), policy.maximum_health, at)],
            project,
        ) else {
            return refused;
        };
        let [boss] = spawned.as_slice() else {
            return refused;
        };
        queue.register_boss_pull(runtime, *boss, actor, session);
        None
    }
}
