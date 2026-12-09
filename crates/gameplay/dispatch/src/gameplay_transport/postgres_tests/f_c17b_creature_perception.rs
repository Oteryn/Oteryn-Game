use super::appearance_change_postgres_fixtures::observer_visibility_tests as observer;
use super::death_ml_loss_composed_fixtures::production_generation_with_source;
use super::fixture::{Harness, debug, id, run};
use super::srx3_native_source_cast_fixtures::{NativeOwnerClock, settle_monster_melee_at};
use super::{Dependencies, TestResult, prepare_current_session};
use crate::foundation::{
    ChannelContentPin, CharacterId, CharacterLease, ExactActorRef, GameSessionId,
    MovementLocalPosition, WorldId,
};
use crate::gameplay_transport::ComposedFreshAdmission;
use oteryn_gameplay_domain::domain::condition::ConditionValues;
use oteryn_gameplay_foundation::foundation::condition::{ApplicationFacts, ConditionDefinition};
use oteryn_simulation_determinism::{DecisionOccurrenceId, GameplayDecisionRoot};

#[test]
fn elf_scout_keeps_invisible_target_and_rat_reacquires_at_expiry() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| run(scenario).map_err(|error| error.to_string()))?
        .join()
        .map_err(|_| "creature perception thread panicked")?
        .map_err(Into::into)
}

