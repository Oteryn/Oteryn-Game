//! Player-owned creatures (CREATURE-AI-1 §2.1, *summons*): summoned and convinced creatures and
//! familiars follow their master, attack what the master attacks and can be attacked by wild
//! monsters. Crystal 201189f8 `src/creatures/creature.cpp:392-438` (`checkSummonMove`),
//! `:1045-1056` (`canFollowMaster`) and `src/creatures/monsters/monster.cpp:1155-1169`.
//!
//! Walking uses the step timer and the planner of all creatures. Everything here costs the
//! companions of the Channel, never its players or its monsters. A companion that fails a check
//! is left out of the turn; it never ends the turn.
use super::*;
use crate::ai_think::companion::{CompanionOrder, companion_sees};
use crate::ai_think::targeting::plane_distance;
use crate::foundation::ConditionDefinition;
use crate::gameplay_transport::attack::creature_blow::CreatureBlow;
use crate::gameplay_transport::attack::in_protection_zone_rule;
use crate::map::boot::BundleMap;
use crate::map::facts::CreatureVisualCue;
use crate::movement::monster_map::{ZonePass, house_at};
use oteryn_gameplay_entities::{CompanionMaster, CompanionSnapshot, OwnerDamageCommand};
use oteryn_gameplay_progression::hit_training::HitBlock;
use std::collections::BTreeMap;

mod casts;

/// How long a standing companion may miss that its master moved or chose a target.
pub(super) const ORDER_PERIOD_US: u64 = 250_000;
/// Crystal creature.cpp:392-438: a familiar farther than this comes to its master's tile.
const FAMILIAR_LEASH: u64 = 15;
/// Any other summon farther than this, or this many floors away, is lost.
const SUMMON_LEASH: u64 = 30;
const SUMMON_FLOORS: u16 = 2;
/// Crystal `utils_definitions.hpp` CONST_ME_POFF and CONST_ME_BLOCKHIT.
const POFF: u16 = 3;
const BLOCK_HIT: u16 = 4;

pub(super) struct CompanionTurn<'a> {
    pub(super) map: Option<&'a BundleMap>,
    pub(super) room: &'a QualifiedNativeEntryRoom,
    pub(super) content: &'a crate::content::native_gameplay::NativeGameplayState,
    pub(super) chat: &'a crate::gameplay_transport::chat_intent::ChatRuntime,
    pub(super) now: oteryn_simulation_determinism::SemanticTimeMicros,
}

