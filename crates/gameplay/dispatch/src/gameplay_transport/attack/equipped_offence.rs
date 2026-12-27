//! PARITY-EQUIP-MODIFIERS-1: the worn equipment's critical hit on a drawn swing and its life and
//! mana leech on a committed creature hit.

use super::*;
use crate::gameplay_transport::actor_spell::ChannelSpellStates;
use oteryn_error_codes::{FieldValue, Level, Line};
use oteryn_gameplay_combat_rules::resolution::equipped_offence::{
    EquippedOffence, FATAL_ROLL_MAX, leech_amount_for_targets,
};
use sha2::Digest;

/// The attacker's installed offence and the current swing's event bonus.
pub(in crate::gameplay_transport) fn attacker_offence(
    states: &ChannelSpellStates,
    runtime: &ChannelRuntimeV1,
    actor: ExactActorRef,
    session: GameSessionId,
) -> EquippedOffence {
    use oteryn_gameplay_foundation::scheduled_events;

    let Some(state) = states.get(runtime, actor, session) else {
        return EquippedOffence::default();
    };
    let mut offence = state.equipped_offence();
    let rates = scheduled_events::current_rates();
    offence.onslaught_bonus = rates
        .overload_profile
        .map_or(0, |event| event.onslaught_permyriad());
    offence.exaltation_overload = rates.overload_profile.is_none()
        && rates.exaltation_overload
        && runtime.read_actor_position(actor).is_ok_and(|snapshot| {
            let position = snapshot.position();
            scheduled_events::exaltation_overload_allowed_at(position.x, position.y)
        });
    let (life, mana) = super::super::item_spell_augments::world_event_leech(runtime);
    offence.life_leech = offence.life_leech.saturating_add(life);
    offence.mana_leech = offence.mana_leech.saturating_add(mana);
    offence
}

/// Crystal player.cpp:7448-7458 applies Avatar critical skills to weapon swings.
pub(super) fn apply_avatar_critical(
    offence: &mut EquippedOffence,
    state: &crate::spell::cast::PlayerSpellState,
    now: SemanticTimeMicros,
) {
    use oteryn_gameplay_domain::domain::condition::ConditionValues;
    if let Some(ConditionValues::Attributes {
        critical_chance_percent,
        critical_extra_percentage_points,
        ..
    }) = state.owned_conditions().attributes_at(now.get())
    {
        let permyriad =
            |percent: u32| u16::try_from(percent.saturating_mul(100)).unwrap_or(u16::MAX);
        offence.critical_chance = offence
            .critical_chance
            .saturating_add(permyriad(critical_chance_percent));
        offence.critical_damage = offence
            .critical_damage
            .saturating_add(permyriad(critical_extra_percentage_points));
    }
}

/// `Combat::applyExtensions` (`combat.cpp:2724-2742`): a drawn swing meets the critical roll
/// before the target's defence, armor or the PvP halving. The caller supplies the attack's
/// shared tagged critical draw; target-specific damage draws remain independent. EQMOD2 then
/// draws the tier/amplified fatal hit and adds its rounded 60% bonus. `None` when a required draw cannot be made (fail closed).
pub(in crate::gameplay_transport) fn critical_swing(
    offence: &EquippedOffence,
    root: &GameplayDecisionRoot,
    attacker: ExactActorRef,
    lineage: CommandRef,
    ordinal: u16,
    damage: i64,
    critical_roll: u64,
) -> Option<(i64, bool)> {
    let rolls_fatal =
        offence.weapon_tier > 0 || offence.exaltation_overload || offence.onslaught_bonus > 0;
    if damage <= 0 || (!offence.rolls_critical() && !rolls_fatal) {
        return Some((damage, false));
    }
    let damage = u32::try_from(damage).ok()?;
    let damage = if offence.rolls_critical() {
        offence.critical(damage, critical_roll)
    } else {
        damage
    };
    let (damage, fatal) = if rolls_fatal {
        let roll = swing_draw(
            root,
            attacker,
            lineage,
            ordinal,
            b"fatal-hit",
            "attack.fatal-hit",
            0,
            FATAL_ROLL_MAX,
        )?;
        let roll = u64::try_from(roll).ok()?;
        // A successful fatal bonus rounds to at least one on positive damage.
        // Leave one point of headroom to detect it, then restore any saturated base.
        let basis = damage.min(u32::MAX - 1);
        let after_fatal = offence.fatal(basis, roll);
        (damage.max(after_fatal), after_fatal > basis)
    } else {
        (damage, false)
    };
    Some((i64::from(damage), fatal))
}

