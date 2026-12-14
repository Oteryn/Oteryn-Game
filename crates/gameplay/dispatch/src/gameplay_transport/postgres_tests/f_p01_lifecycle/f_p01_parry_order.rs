use super::{
    Dependencies, TestResult,
    fixture::{debug, id},
    kill_reward_e2e_fixtures::scenario_thread,
};
use crate::foundation::{CharacterId, CharacterLease, MovementLocalPosition};
use crate::gameplay_transport::{
    actor_spell::{ChannelSpellStates, tests::FACTS},
    attack::{ChannelAttackStates, charm_combat::source_vitals::CharmSourceVitals},
};
use crate::player_lethal::{PlayerHitKind, PlayerLethalVitals};
use oteryn_gameplay_progression::charm_effects::{CharmCategory, CharmHook};
use oteryn_simulation_determinism::{
    DecisionOccurrenceId, GameplayDecisionRoot, SemanticTimeMicros, deterministic_decision_u64,
};

#[test]
fn p01_parry_uses_pre_mitigation_damage_after_the_hit_gate_and_replays_once() -> TestResult {
    scenario_thread::run("p01-parry-order", scenario)
}

fn scenario() -> TestResult {
    let dependencies = Dependencies::new()?;
    let mut runtime = dependencies.runtime.into_inner();
    let session = dependencies.admitted.game_session_id;
    let target = dependencies.actor;
    let at = MovementLocalPosition {
        x: 100,
        y: 100,
        floor: 7,
    };
    runtime
        .initialize_source_pinned_lab_player_position(target, session, at)
        .map_err(debug)?;
    runtime
        .bind_attacker_lease(
            target,
            session,
            CharacterLease::new(CharacterId::decode(&id(41)).map_err(debug)?, 1).map_err(debug)?,
        )
        .map_err(debug)?;

    let key = "oteryn:creature.1st_mate_ratticus";
    let source = runtime
        .admit_source_pinned_lab_creature(MovementLocalPosition { x: at.x + 1, ..at }, key, 200_000)
        .map_err(debug)?;
    let digest = runtime.content_pin().server_artifact_digest();
    let policies = crate::content::native_gameplay::callback_source_native_test_policies(
        include_bytes!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../../content/creatures/definitions/spell-native-profiles.json"
        )),
        include_bytes!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../../content/presentations/definitions/spell-native-profiles.json"
        )),
        digest,
    )
    .map_err(debug)?;
    runtime
        .install_companion_policies(policies)
        .map_err(debug)?;
    runtime
        .install_creature_policy(source, key)
        .map_err(debug)?;
    assert_eq!(
        runtime
            .companion_snapshot(source)
            .map_err(debug)?
            .state
            .policy
            .armor,
        Some(65)
    );

    let now = SemanticTimeMicros::from_micros(2_000_000);
    let mut states = ChannelSpellStates::default();
    states
        .initialize(&runtime, target, session, FACTS, (0, 0), now)
        .ok_or("initialize player vitals")?;
    let now = crate::foundation::owner_timer::SemanticTimeMicros::from_micros(now.get());
    let character = crate::domain::CharacterId::from_bytes(id(41)).map_err(debug)?;
    let parry = crate::domain::charm::CharmKey::new("oteryn:charm.parry").map_err(debug)?;
    let assignment = crate::durability::charm_state::CharacterCharmState {
        unlocks: [(
            parry.clone(),
            crate::domain::charm::CharmStage::new(1).map_err(debug)?,
        )]
        .into(),
        assignments: [(
            parry,
            crate::domain::charm::BestiaryRaceKey::new(key).map_err(debug)?,
        )]
        .into(),
    };
    assert!(states.install_charm_state(
        &runtime,
        target,
        session,
        crate::durability::charm_state::CombatCharmState::new(character, assignment),
    ));
    let root = GameplayDecisionRoot::from_bytes(digest);
    let draw_index =
        CharmHook::IncomingCreatureHit.draw_ordinal() * 2 + CharmCategory::Major.draw_ordinal();
    let mut triggered = None;
    // TibiaWiki Parry: grade 1 reflects the attack's damage with a 5% proc chance.
    for sample in 0_u128..1_000 {
        let occurrence = DecisionOccurrenceId::from_bytes(sample.to_be_bytes());
        let draw =
            deterministic_decision_u64(&root, occurrence, "oteryn.charm.trigger.v1", draw_index)
                .map_err(debug)?;
        if (u128::from(draw) * 10_000) >> 64 < 500 {
            triggered = Some(occurrence);
            break;
        }
    }
    let occurrence = triggered.ok_or("deterministic Parry trigger")?;
    // TibiaWiki Armor: armor 65 takes off 32 through 63. Parry applies the
    // attacker's own armor to the original 100 damage, before the target's reduction to 23.
    let armor_draw =
        deterministic_decision_u64(&root, occurrence, "charm.parry-armor", 0).map_err(debug)?;
    let expected_source_health = 200_000 - (100 - (32 + i64::try_from(armor_draw % 32)?));

    let mut attack = ChannelAttackStates::default();
    let mut vitals = CharmSourceVitals {
        states: &mut states,
        attack: &mut attack,
        catalogue: &dependencies.charms,
        root,
    };
    let before = vitals
        .states
        .get(&runtime, target, session)
        .ok_or("player vitals")?
        .vitals();
    let blocked = vitals.apply_source_incoming_hit(
        &mut runtime,
        source,
        target,
        session,
        0,
        100,
        Some(occurrence),
        PlayerHitKind::Physical,
        "p01:blocked",
        now,
        None,
        None,
    );
    assert_eq!(blocked, None);
    assert_eq!(
        vitals
            .states
            .get(&runtime, target, session)
            .ok_or("player vitals after blocked hit")?
            .vitals(),
        before
    );
    assert_eq!(
        runtime.companion_snapshot(source).map_err(debug)?.health,
        200_000
    );

    let hit = vitals
        .apply_source_incoming_hit(
            &mut runtime,
            source,
            target,
            session,
            23,
            100,
            Some(occurrence),
            PlayerHitKind::Physical,
            "p01:landed",
            now,
            None,
            None,
        )
        .ok_or("landed source hit")?;
    assert_eq!((hit.applied, hit.health_after), (23, before.health - 23));
    assert_eq!(
        runtime.companion_snapshot(source).map_err(debug)?.health,
        expected_source_health
    );

    let replay = vitals
        .apply_source_incoming_hit(
            &mut runtime,
            source,
            target,
            session,
            23,
            100,
            Some(occurrence),
            PlayerHitKind::Physical,
            "p01:landed",
            now,
            None,
            None,
        )
        .ok_or("replayed source hit")?;
    assert_eq!(replay, hit);
    assert_eq!(
        runtime.companion_snapshot(source).map_err(debug)?.health,
        expected_source_health
    );
    assert_eq!(
        vitals
            .states
            .get(&runtime, target, session)
            .ok_or("player vitals after replay")?
            .vitals()
            .health,
        before.health - 23
    );
    Ok(())
}
