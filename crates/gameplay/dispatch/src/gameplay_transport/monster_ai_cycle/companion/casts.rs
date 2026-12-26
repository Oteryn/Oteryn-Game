//! The spells, the ranged attacks and the conditions of a player's creatures. Crystal
//! monster.cpp:1171-1232 (`doAttacking`, `onThinkDefense`) casts them as any monster's; combat.cpp
//! `canDoCombat` lets a summon hit every creature, and what it does is its master's.
use super::*;
use crate::ai_think::profile_schedule::ScheduleList;
use crate::creature_auto_attack::ProfileAbilityProposal;
use crate::creature_damage_spell::SpellSource;
use crate::foundation::{
    ActorConditionTransition, ApplicationFacts, ConditionDefinition, ConditionSource,
    ConditionSourceKind, ConditionValues, MovementFacing,
};
use crate::gameplay_transport::attack::creature_blow::SpellBlow;
use crate::player_lethal::PlayerHitKind;
use oteryn_gameplay_content::content::creature_attack_geometry::Facing;

impl CompanionTurn<'_> {
    /// Casts one spell the think of `master`'s creature chose.
    pub(super) fn cast(
        &self,
        runtime: &mut ChannelRuntimeV1,
        states: &mut ChannelSpellStates,
        attack: &mut ChannelAttackStates,
        master: CompanionMaster,
        (catalogue, proposal): (&TurnCatalogue, &ProfileAbilityProposal),
    ) {
        if proposal.list == ScheduleList::Defence {
            // Only the healing defences have an owner for creatures.
            let _ = crate::gameplay_transport::monster_profile_cycle::source_heals::heal_companion(
                runtime,
                &mut states.native_self_heals,
                self.content,
                proposal,
                self.now.get(),
            );
            return;
        }
        // It hits every creature that no player owns.
        let hits = |creature: &CompanionSnapshot| creature.state.master.is_none();
        let Some(cast) = self.prepare_cast(runtime, catalogue, proposal, hits) else {
            return;
        };
        for target in &cast.victims {
            self.strike(
                runtime,
                states,
                attack,
                master,
                (&cast.blow, *target, cast.conditions.as_slice()),
            );
        }
    }

    /// The cast of `proposal`, on the creatures that `hits` accepts.
    pub(super) fn prepare_cast(
        &self,
        runtime: &ChannelRuntimeV1,
        catalogue: &TurnCatalogue,
        proposal: &ProfileAbilityProposal,
        hits: impl Fn(&CompanionSnapshot) -> bool,
    ) -> Option<Cast> {
        let snapshot = runtime.companion_snapshot(proposal.issuer).ok()?;
        let record = catalogue.record(
            self.content,
            &snapshot.state.policy.definition_key,
            &snapshot.state.policy.definition_revision,
        )?;
        let definitions = record.attack_definitions.as_ref()?;
        let parent = SpellSource::from_native(
            &record.profile.target,
            proposal.entry_index,
            &definitions.records,
            &definitions.profiles,
            self.content.source_digest(),
        )
        .ok()?;
        let source = parent.on_creatures(proposal)?;
        // The owner of the spells on players has a spell of a wild monster that hits one player.
        if source.area.is_none()
            && snapshot.state.master.is_none()
            && runtime.positioned_player_session(proposal.target).is_some()
        {
            return None;
        }
        let victims = self.victims(runtime, source, proposal, hits)?;
        // A source without an element deals nothing; its conditions are all it does.
        let spell = SpellBlow {
            kind: source
                .element
                .as_deref()
                .map(|element| PlayerHitKind::from_element(Some(element))),
            armor: source.armor,
            range: source.range,
        };
        Some(Cast {
            blow: CreatureBlow {
                attacker: proposal.issuer,
                sequence: think_sequence(proposal)?,
                entry: u16::try_from(proposal.entry_index).ok()?,
                damage: source.drawn_damage(proposal)?,
                spell: Some(spell),
            },
            conditions: source.conditions.clone(),
            victims,
        })
    }

    /// Whom the cast hits: its target, or everybody on the tiles of its area that the centre of
    /// the area sees, outside protection zones. A player only as the ordered target: the PvP
    /// queue reads the right to hit that one player.
    fn victims(
        &self,
        runtime: &ChannelRuntimeV1,
        source: &SpellSource,
        proposal: &ProfileAbilityProposal,
        hits: impl Fn(&CompanionSnapshot) -> bool,
    ) -> Option<Vec<ExactActorRef>> {
        let caster = runtime.read_actor_position(proposal.issuer).ok()?;
        let target = runtime.read_actor_position(proposal.target).ok()?;
        let (from, to) = (caster.position(), target.position());
        if caster.context() != target.context()
            || !companion_sees(from, to)
            || self.protected(from) != Some(false)
            || self.protected(to) != Some(false)
        {
            return None;
        }
        let cells = self.room.movement_cells();
        // A World without a bundle map has no doors that could stand in the way.
        let no_doors = std::collections::BTreeSet::<LogicalCell>::new();
        let closed: &dyn crate::map::floor::CellBlocker = match self.map {
            Some(map) => &map.facts,
            None => &no_doors,
        };
        let doors = crate::map::floor::BundleDoors(closed);
        let sees =
            |from, to| crate::movement::relocate::creature_sight_clear(cells, &doors, from, to);
        if (source.area.is_none() || source.needs_target) && !sees(from, to) {
            return None;
        }
        if source.area.is_none() {
            return Some(vec![proposal.target]);
        }
        let facing = caster.facing().map(|facing| match facing {
            MovementFacing::North => Facing::North,
            MovementFacing::East => Facing::East,
            MovementFacing::South => Facing::South,
            MovementFacing::West => Facing::West,
        });
        let center = source.cast_center(from, to, facing).ok()?;
        let mut victims = Vec::new();
        for (x, y, floor) in source.target_tiles(from, to, facing).ok()? {
            let at = MovementLocalPosition { x, y, floor };
            let on_target =
                at == to && runtime.positioned_player_session(proposal.target).is_some();
            let creatures = runtime.positioned_creatures_at(at);
            if (creatures.is_empty() && !on_target)
                || self.protected(at) != Some(false)
                || !sees(center, at)
            {
                continue;
            }
            if on_target {
                victims.push(proposal.target);
            }
            victims.extend(
                creatures
                    .into_iter()
                    .map(|(actor, _)| actor)
                    .filter(|actor| {
                        *actor != proposal.issuer
                            && runtime.tibiadrome_combat_compatible(proposal.issuer, *actor)
                            && runtime
                                .companion_snapshot(*actor)
                                .is_ok_and(|creature| hits(&creature))
                    }),
            );
        }
        Some(victims)
    }

    /// Puts the conditions of a hit on the creature that took it. Their ticks name the master as
    /// the source, so the damage over time is its damage.
    pub(super) fn condition(
        &self,
        runtime: &mut ChannelRuntimeV1,
        master: CompanionMaster,
        (blow, target): (&CreatureBlow, ExactActorRef),
        conditions: &[ConditionDefinition],
    ) {
        let root = GameplayDecisionRoot::from_bytes(self.content.source_digest());
        for (index, definition) in (0_u16..).zip(conditions) {
            let Ok(before) = runtime.companion_snapshot(target) else {
                return;
            };
            let Ok(base_speed) = u16::try_from(before.state.policy.base_speed) else {
                return;
            };
            let digest = Sha256::new()
                .chain_update(b"oteryn:companion-condition:v1")
                .chain_update(blow.attacker.placement_identity())
                .chain_update(target.placement_identity())
                .chain_update(blow.sequence.to_be_bytes())
                .chain_update(blow.entry.to_be_bytes())
                .chain_update(index.to_be_bytes())
                .finalize();
            let mut occurrence = [0; 16];
            occurrence.copy_from_slice(&digest[..16]);
            let facts = ApplicationFacts {
                now: self.now.get(),
                base_speed,
                mana_shield_capacity: 0,
                target_reentry_protected: false,
                source_reentry_protected: false,
                target_is_player: false,
                decision_root: &root,
                occurrence: DecisionOccurrenceId::from_bytes(occurrence),
            };
            // Damage over time runs in the creature's own state, whose ticks credit a player;
            // every other condition is read from the slot.
            if ticks_damage(definition) {
                let mut next = before.state.clone();
                let applied = next.conditions.apply(
                    definition,
                    Some(master.actor),
                    ConditionSourceKind::Player,
                    &next.policy.condition_immunities,
                    &facts,
                );
                if applied.is_ok() {
                    let _ = runtime.compare_companion_state(&before, next);
                }
                continue;
            }
            let plan = runtime.prepare_actor_condition(
                target,
                None,
                ActorConditionTransition::Apply {
                    definition,
                    source: ConditionSource {
                        actor: master.actor,
                        session: Some(master.session),
                        kind: ConditionSourceKind::Player,
                    },
                    immunities: &before.state.policy.condition_immunities,
                    facts,
                },
                self.now,
            );
            if let Ok(plan) = plan {
                let _ = runtime.commit_actor_condition(&plan, self.now);
            }
        }
    }
}

pub(super) struct Cast {
    pub(super) blow: CreatureBlow,
    conditions: Vec<ConditionDefinition>,
    pub(super) victims: Vec<ExactActorRef>,
}

/// The think the cast belongs to, from its occurrence `ai-profile:<actor>:<think>:<list>:<entry>`.
fn think_sequence(proposal: &ProfileAbilityProposal) -> Option<u64> {
    proposal
        .occurrence
        .id()
        .as_str()
        .rsplit(':')
        .nth(2)?
        .parse()
        .ok()
}

const fn ticks_damage(definition: &ConditionDefinition) -> bool {
    matches!(
        definition.values(),
        ConditionValues::DamageSchedule { .. }
            | ConditionValues::DamageOverTime { .. }
            | ConditionValues::DamageSequence { .. }
    )
}