#[derive(Debug, Clone, Copy, Default)]
pub(in crate::gameplay_transport) struct HitModifiers {
    pub(super) critical: bool,
    pub(super) fatal: bool,
    pub(super) perfect_shot: bool,
}

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(in crate::gameplay_transport) fn publish_hit_modifiers(
        &self,
        runtime: &ChannelRuntimeV1,
        states: &mut ChannelSpellStates,
        (attacker, session): (ExactActorRef, GameSessionId),
        (target, position): (ExactActorRef, Option<MovementLocalPosition>),
        occurrence: &str,
        modifiers: HitModifiers,
    ) {
        let HitModifiers {
            critical,
            fatal,
            perfect_shot,
        } = modifiers;
        if !critical && !fatal && !perfect_shot {
            return;
        }

        let trace_id = hex(&sha2::Sha256::new()
            .chain_update(occurrence.as_bytes())
            .chain_update(target.placement_identity())
            .finalize()[..16]);
        oteryn_error_codes::emit(
            "oteryn-game-server",
            &Line::new(Level::Info, "gameplay_transport", "combat_hit_modifiers")
                .trace(&trace_id)
                .field(
                    "critical",
                    FieldValue::Token(if critical { "true" } else { "false" }),
                )
                .field(
                    "fatal",
                    FieldValue::Token(if fatal { "true" } else { "false" }),
                )
                .field(
                    "perfect_shot",
                    FieldValue::Token(if perfect_shot { "true" } else { "false" }),
                ),
        );

        // Crystal game.cpp:8103-8106 and utils_definitions.hpp:141,195.
        let effect_id = if fatal {
            230
        } else if critical {
            173
        } else {
            0
        };
        if let Some(position) = position {
            states
                .sounds
                .record_item_effect(runtime, attacker, position, effect_id, false);
        }
        // Crystal adds the label to attacker feedback, with no perfect-shot magic effect.
        if perfect_shot {
            self.states
                .chat
                .push_system_feedback(session, "perfect shot");
        }
    }
}

// Crystal 201189f8 src/utils/utils_definitions.hpp:141,195.
pub(super) const CRITICAL_EFFECT: u16 = 173;
pub(super) const FATAL_EFFECT: u16 = 230;

/// The hit effect of one drawn swing, from the same draws `critical_swing` uses.
/// Crystal 201189f8 src/game/game.cpp:8103-8106 gives a fatal hit precedence over
/// the critical one. `None` for an ordinal hit or when the fatal draw cannot be made.
pub(super) fn hit_effect(
    offence: &EquippedOffence,
    root: &GameplayDecisionRoot,
    attacker: ExactActorRef,
    lineage: CommandRef,
    ordinal: u16,
    critical_roll: u64,
) -> Option<u16> {
    if offence.weapon_tier > 0 || offence.exaltation_overload {
        let roll = swing_draw(
            root,
            attacker,
            lineage,
            ordinal,
            b"fatal-hit",
            "attack.fatal-hit",
            0,
            FATAL_ROLL_MAX,
        )?;
        // A successful roll adds the rounded 60% bonus even to a one-point hit.
        if offence.fatal(1, u64::try_from(roll).ok()?) > 1 {
            return Some(FATAL_EFFECT);
        }
    }
    (offence.rolls_critical() && critical_roll <= u64::from(offence.player_critical().0))
        .then_some(CRITICAL_EFFECT)
}

/// Only an applied owner receipt permits leech. The admitted attack supplies
/// its pre-Prey, pre-overkill damage; HP loss is not the leech basis. Both gains
/// use the existing compare-committed vitals write and cannot replay.
pub(super) fn leech_hit(
    states: &mut ChannelSpellStates,
    runtime: &ChannelRuntimeV1,
    actor: ExactActorRef,
    session: GameSessionId,
    offence: &EquippedOffence,
    (damage, affected): (u32, usize),
    result: &crate::foundation::OwnerDamageResult,
) {
    if !result.applied || (offence.life_leech == 0 && offence.mana_leech == 0) {
        return;
    }
    let Some(next) = states.get(runtime, actor, session).and_then(|state| {
        state.after_leech(
            leech_amount_for_targets(damage, offence.life_leech, affected),
            leech_amount_for_targets(damage, offence.mana_leech, affected),
        )
    }) else {
        return;
    };
    let gained = states.get(runtime, actor, session).map_or(0, |before| {
        next.vitals().health.saturating_sub(before.vitals().health)
    });
    if states.commit(runtime, actor, session, next) {
        states.analyser.impact(actor, session, gained, None);
    }
}