async fn scenario(admin: String) -> TestResult {
    let h = Harness::create_with_admission_seed(admin, "f_c17b_perception", true, false).await?;
    prepare_current_session(&h).await?;
    h.seed_pvp_target().await?;
    observer::admit(&h).await?;
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let world = WorldId::decode(&id(42)).map_err(debug)?;
    let (controller, pin) = production_generation_with_source(
        world,
        "content-1",
        Some(include_bytes!(
            "../../../../../../tools/content-schema/native-gameplay/canary-thalom-world.json"
        )),
    )?;
    let generation = controller.active().ok_or("active generation")?;
    let native = generation.native_gameplay().ok_or("native gameplay")?;
    let room = pin.qualified_room();
    let content = ChannelContentPin::from_activation(
        world,
        1,
        pin.identity().server_artifact_digest(),
        pin.identity().client_artifact_digest(),
        pin.frame_binding().digest(),
        room.map_revision_digest(),
        (2, 11, -7),
    );
    let mut deps = Dependencies::with_content_and_capacity(
        content.clone(),
        room.clone(),
        native.spell_book().clone(),
        4,
    )?;
    deps.combat_room = Some(room.clone());
    let mut owner = deps.owner(&h, &authority);
    owner.active_generation = Some(generation);
    let caster = deps.actor;
    let session = deps.admitted.game_session_id;
    let (rat, scout) = {
        let mut runtime = owner.runtime.lock().await;
        runtime
            .initialize_first_entry_position(caster)
            .map_err(debug)?;
        runtime
            .bind_attacker_lease(
                caster,
                session,
                CharacterLease::new(CharacterId::decode(&id(41)).map_err(debug)?, 2)
                    .map_err(debug)?,
            )
            .map_err(debug)?;
        runtime
            .install_companion_policies(native.policies().clone())
            .map_err(debug)?;
        // The Rat cannot see invisible players and the Elf Scout can.
        // https://tibia.fandom.com/wiki/Rat and https://tibia.fandom.com/wiki/Elf_Scout
        let rat = runtime
            .realize_native_qualification_spawn_for_source(
                100,
                content.clone(),
                "oteryn:creature.rat",
                MovementLocalPosition {
                    x: -2,
                    y: 11,
                    floor: -7,
                },
            )
            .map_err(debug)?;
        let scout = runtime
            .realize_native_qualification_spawn_for_source(
                101,
                content,
                "oteryn:creature.elf_scout",
                MovementLocalPosition {
                    x: -2,
                    y: 12,
                    floor: -7,
                },
            )
            .map_err(debug)?;
        (rat.actor, scout.actor)
    };
    sqlx::query("INSERT INTO game_character_equipment_state(character_id,revision) VALUES(encode($1,'hex')::uuid,1)")
        .bind(id(41).as_slice()).execute(&h.pool).await?;
    sqlx::query("INSERT INTO game_control_scope_grants VALUES(session_user,encode($1,'hex')::uuid,encode($2,'hex')::uuid,4)")
        .bind(id(42).as_slice()).bind(id(43).as_slice()).execute(&h.pool).await?;
    sqlx::query("SELECT game_content_record_activation(encode($1,'hex')::uuid,encode($2,'hex')::uuid,1,NULL,$3,$4,$5)")
        .bind(id(42).as_slice()).bind(id(43).as_slice())
        .bind(pin.identity().server_artifact_digest().as_slice())
        .bind(pin.identity().client_artifact_digest().as_slice())
        .bind(pin.frame_binding().digest().as_slice()).execute(&h.pool).await?;
    let clock = NativeOwnerClock::new(&owner);
    let start = 10_000_000;
    clock.set(start - 1_000_000);
    deps.initialize(&owner).await;
    settle_monster_melee_at(&owner, start - 1_000_000).await?;
    assert_targets(&owner, rat, scout, Some(caster), caster).await?;

    // Crystal 201189f8, data/scripts/spells/support/invisible.lua:5-7.
    let definition = ConditionDefinition::new(
        "fixture:source.invisibility",
        1,
        ConditionValues::Invisible {
            duration_ms: 200_000,
        },
    )
    .ok_or("invisibility definition")?;
    clock.set(start);
    {
        let mut runtime = owner.runtime.lock().await;
        let mut states = owner.states.spell_states.lock().await;
        let stamp = runtime.issue_owner_work().map_err(debug)?;
        let base_speed = states
            .get(&runtime, caster, session)
            .ok_or("caster")?
            .owned_base_speed();
        assert!(states.install_owned_player_self_use_test_condition(
            &runtime,
            runtime.owner_fence().map_err(debug)?,
            stamp,
            caster,
            session,
            &definition,
            &ApplicationFacts {
                now: start,
                base_speed: u16::try_from(base_speed)?,
                mana_shield_capacity: 0,
                target_reentry_protected: false,
                source_reentry_protected: false,
                target_is_player: true,
                decision_root: &GameplayDecisionRoot::from_bytes(native.source_digest()),
                occurrence: DecisionOccurrenceId::from_bytes(caster.placement_identity()),
            },
        ));
    }
    // Let one scheduled think settle while hidden and the next relevant think
    // at the original expiry see the player again.
    settle_monster_melee_at(&owner, start + 1_000_000).await?;
    assert_targets(&owner, rat, scout, None, caster).await?;
    // Introduce a second eligible player before the expiry think. Rat's
    // reference target strategy ranks the closer eligible player first.
    let peer = observer::initialize(&deps, &owner).await?;
    let peer_session = GameSessionId::decode(&id(110)).map_err(debug)?;
    {
        let mut runtime = owner.runtime.lock().await;
        let before = runtime.read_actor_position(peer).map_err(debug)?;
        let position = before.position();
        runtime
            .borrow_movement_position()
            .commit_cardinal(
                before,
                MovementLocalPosition {
                    x: position.x + 1,
                    ..position
                },
            )
            .map_err(debug)?;
        let rat_position = runtime.read_actor_position(rat).map_err(debug)?.position();
        let distance = |target: MovementLocalPosition| {
            target
                .x
                .abs_diff(rat_position.x)
                .max(target.y.abs_diff(rat_position.y))
        };
        let caster_position = runtime
            .read_actor_position(caster)
            .map_err(debug)?
            .position();
        let peer_position = runtime.read_actor_position(peer).map_err(debug)?.position();
        assert_eq!(peer_position.floor, caster_position.floor);
        assert!(distance(caster_position) < distance(peer_position));
        assert_eq!(
            owner.states.attack.lock().await.creature_target_protection(
                &runtime,
                peer,
                peer_session,
                owner.owner_now(),
            ),
            Some(false)
        );
    }
    settle_monster_melee_at(&owner, start + 200_000_000).await?;
    assert_targets(&owner, rat, scout, Some(caster), caster).await?;

    drop(clock);
    drop(owner);
    drop(authority);
    drop(seal);
    h.cleanup().await?;
    eprintln!(
        "POSTGRES_CASE_COMPLETED elf_scout_keeps_invisible_target_and_rat_reacquires_at_expiry"
    );
    Ok(())
}

async fn assert_targets(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    rat: ExactActorRef,
    scout: ExactActorRef,
    rat_target: Option<ExactActorRef>,
    caster: ExactActorRef,
) -> TestResult {
    let states = owner.states.spell_states.lock().await;
    let ai = &states.monster_melee.creature_ai;
    assert_eq!(ai.state(rat).ok_or("rat AI")?.target(), rat_target);
    assert_eq!(
        ai.state(scout).ok_or("elf scout AI")?.target(),
        Some(caster)
    );
    Ok(())
}
