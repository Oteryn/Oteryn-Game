use super::*;
use oteryn_gameplay_dispatch_core::gameplay_transport::quest_callbacks::timed_encounter::shared_trial::reactions::Slot;

impl<H: QuestHost> QuestOwner<'_, '_, '_, '_, H> {
    pub(super) fn spawn_successors(
        &self,
        runtime: &mut ChannelRuntimeV1,
        map: &BundleMap,
        run: &mut Run,
        now: u64,
    ) {
        if !run.reactions.pending.iter().any(|(due, _)| *due <= now) {
            return;
        }
        let Ok(census) = runtime.positioned_melee_census() else {
            return;
        };
        let mut occupied: Vec<_> = census.iter().map(|(_, p, _)| p.position()).collect();
        run.spawned
            .retain(|actor| runtime.contains_live_creature(*actor));
        for (due, slot) in std::mem::take(&mut run.reactions.pending) {
            if due > now {
                run.reactions.pending.push((due, slot));
                continue;
            }
            let monster = &run.trial.waves[slot.wave].monsters[slot.index];
            let at = local(monster.position);
            let clear = !occupied.contains(&at)
                && self.movement_cells.index().lookup(
                    self.movement_cells.scope(),
                    LogicalCell {
                        x: at.x,
                        y: at.y,
                        z: i32::from(at.floor),
                    },
                ) == Ok(CollisionClass::Walkable)
                && !map.facts.quest_callback_blocked(
                    map.overlay.base(),
                    tile(monster.position),
                    false,
                );
            if clear
                && let Ok(policy) = runtime.companion_policy(&monster.creature)
                && let Ok(actors) = runtime.commit_quest_creature_spawn(&[(
                    &monster.creature,
                    policy.maximum_health,
                    at,
                )])
                && let [actor] = actors.as_slice()
            {
                run.required.push(*actor);
                run.spawned.push(*actor);
                run.bind_slot(*actor, slot);
                occupied.push(at);
            } else {
                // Keep the original deadline: a blocked replacement cannot grant victory.
                run.reactions.pending.push((due, slot));
            }
        }
    }
}

pub(super) fn bind_wave(run: &mut Run) {
    for index in 0..run.required.len() {
        run.bind_slot(
            run.required[index],
            Slot {
                wave: run.next,
                index,
            },
        );
    }
    while run.trial.waves[run.next].children_per_death.is_some() {
        run.next += 1;
    }
}