/// Reuse target admission for each occupied flank tile; no generic radius or chain.
pub(super) fn cleave_targets(
    entry: &ActorAttack,
    selected: &drain::SelectedSwing,
    runtime: &ChannelRuntimeV1,
    room: &QualifiedNativeEntryRoom,
    now: SemanticTimeMicros,
) -> Vec<ExactActorRef> {
    if selected.weapon.ranged.is_some()
        || !matches!(selected.weapon.weapon, SwingWeapon::Melee { .. })
    {
        return Vec::new();
    }
    let Ok(from) = runtime.read_actor_position(entry.actor) else {
        return Vec::new();
    };
    let Ok(to) = runtime.read_actor_position(selected.target) else {
        return Vec::new();
    };
    let (from, to) = (from.position(), to.position());
    let Some(tiles) = oteryn_gameplay_combat_rules::resolution::equipped_offence::cleave_tiles(
        (from.x, from.y),
        (to.x, to.y),
    ) else {
        return Vec::new();
    };
    // A cleaved tile lies beside the attacker.
    let visible = runtime.visible_entities_near(from, 1);
    let mut targets = Vec::new();
    for tile in tiles {
        for row in visible.creatures.iter().chain(if entry.modes.secure {
            [].iter()
        } else {
            visible.players.iter()
        }) {
            if row.actor == entry.actor || row.actor == selected.target {
                continue;
            }
            let Ok(position) = runtime.read_actor_position(row.actor) else {
                continue;
            };
            let at = position.position();
            if at.floor != to.floor || (at.x, at.y) != tile {
                continue;
            }
            let Ok(facts) = target_facts(runtime, room, entry.actor, entry.session, row.actor, now)
            else {
                continue;
            };
            if facts.present_and_visible
                && facts.attackable_kind
                && facts.alive
                && facts.same_floor
                && facts.distance <= 1
                && !facts.attacker_in_protection_zone
                && !facts.target_in_protection_zone
                && !facts.attacker_reentry_protected
                && !facts.target_reentry_protected
            {
                targets.push(row.actor);
            }
        }
    }
    targets
}

#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
mod global_leech_tests {
    use super::*;
    use crate::gameplay_transport::actor_spell::tests::{FACTS, runtime_with_player};
    use crate::spell::cast::PlayerSpellState;

    #[test]
    fn exaltation_overload_rolls_onslaught_without_equipment_only_on_the_mainland()
    -> Result<(), String> {
        use oteryn_gameplay_foundation::scheduled_events::{Schedule, test_clock};

        // The deterministic schedule clock uses 2030-01-01 00:00:00 UTC.
        let schedule = Schedule::parse(
            r#"{"events":[{"name":"Exaltation Overload","startdate":"01/01/2030","enddate":"01/02/2030"}]}"#,
        )
        .map_err(|error| format!("{error:?}"))?;
        let swing = |(x, y), at| -> Result<i64, String> {
            let _clock = test_clock::set(schedule.clone(), at);
            let (mut runtime, actor, session) = runtime_with_player(65);
            runtime
                .initialize_source_pinned_lab_player_position(
                    actor,
                    session,
                    MovementLocalPosition { x, y, floor: -7 },
                )
                .map_err(|error| format!("{error:?}"))?;
            let mut states = ChannelSpellStates::default();
            let player = PlayerSpellState::new(FACTS, 0, 0).ok_or("character invalid")?;
            states.actors.push((actor, session, player));
            let offence = attacker_offence(&states, &runtime, actor, session);
            let lineage =
                CommandRef::new(session, CommandId::new(1).map_err(|e| format!("{e:?}"))?);
            let root = GameplayDecisionRoot::from_bytes([1; 32]);

            // Find an occurrence whose fatal draw succeeds only with the event.
            let ordinal = (0..u16::MAX)
                .find(|ordinal| {
                    swing_draw(
                        &root,
                        actor,
                        lineage,
                        *ordinal,
                        b"fatal-hit",
                        "attack.fatal-hit",
                        0,
                        FATAL_ROLL_MAX,
                    )
                    .is_some_and(|roll| roll < 105)
                })
                .ok_or("no event-eligible draw")?;
            critical_swing(&offence, &root, actor, lineage, ordinal, 100, 10_000)
                .map(|(damage, _)| damage)
                .ok_or_else(|| "missing swing draw".into())
        };

        let start = 1_893_456_000;
        assert_eq!(swing((32369, 32241), start)?, 160);
        assert_eq!(swing((32369, 32241), start - 1)?, 100);
        assert_eq!(swing((32097, 32219), start)?, 100); // Rookgaard
        assert_eq!(swing((32062, 31895), start)?, 100); // Dawnport
        Ok(())
    }

