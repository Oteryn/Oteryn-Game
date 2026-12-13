use super::*;
use crate::foundation::{CommandId, CommandRef};
use crate::gameplay_transport::actor_spell::{
    ChannelSpellStates, commit_owner_batch, stage_player_batch_with_magnitude,
};
use crate::spell::combat_batch::{OwnerCombatBatch, SpellOccurrenceBinding};
use oteryn_simulation_determinism::SemanticTimeMicros;

#[test]
fn menacing_carnivor_reflects_only_physical_hits_before_overkill_clamping()
-> Result<(), &'static str> {
    spell_recoil(
        "menacing_carnivor",
        &[
            (Element::Physical, 12, 100),
            (Element::Physical, 2_000, 100),
            (Element::Energy, 2_000, 0),
        ],
        None,
        false,
    )
}

#[test]
fn world_reflectors_return_their_qualified_spell_element() -> Result<(), &'static str> {
    for (creature, element, percent) in [
        ("burster_spectre", Element::Ice, 133),
        ("crazed_summer_rearguard", Element::Fire, 70),
        ("crazed_summer_vanguard", Element::Fire, 70),
        ("crazed_winter_rearguard", Element::Ice, 70),
        ("crazed_winter_vanguard", Element::Ice, 70),
        ("gazer_spectre", Element::Fire, 133),
        ("ripper_spectre", Element::Earth, 133),
        ("soul_broken_harbinger", Element::Ice, 70),
        ("spiky_carnivor", Element::Physical, 50),
    ] {
        let other = if element == Element::Physical {
            Element::Fire
        } else {
            Element::Physical
        };
        spell_recoil(
            creature,
            &[(element, 20, percent), (other, 20, 0)],
            None,
            false,
        )?;
    }
    Ok(())
}

#[test]
fn capped_spell_recoil_uses_defense_prey_for_its_reflector() -> Result<(), &'static str> {
    for (prey, reduction) in [("spiky_carnivor", 0), ("menacing_carnivor", 30)] {
        spell_recoil(
            "menacing_carnivor",
            &[(Element::Physical, 2_000, 100)],
            Some((prey, reduction)),
            false,
        )?;
    }
    Ok(())
}

#[test]
fn spell_recoil_uses_equipped_physical_protection() -> Result<(), &'static str> {
    spell_recoil(
        "menacing_carnivor",
        &[(Element::Physical, 2_000, 100)],
        None,
        true,
    )
}

