//! PARITY-EQUIP-MODIFIERS-1: the worn equipment's critical hit on a drawn swing and its life and
//! mana leech on a committed creature hit.

use super::*;
use crate::gameplay_transport::actor_spell::ChannelSpellStates;
use oteryn_error_codes::{FieldValue, Level, Line};
#[cfg(test)]
use oteryn_gameplay_combat_rules::resolution::equipped_offence::{EquippedOffence, FATAL_ROLL_MAX};
use sha2::Digest;

pub(in crate::gameplay_transport) use oteryn_gameplay_dispatch_core::gameplay_transport::attack::equipped_offence::HitModifiers;
pub(in crate::gameplay_transport) use oteryn_gameplay_dispatch_combat::gameplay_transport::attack::equipped_offence::attacker_offence;
pub(in crate::gameplay_transport) use oteryn_gameplay_dispatch_combat::gameplay_transport::attack::equipped_offence::critical_swing;
#[cfg(test)]
pub(super) use oteryn_gameplay_dispatch_combat::gameplay_transport::attack::equipped_offence::{CRITICAL_EFFECT, FATAL_EFFECT};
pub(super) use oteryn_gameplay_dispatch_combat::gameplay_transport::attack::equipped_offence::leech_hit;
pub(super) use oteryn_gameplay_dispatch_combat::gameplay_transport::attack::equipped_offence::hit_effect;
pub(super) use oteryn_gameplay_dispatch_combat::gameplay_transport::attack::equipped_offence::{
    apply_avatar_critical, cleave_targets,
};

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