    #[test]
    fn equipped_offence_boundary_roll_through_dispatch() -> Result<(), String> {
        let (_, actor, session) = runtime_with_player(64);
        let root = GameplayDecisionRoot::from_bytes([7; 32]);
        let offence = EquippedOffence {
            weapon_tier: 1,
            ..EquippedOffence::default()
        };
        for (command, roll, damage) in [(7_637, 49, 160), (23_914, 50, 100), (6_868, 10_000, 100)] {
            let lineage =
                CommandRef::new(session, CommandId::new(command).map_err(|e| e.to_string())?);
            assert_eq!(
                swing_draw(
                    &root,
                    actor,
                    lineage,
                    0,
                    b"fatal-hit",
                    "attack.fatal-hit",
                    0,
                    10_000
                ),
                Some(roll)
            );
            assert_eq!(
                critical_swing(&offence, &root, actor, lineage, 0, 100, 10_000),
                Some((damage, damage > 100))
            );
        }
        Ok(())
    }

    #[test]
    fn a_fatal_roll_replaces_the_critical_cue_for_the_same_hit() -> Result<(), String> {
        let (_, actor, session) = runtime_with_player(64);
        let root = GameplayDecisionRoot::from_bytes([7; 32]);
        let tiered = EquippedOffence {
            weapon_tier: 1,
            ..EquippedOffence::default()
        };
        let lineage = |command| {
            CommandId::new(command)
                .map(|id| CommandRef::new(session, id))
                .map_err(|e| e.to_string())
        };
        // Command 7_637 draws fatal roll 49 (a hit), 23_914 draws 50 (a miss).
        for (offence, command, critical_roll, effect) in [
            (&tiered, 7_637, 10_000, Some(FATAL_EFFECT)),
            (&tiered, 7_637, 1, Some(FATAL_EFFECT)),
            (&tiered, 23_914, 1, Some(CRITICAL_EFFECT)),
            (&tiered, 23_914, 10_000, None),
            (&EquippedOffence::default(), 7_637, 1, Some(CRITICAL_EFFECT)),
            (&EquippedOffence::default(), 7_637, 10_000, None),
        ] {
            assert_eq!(
                hit_effect(offence, &root, actor, lineage(command)?, 0, critical_roll),
                effect
            );
        }
        Ok(())
    }

    #[test]
    fn global_auto_leech_area_weights_and_rounds_each_committed_hit() -> Result<(), String> {
        let (runtime, actor, session) = runtime_with_player(64);
        let mut states = ChannelSpellStates::default();
        let mut player = PlayerSpellState::new(FACTS, 0, 0).ok_or("character invalid")?;
        player.restore_saved_vitals(20, 20);
        states.actors.push((actor, session, player));
        let offence = EquippedOffence::from_sums(0, 0, 1600, 800);
        let receipt = crate::foundation::OwnerDamageResult {
            applied: true,
            health_before: 20,
            health_after: 0,
        };
        let hits = [100, 300];
        for damage in hits {
            leech_hit(
                &mut states,
                &runtime,
                actor,
                session,
                &offence,
                (damage, hits.len()),
                &receipt,
            );
        }
        let after = states
            .get(&runtime, actor, session)
            .ok_or("caster missing")?;
        // Formulae r1205374: the two damage values each contribute at 55%.
        assert_eq!((after.vitals().health, after.vitals().mana), (56, 39));
        Ok(())
    }

    #[test]
    fn global_auto_leech_uses_calculated_damage_and_rejects_unapplied_receipt() -> Result<(), String>
    {
        let (runtime, actor, session) = runtime_with_player(64);
        let mut states = ChannelSpellStates::default();
        let mut player = PlayerSpellState::new(FACTS, 0, 0).ok_or("character invalid")?;
        player.restore_saved_vitals(20, 20);
        states.actors.push((actor, session, player));
        let offence = EquippedOffence::from_sums(0, 0, 1600, 1600);
        let mut receipt = crate::foundation::OwnerDamageResult {
            applied: true,
            health_before: 20,
            health_after: 0,
        };
        leech_hit(
            &mut states,
            &runtime,
            actor,
            session,
            &offence,
            (100, 1),
            &receipt,
        );
        let after = states
            .get(&runtime, actor, session)
            .ok_or("current caster missing")?
            .clone();
        assert_eq!((after.vitals().health, after.vitals().mana), (36, 36));
        receipt.applied = false;
        leech_hit(
            &mut states,
            &runtime,
            actor,
            session,
            &offence,
            (100, 1),
            &receipt,
        );
        assert_eq!(states.get(&runtime, actor, session), Some(&after));
        Ok(())
    }
}