fn spell_recoil(
    creature: &str,
    cases: &[(Element, i64, i64)],
    prey: Option<(&str, u32)>,
    protection: bool,
) -> Result<(), &'static str> {
    for &(element, amount, percent) in cases {
        let key = format!("oteryn:creature.{creature}");
        let mut f = fixture_with_source_kind(0, false, false, Some(&key));
        let facts = crate::spell::cast::CharacterCastFacts {
            max_health: if creature == "menacing_carnivor" {
                4_000
            } else {
                40_000
            },
            ..FACTS
        };
        f.state = PlayerSpellState::new(facts, 0, 0).expect("actual player owner data");
        if protection {
            f.state.install_equipped_physical_protection(Some(
                crate::content::ReferenceRationalPercent {
                    numerator: 50,
                    denominator: 1,
                },
            ));
            f.state.restore_saved_vitals(30, facts.max_mana);
        }
        f.attributes.policy = MagnitudePolicy::BaselineTest;
        f.attributes.owner_revisions = Some((1, 1, Some(1)));
        let target = f.bindings[1].actor;
        f.runtime
            .set_test_creature_health(target, 1)
            .expect("one HP left");
        let mut plan = plan();
        let NativeCombatPlan::Combat(combat) = &mut plan else {
            panic!("expected a combat plan");
        };
        combat.element = element;
        combat.hits.truncate(1);
        combat.hits[0].side_percent = None;
        combat.hits[0].magnitude = amount;
        combat.block_armor = false;
        combat.resolve_critical_and_fatal_once = false;
        let mut magnitude = qualify(&f, &plan).expect("sealed magnitude owner");
        let time = SemanticTimeMicros::from_micros(100_000);
        let batch = OwnerCombatBatch {
            caster: f.caster,
            attacker: f.attributes.binding.character,
            current_lease_generation: 1,
            command: CommandRef::new(f.session, CommandId::new(80).expect("command")),
            occurrence: SpellOccurrenceBinding {
                id: "menacing-carnivor:reflection".into(),
                revisions: ["rules:1", "content:1", "world:1", "formula:1", "sim:1"]
                    .map(str::to_owned),
            },
            binding: b"menacing-carnivor:reflection".to_vec(),
            anchor: None,
            now_us: Some(time),
            now_ms: time.get() / 1_000,
            effects: Vec::new(),
            deferred: None,
        };
        let lowered = crate::spell::combat_batch::lower_native(
            &f.runtime,
            batch,
            1,
            &plan,
            &f.bindings,
            0,
            &mut |plan, hit, base| {
                magnitude.finish_with_damage_healing(plan, hit, base, &mut |low, _| low)
            },
        )
        .expect("source hit");
        let mut states = ChannelSpellStates::default();
        states
            .initialize(&f.runtime, f.caster, f.session, facts, (0, 0), time)
            .expect("player owner");
        if let Some((prey, _)) = prey {
            crate::gameplay_transport::actor_spell::tests::install_defense_prey(
                &mut states,
                &f.runtime,
                f.caster,
                f.session,
                &format!("oteryn:creature.{prey}"),
            );
        }
        assert!(states.replace_owned_player_state_test_fixture(
            &f.runtime,
            f.caster,
            f.session,
            f.state.clone()
        ));
        let preflight = stage_player_batch_with_magnitude(
            &f.runtime,
            &states,
            &lowered.batch,
            None,
            Some(&magnitude),
        )
        .expect("player hit preflight");
        let staged = f
            .runtime
            .stage_spell_batch(&lowered.batch)
            .expect("creature hit preflight");
        assert!(
            commit_owner_batch(&mut f.runtime, &mut states, staged, Some(preflight))
                .expect("combat owner commit")
                .applied
        );
        assert_eq!(
            f.runtime
                .companion_snapshot_including_dead(target)
                .expect("creature receipt")
                .health,
            0
        );
        let before = f.state.vitals();
        let after = states
            .read_owned_player_state_test_snapshot(&f.runtime, f.caster, f.session)
            .expect("player successor")
            .vitals();
        if percent == 0 {
            assert_eq!(after.health, before.health, "{creature} {element:?}");
        } else {
            let post_block = magnitude
                .damage_components()
                .next()
                .ok_or("qualified damage components")?
                .post_block()[0];
            let cap = before.max_health.div_ceil(100);
            let reflected = post_block * percent / 100;
            assert_eq!(reflected > i64::from(cap), amount > i64::from(cap));
            let capped =
                u32::try_from(reflected.min(i64::from(cap))).map_err(|_| "positive recoil")?;
            let kind = match element {
                Element::Physical => crate::player_lethal::PlayerHitKind::Physical,
                Element::Fire => crate::player_lethal::PlayerHitKind::Fire,
                Element::Earth => crate::player_lethal::PlayerHitKind::Earth,
                Element::Ice => crate::player_lethal::PlayerHitKind::Ice,
                _ => return Err("reflection element"),
            };
            let shielding = f
                .state
                .wheel_battle_instinct(&f.runtime, f.caster, time.get())
                .ok_or("player wheel snapshot")?
                .shielding;
            let blocked = f
                .state
                .after_player_block(capped, kind, shielding, time.get())
                .ok_or("blocked recoil")?;
            let reduction = prey.map_or(0, |(_, reduction)| reduction);
            let (_, expected) = crate::spell::actor_conditions::stage_preprocessed_player_hit(
                &f.state,
                if protection {
                    blocked - blocked / 2
                } else {
                    blocked - blocked * reduction / 100
                },
                time.get(),
            )
            .map_err(|_| "settled recoil")?;
            assert!(before.health - expected.health_after > 1);
            assert_eq!(
                after.health, expected.health_after,
                "{creature} {element:?} with {reduction}% Defense Prey"
            );
        }
        let replay = f
            .runtime
            .stage_spell_batch(&lowered.batch)
            .expect("combat replay");
        assert!(
            !commit_owner_batch(&mut f.runtime, &mut states, replay, None)
                .expect("replayed receipt")
                .applied
        );
        assert_eq!(
            states
                .read_owned_player_state_test_snapshot(&f.runtime, f.caster, f.session)
                .expect("unchanged player")
                .vitals(),
            after
        );
    }
    Ok(())
}

