use super::fixture::{Harness, debug, id, run};
use super::quest_world_callbacks_fixtures as world;
use super::{Dependencies, TestResult};
use crate::foundation::owner_timer::SemanticTimeMicros;
use crate::foundation::{ChannelContentPin, ExactActorRef};
use crate::gameplay_transport::connection::{
    AdmittedSession, ControllerBinding, FreshAdmissionAuthority, LogoutReply, UseCommand,
};
use crate::map::overlay::TilePos;
use oteryn_gameplay_entities::content_adapters::NativeGameplayRuntimeExt;
use oteryn_gameplay_quests::quest::loader;
use oteryn_protocol_oteryn::logout::LogoutResult;
use oteryn_protocol_oteryn::world_object::UseDisposition;
use oteryn_protocol_oteryn::world_spatial::{StepDirection, StepDisposition};

#[derive(Clone, Copy, Debug)]
enum Departure {
    Exit,
    Logout,
    Death,
}

#[test]
fn train5_cradle_exit_releases_live_boss_for_next_player() -> TestResult {
    let Ok(admin) = std::env::var("OTERYN_TEST_POSTGRES_ADMIN_URL") else {
        return Ok(());
    };
    scenario(admin, Departure::Exit)
}

#[test]
fn train5_cradle_logout_releases_live_boss_for_next_player() -> TestResult {
    let Ok(admin) = std::env::var("OTERYN_TEST_POSTGRES_ADMIN_URL") else {
        return Ok(());
    };
    scenario(admin, Departure::Logout)
}

#[test]
fn train5_cradle_death_releases_live_boss_for_next_player() -> TestResult {
    let Ok(admin) = std::env::var("OTERYN_TEST_POSTGRES_ADMIN_URL") else {
        return Ok(());
    };
    scenario(admin, Departure::Death)
}

fn scenario(admin: String, departure: Departure) -> TestResult {
    super::kill_reward_e2e_fixtures::scenario_thread::run("train5-cradle-departure", move || {
        run(async move |_| {
            let h = Harness::create_quest_reward(admin, "train5_cradle_departure", false).await?;
            let result = Box::pin(exercise(&h, departure)).await;
            let cleanup = h.cleanup().await;
            result?;
            cleanup
        })
    })
}

