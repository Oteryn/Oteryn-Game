//! What wild monsters do to other creatures: to the creatures of players, and to the monsters of
//! a faction hostile to their own. Crystal monster.cpp:975-1003 (`isTarget`) and combat.cpp
//! `canDoCombat`.
use super::*;

impl CompanionTurn<'_> {
    /// The melee of the wild monsters that thought this turn and hold a creature as target, and
    /// the spells the monsters chose for one.
    pub(in super::super) fn wild_attacks(
        &self,
        runtime: &mut ChannelRuntimeV1,
        states: &mut ChannelSpellStates,
        attack: &mut ChannelAttackStates,
        thought: &[ExactActorRef],
    ) {
        let ai = &mut states.monster_melee.creature_ai;
        let casts = ai.take_creature_casts();
        let biting = thought
            .iter()
            .filter_map(|actor| Some((*actor, ai.state(*actor)?.target()?)))
            .filter(|(actor, target)| ai.is_companion(*target) || ai.are_enemies(*actor, *target))
            .collect::<Vec<_>>();
        if biting.is_empty() && casts.is_empty() {
            return;
        }
        let catalogue = states.native_profile_pass.catalogue(self.content);
        for (actor, target) in biting {
            for (blow, conditions) in self.blows(runtime, states, &catalogue, actor, target) {
                self.bite(runtime, states, attack, (&blow, target, &conditions));
            }
        }
        for proposal in casts {
            let ai = &states.monster_melee.creature_ai;
            let hits = |creature: &CompanionSnapshot| ai.hurts(proposal.issuer, creature.actor);
            let Some(cast) = self.prepare_cast(runtime, &catalogue, &proposal, hits) else {
                continue;
            };
            for target in cast.victims {
                self.bite(
                    runtime,
                    states,
                    attack,
                    (&cast.blow, target, &cast.conditions),
                );
            }
        }
    }

    /// One hit of a wild monster on another creature.
    fn bite(
        &self,
        runtime: &mut ChannelRuntimeV1,
        states: &mut ChannelSpellStates,
        attack: &mut ChannelAttackStates,
        (blow, target, conditions): (&CreatureBlow, ExactActorRef, &[ConditionDefinition]),
    ) {
        if !runtime.contains_live_creature(target) {
            return;
        }
        if blow.only_conditions() {
            self.condition(runtime, None, (blow, target), conditions);
            return;
        }
        let Ok(snapshot) = runtime.companion_snapshot(target) else {
            return;
        };
        let Some((block, landed)) = self.land(runtime, attack, blow, &snapshot) else {
            return;
        };
        if landed <= 0 {
            let cue = self.effect(runtime, blow.attacker, target, block_effect(block));
            self.emit(runtime, cue);
            return;
        }
        if let Some(master) = snapshot.state.master
            && landed >= snapshot.health
            && !snapshot.state.policy.is_familiar
        {
            self.vanish(runtime, &snapshot, master);
            return;
        }
        if snapshot.state.master.is_none()
            && (states.equipment_reflection_kills.len() >= runtime.actor_slot_capacity()
                || states.equipment_reflection_kills.try_reserve(1).is_err())
        {
            return;
        }
        // The familiar's owner settles its death from the committed receipt.
        let Ok(result) = runtime.commit_creature_hit(blow.attacker, target, landed, self.now.get())
        else {
            return;
        };
        if result.applied && result.health_after == 0 && snapshot.state.master.is_none() {
            // Crystal creature.cpp:531-600: the players who hurt it before share its reward.
            // Nobody gets one where only monsters did; the respawn owner finds it gone.
            let winner = runtime
                .borrow_combat_death()
                .top_damage_contributor(target)
                .ok()
                .and_then(|top| top.present());
            if let Some(winner) = winner {
                states.equipment_reflection_kills.push((
                    target,
                    crate::combat::CapturedRewardPrincipal {
                        character: winner.character,
                        lease_generation: winner.lease_generation,
                        actor: winner.actor,
                        session: winner.session,
                    },
                    self.now.get(),
                ));
            }
        } else if result.applied && result.health_after > 0 {
            self.condition(runtime, None, (blow, target), conditions);
        }
    }
}