#[test]
fn attributed_periodic_recoil_uses_menacing_carnivor_post_block_damage()
-> Result<(), Box<dyn std::error::Error>> {
    periodic_recoil("oteryn:creature.menacing_carnivor", false)
}

#[test]
fn attributed_periodic_recoil_uses_buffed_malice_post_block_damage()
-> Result<(), Box<dyn std::error::Error>> {
    periodic_recoil("oteryn:creature.goshnar_s_malice", true)
}

fn periodic_recoil(creature: &str, malice: bool) -> Result<(), Box<dyn std::error::Error>> {
    use crate::foundation::{
        ApplicationFacts, ConditionDefinition, ConditionSourceKind, ConditionValues, DotElement,
    };
    use oteryn_gameplay_entities::carrier::soul_war::SoulWarCreatureChange;
    use oteryn_simulation_determinism::{DecisionOccurrenceId, GameplayDecisionRoot};

    let mut f = fixture_with_source_kind(0, malice, malice, Some(creature));
    f.runtime
        .bind_attacker_lease(
            f.caster,
            f.session,
            crate::foundation::CharacterLease::new(f.attributes.binding.character, 1)
                .map_err(|err| format!("{err:?}"))?,
        )
        .map_err(|err| format!("{err:?}"))?;
    let target = f.bindings[1].actor;
    let debug = |err| format!("{err:?}");
    if malice {
        let before = f.runtime.companion_snapshot(target).map_err(debug)?;
        f.runtime
            .change_soul_war_creature(
                &before,
                SoulWarCreatureChange::Buff {
                    defense: 0,
                    reflection: 10,
                    maximum_health: 0,
                    health: 0,
                },
            )
            .map_err(debug)?;
    }
    f.runtime
        .set_test_creature_health(target, 1)
        .map_err(debug)?;
    let before = f.runtime.companion_snapshot(target).map_err(debug)?;
    let mut next = before.state.clone();
    let dot = ConditionDefinition::new(
        "test.inflict_wound",
        1,
        ConditionValues::DamageOverTime {
            element: DotElement::Bleeding,
            total_min: 2_000,
            total_max: 2_000,
            per_tick: 2_000,
            interval_ms: 1_000,
            delayed: true,
        },
    )
    .ok_or("bleeding definition")?;
    next.conditions
        .apply(
            &dot,
            Some(f.caster),
            ConditionSourceKind::Player,
            &[],
            &ApplicationFacts {
                now: 0,
                base_speed: 100,
                mana_shield_capacity: 0,
                target_reentry_protected: false,
                source_reentry_protected: false,
                target_is_player: false,
                decision_root: &GameplayDecisionRoot::from_bytes([8; 32]),
                occurrence: DecisionOccurrenceId::from_bytes([3; 16]),
            },
        )
        .map_err(|err| format!("{err:?}"))?;
    f.runtime
        .compare_companion_state(&before, next)
        .map_err(debug)?;
    let facts = crate::spell::cast::CharacterCastFacts {
        max_health: 4_000,
        ..FACTS
    };
    let mut states = ChannelSpellStates::default();
    states
        .initialize(
            &f.runtime,
            f.caster,
            f.session,
            facts,
            (0, 0),
            SemanticTimeMicros::from_micros(0),
        )
        .ok_or("player owner")?;
    let time = SemanticTimeMicros::from_micros(1_000_000);
    let receipt = states
        .tick_source_creature_conditions(
            &mut f.runtime,
            target,
            Default::default(),
            crate::foundation::owner_timer::SemanticTimeMicros::from_micros(time.get()),
        )
        .map_err(debug)?;
    assert_eq!(receipt.health_after, 0);
    let state = states
        .read_owned_player_state_test_snapshot(&f.runtime, f.caster, f.session)
        .ok_or("player successor")?;
    assert_eq!(
        state.vitals().health,
        3_960,
        "{creature} capped periodic recoil"
    );
    Ok(())
}