impl CompanionTurn<'_> {
    /// Gives each companion its order for this turn, then runs the due attacks, spells and voices.
    pub(super) fn orders(
        &self,
        runtime: &mut ChannelRuntimeV1,
        states: &mut ChannelSpellStates,
        attack: &mut ChannelAttackStates,
        revisions: &crate::ability::RevisionSet,
    ) {
        let owned = runtime.player_companions();
        let ai = &mut states.monster_melee.creature_ai;
        if owned.is_empty() && !ai.has_companions() {
            return;
        }
        let actors = owned
            .iter()
            .map(|(actor, ..)| (actor.actor_local_id(), *actor))
            .collect::<BTreeMap<_, _>>();
        ai.keep_companions(&actors);
        let mut masters = BTreeMap::new();
        for (actor, master, familiar) in owned {
            // The session that owns the creature must still hold the player's slot.
            if runtime
                .player_control_facts(master.actor, master.session)
                .is_err()
                || !self.keep_near(runtime, states, actor, master, familiar)
            {
                continue;
            }
            let ai = &mut states.monster_melee.creature_ai;
            if ai.companion_unadmitted(actor, self.now.get()) {
                // A refused profile stands still; it is tried again one think later.
                let _ = ai.admit_companion(runtime, self.content, actor, self.now.get());
            }
            if !ai.is_companion(actor) {
                continue;
            }
            let order = self.order(runtime, ai, attack, (actor, master, familiar), &actors);
            ai.order_companion(actor, order);
            masters.insert(actor.actor_local_id(), master);
        }
        let thoughts = states.monster_melee.creature_ai.think_companions(
            runtime,
            self.now.get(),
            &crate::gameplay_transport::monster_profile_cycle::native_think_root(self.content),
            revisions,
        );
        if thoughts.is_empty() {
            return;
        }
        let catalogue = states.native_profile_pass.catalogue(self.content);
        for thought in thoughts {
            let actor = thought.actor;
            let Some(master) = masters.get(&actor.actor_local_id()) else {
                continue;
            };
            crate::gameplay_transport::monster_profile_cycle::publish_native_facing(
                runtime,
                &states.monster_melee.creature_ai,
                actor,
            );
            if let Some(voice) = thought.voice_index.and_then(|index| {
                let state = states.monster_melee.creature_ai.state(actor)?;
                let voices = state.profile().behavior().voices.as_ref()?;
                voices.entries.get(index)
            }) {
                self.chat.publish_monster_speech(runtime, actor, voice);
            }
            for (blow, conditions) in thought
                .target
                .map(|target| self.blows(runtime, states, &catalogue, actor, target))
                .into_iter()
                .flatten()
            {
                let Some(target) = thought.target else {
                    break;
                };
                self.strike(
                    runtime,
                    states,
                    attack,
                    *master,
                    (&blow, target, conditions.as_slice()),
                );
            }
            for proposal in &thought.proposals {
                self.cast(runtime, states, attack, *master, (&catalogue, proposal));
            }
        }
    }

    /// Brings a familiar that lost its master to it, and removes another summon that did.
    /// `false` where the creature is gone.
    fn keep_near(
        &self,
        runtime: &mut ChannelRuntimeV1,
        states: &mut ChannelSpellStates,
        actor: ExactActorRef,
        master: CompanionMaster,
        familiar: bool,
    ) -> bool {
        let (Ok(at), Ok(home)) = (
            runtime.read_actor_position(actor),
            runtime.read_actor_position(master.actor),
        ) else {
            return false;
        };
        if at.context() != home.context() {
            return false;
        }
        let (at, home) = (at.position(), home.position());
        let floors = at.floor.abs_diff(home.floor);
        let distance = plane_distance(at, home);
        if familiar {
            // Crystal creature.cpp:407-420: a familiar never arrives on a teleport; it waits
            // until its master has left it.
            if (floors > 0 || distance > FAMILIAR_LEASH) && !self.teleports(home) {
                let moved = runtime.companion_snapshot(actor).is_ok_and(|snapshot| {
                    runtime
                        .follow_companion(master.actor, master.session, &snapshot, home)
                        .is_ok()
                });
                if moved {
                    states.monster_melee.creature_ai.companion_moved(actor);
                }
            }
            return true;
        }
        if floors <= SUMMON_FLOORS && distance <= SUMMON_LEASH {
            return true;
        }
        let Ok(snapshot) = runtime.companion_snapshot(actor) else {
            return false;
        };
        !self.vanish(runtime, &snapshot, master)
    }

    /// Crystal gives a dead or lost summon no body, only a puff of smoke.
    fn vanish(
        &self,
        runtime: &mut ChannelRuntimeV1,
        snapshot: &CompanionSnapshot,
        master: CompanionMaster,
    ) -> bool {
        // The cue names the creature, so it is made while the creature is there.
        let cue = self.effect(runtime, snapshot.actor, snapshot.actor, POFF);
        let gone = runtime
            .despawn_companion(master.actor, master.session, snapshot)
            .is_ok();
        if gone {
            self.emit(runtime, cue);
        }
        gone
    }

    /// What the companion does now. Crystal monster.cpp:1155-1169 attacks the master's attacked
    /// creature or player and follows the master when there is none; it is never the master
    /// itself, nor a creature of a player.
    fn order(
        &self,
        runtime: &ChannelRuntimeV1,
        ai: &crate::ai_think::CreatureAiTable,
        attack: &ChannelAttackStates,
        (actor, master, familiar): (ExactActorRef, CompanionMaster, bool),
        owned: &BTreeMap<u32, ExactActorRef>,
    ) -> CompanionOrder {
        let place = |actor: ExactActorRef| {
            let at = runtime.read_actor_position(actor).ok()?.position();
            Some((at, self.protected(at)?))
        };
        let home = place(master.actor);
        // Crystal tile.cpp:618-628: a familiar enters protection zones while its master attacks
        // nothing.
        let protection = home
            .filter(|_| familiar && attack.held_target(master.actor, master.session).is_none())
            .map(|(home, _)| ZonePass {
                house: house_at(self.room.movement_cells(), home),
            });
        // An unread tile counts as protected.
        let (Some((at, false)), Some((home, home_protected))) = (place(actor), home) else {
            return CompanionOrder {
                follow: Some(master.actor),
                protection,
                ..CompanionOrder::default()
            };
        };
        let sees_hidden = ai
            .state(actor)
            .is_some_and(|state| state.profile().targeting().sense_invisible);
        let hidden = |of: ExactActorRef, session| {
            !sees_hidden
                && runtime
                    .actor_conditions(of, session)
                    .is_ok_and(|conditions| conditions.invisible_at(self.now.get()))
        };
        let target = attack
            .held_target(master.actor, master.session)
            .filter(|target| {
                !home_protected
                    && (runtime.live_creature_health(*target).is_some()
                        || runtime.positioned_player_session(*target).is_some())
                    && owned.get(&target.actor_local_id()) != Some(target)
                    && runtime.tibiadrome_combat_compatible(actor, *target)
                    && !hidden(*target, runtime.positioned_player_session(*target))
                    && place(*target).is_some_and(|(on, safe)| !safe && companion_sees(at, on))
            });
        let follows = familiar
            || (!home_protected
                && companion_sees(at, home)
                && !hidden(master.actor, Some(master.session)));
        CompanionOrder {
            attack: target,
            follow: follows.then_some(master.actor),
            exposed: true,
            protection,
        }
    }

    fn teleports(&self, at: MovementLocalPosition) -> bool {
        crate::map::floor::is_teleport(
            self.room.movement_cells(),
            LogicalCell {
                x: at.x,
                y: at.y,
                z: i32::from(at.floor),
            },
        )
    }

    fn protected(&self, at: MovementLocalPosition) -> Option<bool> {
        in_protection_zone_rule(
            self.room,
            LogicalCell {
                x: at.x,
                y: at.y,
                z: i32::from(at.floor),
            },
        )
    }

    /// The melee hits, with their conditions, `attacker`'s last think chose for `target`, if both
    /// still stand next to each other outside a protection zone.
    fn blows(
        &self,
        runtime: &ChannelRuntimeV1,
        states: &ChannelSpellStates,
        catalogue: &TurnCatalogue,
        attacker: ExactActorRef,
        target: ExactActorRef,
    ) -> Vec<(CreatureBlow, Vec<ConditionDefinition>)> {
        let place = |actor| {
            let at = runtime.read_actor_position(actor).ok()?.position();
            (self.protected(at) == Some(false)).then_some(at)
        };
        let (Some(from), Some(to)) = (place(attacker), place(target)) else {
            return Vec::new();
        };
        if from.floor != to.floor || plane_distance(from, to) > 1 {
            return Vec::new();
        }
        let ai = &states.monster_melee.creature_ai;
        melee_entries(runtime, self.content, catalogue, attacker)
            .into_iter()
            .flatten()
            .filter_map(|entry| {
                let index = entry.definition.entry_index;
                let selection = ai.native_melee_selection(attacker, usize::from(index))?;
                if selection.target != Some(target) {
                    return None;
                }
                let sequence = selection.occurrence.sequence;
                let digest = Sha256::new()
                    .chain_update(b"oteryn:companion-melee:v1")
                    .chain_update(attacker.placement_identity())
                    .chain_update(target.placement_identity())
                    .chain_update(sequence.to_be_bytes())
                    .chain_update(index.to_be_bytes())
                    .finalize();
                let mut occurrence = [0; 16];
                occurrence.copy_from_slice(&digest[..16]);
                let draw = oteryn_simulation_determinism::deterministic_decision_u64(
                    &GameplayDecisionRoot::from_bytes(self.content.source_digest()),
                    DecisionOccurrenceId::from_bytes(occurrence),
                    "companion.melee.damage",
                    0,
                )
                .ok()?;
                let damage =
                    oteryn_gameplay_domain::domain::truncated_normal_draw::truncated_normal_draw(
                        draw,
                        entry.definition.minimum,
                        entry.definition.maximum,
                    )?;
                let blow = CreatureBlow {
                    attacker,
                    sequence,
                    entry: index,
                    damage,
                    spell: None,
                };
                Some((blow, entry.conditions))
            })
            .collect()
    }

    /// One hit of a companion. The master dealt it: the damage and the kill are its own. A hit on
    /// a player waits in the PvP queue, which reads the master's right to it first.
    fn strike(
        &self,
        runtime: &mut ChannelRuntimeV1,
        states: &mut ChannelSpellStates,
        attack: &mut ChannelAttackStates,
        master: CompanionMaster,
        (blow, target, conditions): (&CreatureBlow, ExactActorRef, &[ConditionDefinition]),
    ) {
        if !runtime.contains_live_creature(target) {
            // Refused here means the master let go of the player; there is nothing to hit.
            let _ =
                attack.queue_companion_hit(runtime, blow, (master.actor, master.session), target);
            return;
        }
        if blow.only_conditions() {
            self.condition(runtime, master, (blow, target), conditions);
            return;
        }
        let Ok(snapshot) = runtime.companion_snapshot(target) else {
            return;
        };
        let Ok(lease) = runtime.bound_attacker_lease(master.actor, master.session) else {
            return;
        };
        if states.equipment_reflection_kills.len() >= runtime.actor_slot_capacity()
            || states.equipment_reflection_kills.try_reserve(1).is_err()
        {
            return;
        }
        let Some((block, landed)) = self.land(runtime, attack, blow, &snapshot) else {
            return;
        };
        let Some(damage) = u32::try_from(landed).ok().filter(|damage| *damage > 0) else {
            let cue = self.effect(runtime, blow.attacker, target, block_effect(block));
            self.emit(runtime, cue);
            return;
        };
        let mut stream = if blow.spell.is_some() {
            b"companion-spell:".to_vec()
        } else {
            b"companion-melee:".to_vec()
        };
        stream.extend_from_slice(&blow.attacker.placement_identity());
        stream.extend_from_slice(&blow.entry.to_be_bytes());
        let Ok(result) = runtime.commit_source_damage_at_us(
            target,
            master.actor,
            master.session,
            &stream,
            self.now.get(),
            damage,
            self.now.get(),
        ) else {
            return;
        };
        if let Some(removed) = result.committed_health_loss() {
            let familiar = runtime
                .companion_snapshot(blow.attacker)
                .is_ok_and(|attacker| attacker.state.policy.is_familiar);
            if !familiar {
                // Refused only where nothing was recorded for the master.
                let _ = runtime.attribute_summon_damage(
                    target,
                    master.actor,
                    master.session,
                    u64::from(removed),
                );
            }
            let number = runtime.issue_owner_work().ok().and_then(|stamp| {
                CreatureVisualCue::player_swing_damage(
                    runtime,
                    stamp,
                    master.actor,
                    target,
                    removed,
                    crate::gameplay_transport::analyser::element(blow.kind()),
                    false,
                )
            });
            self.emit(runtime, number);
        }
        if result.applied && result.health_after == 0 {
            states.equipment_reflection_kills.push((
                target,
                crate::combat::CapturedRewardPrincipal {
                    character: lease.character_id(),
                    lease_generation: lease.generation(),
                    actor: master.actor,
                    session: master.session,
                },
                self.now.get(),
            ));
        } else if result.applied {
            // Crystal combat.cpp `CombatHealthFunc`: a hit that did damage brings its conditions.
            self.condition(runtime, master, (blow, target), conditions);
        }
    }

    /// The melee of the wild monsters that thought this turn and hold a companion as target.
    pub(super) fn bites(
        &self,
        runtime: &mut ChannelRuntimeV1,
        states: &mut ChannelSpellStates,
        attack: &mut ChannelAttackStates,
        thought: &[ExactActorRef],
    ) {
        let ai = &states.monster_melee.creature_ai;
        if !ai.has_companions() {
            return;
        }
        let biting = thought
            .iter()
            .filter_map(|actor| Some((*actor, ai.state(*actor)?.target()?)))
            .filter(|(_, target)| ai.is_companion(*target))
            .collect::<Vec<_>>();
        if biting.is_empty() {
            return;
        }
        let catalogue = states.native_profile_pass.catalogue(self.content);
        for (actor, target) in biting {
            for (blow, _) in self.blows(runtime, states, &catalogue, actor, target) {
                self.bite(runtime, attack, &blow, target);
            }
        }
    }

    fn bite(
        &self,
        runtime: &mut ChannelRuntimeV1,
        attack: &mut ChannelAttackStates,
        blow: &CreatureBlow,
        target: ExactActorRef,
    ) {
        let Ok(snapshot) = runtime.companion_snapshot(target) else {
            return;
        };
        let Some(master) = snapshot.state.master else {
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
        if landed >= snapshot.health && !snapshot.state.policy.is_familiar {
            self.vanish(runtime, &snapshot, master);
            return;
        }
        let digest = Sha256::new()
            .chain_update(b"oteryn:companion-bitten:v1")
            .chain_update(blow.attacker.placement_identity())
            .chain_update(target.placement_identity())
            .chain_update(blow.sequence.to_be_bytes())
            .chain_update(blow.entry.to_be_bytes())
            .finalize();
        let occurrence: String = digest.iter().map(|byte| format!("{byte:02x}")).collect();
        let mut binding = occurrence.as_bytes().to_vec();
        binding.push(0);
        binding.extend_from_slice(&landed.to_be_bytes());
        // The familiar's owner settles its death from the committed receipt.
        let _ = runtime
            .borrow_exact_actor_commit()
            .commit_raw_creature_damage_batch(
                &[target],
                OwnerDamageCommand {
                    target: snapshot.state.policy.definition_key.as_bytes(),
                    occurrence: occurrence.as_bytes(),
                    binding: &binding,
                    damage: landed,
                },
                |_| Ok(()),
            );
    }

    fn land(
        &self,
        runtime: &ChannelRuntimeV1,
        attack: &mut ChannelAttackStates,
        blow: &CreatureBlow,
        target: &CompanionSnapshot,
    ) -> Option<(HitBlock, i64)> {
        attack.creature_blow(
            runtime,
            &GameplayDecisionRoot::from_bytes(self.content.source_digest()),
            blow,
            target,
            self.now,
        )
    }

    fn effect(
        &self,
        runtime: &mut ChannelRuntimeV1,
        actor: ExactActorRef,
        at: ExactActorRef,
        effect: u16,
    ) -> Option<CreatureVisualCue> {
        let tile = crate::gameplay_transport::soul_war_scene::wire_position(
            runtime.read_actor_position(at).ok()?.position(),
        )?;
        let stamp = runtime.issue_owner_work().ok()?;
        CreatureVisualCue::effect(runtime, stamp, actor, tile, effect)
    }

    fn emit(&self, runtime: &ChannelRuntimeV1, cue: Option<CreatureVisualCue>) {
        if let (Some(map), Some(cue)) = (self.map, cue) {
            map.facts.emit_creature_visual(runtime, cue);
        }
    }
}

/// Crystal game.cpp:132-162 `sendBlockEffect`: a hit stopped by the defence makes smoke,
/// one stopped by the armour or an immunity a block spark.
const fn block_effect(block: HitBlock) -> u16 {
    match block {
        HitBlock::Defence => POFF,
        _ => BLOCK_HIT,
    }
}