async fn exercise(h: &Harness, departure: Departure) -> TestResult {
    super::reset();
    let source = super::house_transfer_fixtures::RecoverySource::start(h).await?;
    let request = super::house_transfer_fixtures::prepare_owned_session_request(h).await?;
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let world_id = crate::foundation::WorldId::decode(&id(42)).map_err(debug)?;
    let (generation, activated) =
        super::death_ml_loss_composed_fixtures::production_generation_with_pin(
            world_id,
            "content-1",
        )?;
    let active = generation.active().ok_or("active generation")?;
    let native = active.native_gameplay().ok_or("native gameplay")?;
    super::tutorial_vitals_fixture::publish_native_activation(h, &activated).await?;
    super::tutorial_vitals_fixture::native_asset_revisions(h, active).await?;

    let battle = world::callback("cradle-of-monsters-battle-lever")?;
    let encounter = battle
        .effects
        .encounter
        .as_ref()
        .ok_or("battle encounter")?;
    let [stage, _, _, _, _] = encounter.players.as_slice() else {
        return Err("Cradle party staging pads".into());
    };
    let [boss, _, _, _, _, _] = encounter.monsters.as_slice() else {
        return Err("Cradle boss".into());
    };
    let trigger = battle.selector.position.ok_or("battle lever")?;
    let appearance = battle
        .selector
        .appearance
        .ok_or("battle lever appearance")?;
    let ordinal = u8::try_from(battle.selector.ordinal.ok_or("battle lever ordinal")?)?;
    let exit = world::callback("cradle-of-monsters-leave-arena")?;
    let portal = exit.selector.native.ok_or("arena exit portal")?;
    let landing = exit.teleport.ok_or("arena exit landing")?;
    let bundle = world::world_cells(
        &battle,
        trigger,
        appearance,
        ordinal,
        &[(portal.position, portal.appearance)],
        &[],
        Some((native, &[])),
        &[portal.position, landing],
    )?;
    let cells = bundle
        .movement_cells(activated.qualified_room().movement_cells())
        .map_err(debug)?;
    let start = world::local(stage.from);
    let pin = ChannelContentPin::from_activation(
        world_id,
        activated.activation_sequence(),
        active.identity().server_artifact_digest(),
        active.identity().client_artifact_digest(),
        activated.frame_binding().digest(),
        bundle.map_revision_digest(),
        (start.x, start.y, start.floor),
    );
    let deps = Dependencies::with_content_and_capacity(
        pin,
        activated.qualified_room().clone(),
        native.spell_book().clone(),
        32,
    )?;
    native
        .install_companion_policies(&mut *deps.runtime.lock().await)
        .map_err(debug)?;
    let mut owner = deps.owner(h, &authority);
    owner.evidence = &source.evidence;
    owner.active_generation = Some(active);
    owner.movement_cells = (&cells).into();
    let lowered = loader::load_embedded_quest_state("content-1").map_err(debug)?;
    owner.quest_catalogue = Some(std::sync::Arc::new(lowered.catalogue().clone()));

    let mut first = deps.admitted;
    use super::srx3_activity_source_fixture::prepare_player_with_operation;
    prepare_player_with_operation(
        h,
        &owner,
        &mut first,
        encounter.minimum_level,
        "knight",
        request.operation(),
    )
    .await?;
    owner.admit_quest_session(&first).await;
    assert!(
        owner
            .refresh_source_party_presence(deps.actor, first.game_session_id)
            .await
    );

    let lever = TilePos {
        x: trigger.x,
        y: trigger.y,
        floor: trigger.floor,
    };
    eprintln!("POSTGRES_DATABASE_READY train5_cradle_departure departure={departure:?}");
    assert_eq!(
        pull(&owner, first, lever, ordinal).await?,
        UseDisposition::Committed
    );
    let entry = world::local(stage.to);
    assert_eq!(position(&owner, deps.actor).await?, entry);
    let spawned = |runtime: &crate::foundation::ChannelRuntimeV1| {
        runtime.positioned_melee_census().map(|actors| {
            actors.into_iter().find_map(|(actor, _, _)| {
                runtime
                    .matches_live_creature_identity(actor, boss.creature.as_bytes())
                    .then_some(actor)
            })
        })
    };
    let original = spawned(&*owner.runtime.lock().await)
        .map_err(debug)?
        .ok_or("live first boss")?;

    let retired_on_tick = match departure {
        Departure::Exit => {
            assert_eq!(portal.position.y, stage.to.y);
            for _ in portal.position.x..stage.to.x {
                owner.clock_origin = owner
                    .clock_origin
                    .checked_sub(std::time::Duration::from_secs(2))
                    .ok_or("clock")?;
                let (step, _) = owner
                    .paced_step(deps.actor, first.game_session_id, StepDirection::West)
                    .await;
                assert_eq!(step.disposition, StepDisposition::Moved);
            }
            assert_eq!(position(&owner, deps.actor).await?, world::local(landing));
            None
        }
        Departure::Logout => {
            owner.drain_quest_encounter_deadlines().await;
            assert!(owner.runtime.lock().await.contains_live_creature(original));
            assert_eq!(
                owner.logout_session(first).await,
                LogoutReply::Result(LogoutResult::Accepted)
            );
            owner.drain_quest_encounter_deadlines().await;
            Some(!owner.runtime.lock().await.contains_live_creature(original))
        }
        Departure::Death => {
            {
                let runtime = owner.runtime.lock().await;
                let mut states = owner.states.spell_states.lock().await;
                let hit = states
                    .apply_creature_damage_native(
                        &runtime,
                        deps.actor,
                        first.game_session_id,
                        100_000,
                        SemanticTimeMicros::from_micros(owner.owner_now().get()),
                    )
                    .ok_or("lethal hit inside Cradle")?;
                assert_eq!(hit.damage.health_after, 0);
                assert!(states.is_dead(deps.actor));
                assert!(runtime.contains_live_creature(original));
            }
            owner.drain_quest_encounter_deadlines().await;
            assert_eq!(position(&owner, deps.actor).await?, entry);
            Some(!owner.runtime.lock().await.contains_live_creature(original))
        }
    };

    let now = sqlx::query_scalar("SELECT floor(extract(epoch FROM clock_timestamp()))::bigint")
        .fetch_one(&h.pool)
        .await?;
    use crate::world_party_runtime_postgres_cases::{
        FreshPlayerOwners, committed_fresh_player_from_source_owned,
    };
    let (current, operation) = committed_fresh_player_from_source_owned(
        &FreshPlayerOwners {
            root: h.root.clone(),
            node: h.node.clone(),
            recovery: &h.recovery,
        },
        60,
        63,
        171,
        now,
        Some("platform-test"),
    )
    .await?;
    let session = current.current_game_session_id();
    let actor = {
        let mut runtime = owner.runtime.lock().await;
        let reservation = runtime.reserve_fresh_session(session).map_err(debug)?;
        runtime.commit_fresh_session(reservation).map_err(debug)?
    };
    let mut second = AdmittedSession {
        game_session_id: session,
        runtime_actor: Some(actor),
        controller: Some(ControllerBinding {
            transport: current
                .current_transport()
                .ok_or("second player transport")?,
            account_id: id(63),
        }),
        ..deps.admitted
    };
    prepare_player_with_operation(
        h,
        &owner,
        &mut second,
        encounter.minimum_level,
        "knight",
        &operation,
    )
    .await?;
    owner.admit_quest_session(&second).await;
    assert!(
        owner
            .refresh_source_party_presence(actor, second.game_session_id)
            .await
    );
    assert_eq!(
        pull(&owner, second, lever, ordinal).await?,
        UseDisposition::Committed
    );
    assert_eq!(position(&owner, actor).await?, entry);
    let runtime = owner.runtime.lock().await;
    assert!(!runtime.contains_live_creature(original));
    assert_ne!(
        spawned(&runtime)
            .map_err(debug)?
            .ok_or("live second boss")?,
        original
    );
    if let Some(retired_on_tick) = retired_on_tick {
        assert!(
            retired_on_tick,
            "{departure:?} is also cleaned up by the encounter tick"
        );
    }
    Ok(())
}

async fn pull(
    owner: &super::ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
    lever: TilePos,
    ordinal: u8,
) -> TestResult<UseDisposition> {
    let target =
        super::questpc8_authored_programmes_fixtures::object_target(owner, lever, ordinal)?;
    let map = owner.bundle_map().ok_or("arena bundle map")?;
    Ok(owner
        .use_quest_callback(
            admitted.runtime_actor.ok_or("arena player")?,
            UseCommand {
                game_session_id: admitted.game_session_id,
                command_id: 1,
                item_fence: admitted.item_fence,
            },
            map,
            &target,
        )
        .await
        .ok_or("battle lever dispatch")?
        .disposition)
}

async fn position(
    owner: &super::ComposedFreshAdmission<'_, '_, '_>,
    actor: ExactActorRef,
) -> TestResult<crate::foundation::MovementLocalPosition> {
    Ok(owner
        .runtime
        .lock()
        .await
        .read_actor_position(actor)
        .map_err(debug)?
        .position())
}
