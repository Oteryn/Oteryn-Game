use super::*;
use crate::foundation::{CommandId, CommandRef};
use crate::gameplay_transport::actor_spell::{
    ChannelSpellStates, commit_owner_batch, stage_player_batch_with_magnitude,
};
use crate::spell::combat_batch::{OwnerCombatBatch, SpellOccurrenceBinding};
use oteryn_simulation_determinism::SemanticTimeMicros;

#[test]
fn menacing_carnivor_reflects_only_physical_hits_before_overkill_clamping() {
    for (element, amount) in [
        (Element::Physical, 12),
        (Element::Physical, 2_000),
        (Element::Energy, 2_000),
    ] {
        let mut f =
            fixture_with_source_kind(0, false, false, Some("oteryn:creature.menacing_carnivor"));
        let facts = crate::spell::cast::CharacterCastFacts {
            max_health: 4_000,
            ..FACTS
        };
        f.state = PlayerSpellState::new(facts, 0, 0).expect("actual player owner data");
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
        if element == Element::Physical {
            let post_block = magnitude
                .damage_components()
                .next()
                .expect("qualified damage components")
                .post_block()[0];
            let cap = before.max_health.div_ceil(100);
            assert_eq!(post_block > i64::from(cap), amount > i64::from(cap));
            let (_, expected) = crate::spell::actor_conditions::stage_typed_hit_in_world(
                &f.runtime,
                f.caster,
                &f.state,
                u32::try_from(post_block.min(i64::from(cap))).expect("positive reflected damage"),
                crate::player_lethal::PlayerHitKind::Physical,
                time.get(),
            )
            .expect("capped physical hit through player defenses");
            assert!(before.health - expected.health_after > 1);
            assert_eq!(after.health, expected.health_after, "physical reflection");
        } else {
            assert_eq!(
                after.health, before.health,
                "energy damage does not reflect"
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
}
