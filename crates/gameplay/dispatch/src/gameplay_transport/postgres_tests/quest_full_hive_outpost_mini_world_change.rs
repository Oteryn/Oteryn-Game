//! Personal Outpost slice. Prepare Premium, high combat level and a local bundle
//! around the two native markers. Supply live workers in melee range one at a time.
//! The survey unlocks the Hive Outpost landmark on Rotem's map.
use super::engworldchg_journals_fixtures::{scene, step, use_marker, value};
use super::fixture::{Harness, debug, id};
use super::{Dependencies, TestResult, prepare_current_session, scenario_thread};
use crate::content::channel_content_pin::ChannelContentPin;
use crate::foundation::ChannelRuntimeV1;
use crate::gameplay_transport::connection::{FirstEntryOutcome, FreshAdmissionAuthority};
use oteryn_gameplay_entities::content_adapters::NativeGameplayRuntimeExt;
use oteryn_gameplay_quests::quest::{
    native_kills,
    world_callbacks::{self, Position},
};
use oteryn_protocol_oteryn::{
    attack::AttackIntentDisposition, world_object::UseDisposition, world_spatial::StepDirection,
    world_spatial_entities::EntityRef,
};
use std::time::{Duration, Instant};

#[test]
fn outpost_defence_and_survey() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    let start = Instant::now();
    let result = scenario_thread::run_async_with_stack(
        scenario_thread::LARGE_STACK_BYTES,
        async |admin| {
            let callbacks = world_callbacks::load()?;
            let find = |name| {
                callbacks
                    .iter()
                    .find(|c| {
                        c.key == format!("oteryn:quest-callback/worldchg-m31/hive_outpost/{name}")
                    })
                    .ok_or("outpost callback")
            };
            let entry_callback = find("outpost")?;
            let survey = find("survey")?;
            let landmark = callbacks
                .iter()
                .find(|c| c.key == "oteryn:quest-callback/cartography-101/hive-outpost")
                .ok_or("Hive Outpost landmark")?;
            assert_eq!(landmark.required_completed_quests, [survey.quest.as_str()]);
            let counter = native_kills::counter(
                "oteryn:quest-transition/native-kills/m31/hive_outpost/insectoid_worker",
            )
            .ok_or("worker counter")?;
            assert_eq!(counter.quest, entry_callback.quest);
            assert_eq!(counter.quest, survey.quest);
            let phase = &entry_callback
                .storage
                .iter()
                .find(|s| s.track.ends_with("/phase"))
                .ok_or("phase")?
                .track;
            let entry = entry_callback.selector.position.ok_or("entry")?;
            let world = scene(entry_callback, survey, None)?;
            let h =
                Harness::create_with_admission_seed(admin, "hive_outpost", false, false).await?;
            scenario_thread::with_fixture(h, async |h| {
                prepare_current_session(h).await?;
                let seal = h.recovery.seal_current().map_err(debug)?;
                let authority = h
                    .root
                    .open_character_authority(&seal)
                    .await
                    .map_err(debug)?;
                let mut deps = Dependencies::new()?;
                let (controller, activated) =
                    super::death_ml_loss_composed_fixtures::production_generation_with_pin(
                        deps.admitted.world_id,
                        "content-1",
                    )?;
                let generation = controller.active().ok_or("generation")?;
                let cells = world
                    .movement_cells(activated.qualified_room().movement_cells())
                    .map_err(debug)?;

                let origin = super::quest_world_callbacks_fixtures::local(Position {
                    x: entry.x + 1,
                    ..entry
                });
                let room = super::rust_lottery_fixtures::bundle_action_room(
                    activated.qualified_room(),
                    &world,
                    deps.admitted.world_id,
                    &cells,
                )?;
                let bundle_frame = room.frame_binding().digest();
                let pin = ChannelContentPin::from_activation(
                    deps.admitted.world_id,
                    1,
                    generation.identity().server_artifact_digest(),
                    generation.identity().client_artifact_digest(),
                    bundle_frame,
                    room.map_revision_digest(),
                    (origin.x, origin.y, origin.floor),
                );
                let mut runtime = ChannelRuntimeV1::from_committed_assignment(
                    deps.admitted.world_id,
                    deps.admitted.channel_id,
                    crate::foundation::NodeId::decode(&id(1)).map_err(debug)?,
                    1,
                    1,
                    1,
                    "runtime-scope-assignment:1",
                    64,
                    pin.clone(),
                )
                .map_err(debug)?;
                // This generic bundle view has no qualified native onDeath source room.
                runtime.use_classic_creature_deaths().map_err(debug)?;
                let reservation = runtime
                    .reserve_fresh_session(deps.admitted.game_session_id)
                    .map_err(debug)?;
                deps.actor = runtime.commit_fresh_session(reservation).map_err(debug)?;
                runtime
                    .initialize_pinned_test_position(deps.actor, origin)
                    .map_err(debug)?;
                deps.runtime = tokio::sync::Mutex::new(runtime);
                deps.combat_room = Some(room);
                let (consumer, clock, activation, _) =
                    crate::gameplay_transport::spell_premium_coordinator::purchase_fixture::current(
                        id(40),
                    );
                h.root
                    .latch_premium_activation(
                        &activation.activation_id,
                        activation.switch_over_us,
                        activation.switch_over_us + 60_000_000,
                    )
                    .await
                    .map_err(debug)?;
                let premium =
                crate::gameplay_transport::spell_premium_coordinator::SpellPremiumCoordinator::new(
                    consumer,
                    Some(clock),
                    Some(activation),
                    Some(h.root.clone()),
                );
                let mut owner = deps.owner(h, &authority);
                owner.premium_coordinator = Some(&premium);
                owner.admit_premium(id(40), deps.admitted.game_session_id);
                assert!(
                    owner
                        .session_premium_gate(deps.admitted.game_session_id)
                        .await
                        .premium_current()
                );
                owner.active_generation = Some(generation);
                owner.movement_cells = (&cells).into();
                let lowered =
                    oteryn_gameplay_quests::quest::loader::load_embedded_quest_state("content-1")
                        .map_err(debug)?;
                owner.quest_catalogue = Some(std::sync::Arc::new(lowered.catalogue().clone()));
                let mut admitted = deps.admitted;
                admitted.first_entry = FirstEntryOutcome::Positioned;
                let fence = owner
                    .current_quest_fence(admitted.game_session_id)
                    .await
                    .map_err(|()| "fence")?
                    .ok_or("fence")?;
                admitted.item_fence = Some(fence.item_fence());

                deps.bind_lease(fence.item_fence()).await?;
                super::e2e_mkt_rows::record_activation(h, &pin).await?;
                let fresh = super::fresh_fixture::fresh::Source::new(0)?.request()?;
                h.root
                    .initialize_admission_equipment(
                        &authority,
                        &h.node,
                        &fence.item_fence(),
                        generation.identity().server_artifact_digest(),
                        fresh.operation(),
                    )
                    .await
                    .map_err(debug)?;
                let native = generation.native_gameplay().ok_or("native")?;

                owner.admit_progression_session(&mut admitted).await;
                let actor = deps.actor;
                let session = admitted.game_session_id;
                {
                    let mut runtime = owner.runtime.lock().await;
                    native
                        .install_companion_policies(&mut runtime)
                        .map_err(debug)?;
                    let facts = crate::spell::cast::CharacterCastFacts {
                        vocation: crate::spell::Vocation::Monk,
                        level: 1_000_000,
                        ..crate::gameplay_transport::actor_spell::tests::FACTS
                    };
                    assert!(
                        owner
                            .states
                            .spell_states
                            .lock()
                            .await
                            .initialize(
                                &runtime,
                                actor,
                                session,
                                facts,
                                (3, 7_000_000),
                                owner.owner_now()
                            )
                            .is_some()
                    );
                }
                owner.admit_quest_session(&admitted).await;
                step(&owner, &mut admitted, 1, StepDirection::West).await?;
                assert_eq!(value(h, phase).await?, 1);
                assert_eq!(value(h, counter.gate).await?, 1);
                assert_eq!(value(h, counter.track).await?, 0);
                assert_eq!(
                    use_marker(&owner, &mut admitted, survey, 2).await?,
                    UseDisposition::Rejected
                );

                for kill in 1..=counter.maximum {
                    let (target, entity) = {
                        let mut runtime = owner.runtime.lock().await;
                        let target = runtime
                            .realize_native_qualification_spawn_for_source(
                                u16::try_from(kill)?,
                                pin.clone(),
                                counter.creature,
                                origin,
                            )
                            .map_err(debug)?
                            .actor;
                        let visible = runtime.visible_entities();
                        let row = visible
                            .creatures
                            .iter()
                            .find(|c| c.actor == target)
                            .ok_or("visible worker")?;
                        (
                            target,
                            EntityRef {
                                identity: target.placement_identity(),
                                generation: row.generation,
                            },
                        )
                    };
                    owner.refresh_quest_session(session, false).await;
                    assert!(owner.refresh_source_party_presence(actor, session).await);
                    assert_eq!(
                        owner
                            .attack_target(actor, session, 2 + u64::try_from(kill)?, Some(entity))
                            .await,
                        AttackIntentDisposition::Ok
                    );
                    for _ in 0..30 {
                        owner.clock_origin = owner
                            .clock_origin
                            .checked_sub(Duration::from_secs(3))
                            .ok_or("swing clock")?;
                        owner.refresh_attack_weapon(actor, session).await;
                        owner.drain_auto_attacks().await;
                        if owner
                            .runtime
                            .lock()
                            .await
                            .live_creature_health(target)
                            .is_none()
                        {
                            break;
                        }
                    }
                    assert!(
                        owner
                            .runtime
                            .lock()
                            .await
                            .live_creature_health(target)
                            .is_none()
                    );
                    super::creature_death_fixtures::drain_deaths(&owner, &admitted, &[]).await?;
                    assert_eq!(value(h, counter.track).await?, kill);
                }
                assert_eq!(value(h, phase).await?, 1);
                // Direct attack calls do not consume wire command IDs.
                let claim = admitted.continuity.next_command_id;
                assert_eq!(claim, 3);
                assert_eq!(
                    use_marker(&owner, &mut admitted, survey, claim).await?,
                    UseDisposition::Committed
                );
                assert_eq!(value(h, phase).await?, 4);
                assert_eq!(value(h, counter.gate).await?, 0);
                owner.clock_origin = owner
                    .clock_origin
                    .checked_sub(Duration::from_secs(3))
                    .ok_or("use clock")?;
                assert_eq!(
                    use_marker(&owner, &mut admitted, survey, claim + 1).await?,
                    UseDisposition::Rejected
                );
                let receipts: i64 = sqlx::query_scalar(
                    "SELECT count(*) FROM game_character_quest_receipts
 WHERE quest_key=$1 AND completes",
                )
                .bind(counter.quest)
                .fetch_one(&h.pool)
                .await?;
                assert_eq!(receipts, 1);
                let unlocked: bool = sqlx::query_scalar(
                    "SELECT completed_character_revision IS NOT NULL FROM game_character_quest_states
 WHERE character_id=encode($1,'hex')::uuid AND quest_key=$2",
                )
                .bind(fence.character_id.as_bytes().as_slice())
                .bind(&landmark.required_completed_quests[0])
                .fetch_one(&h.pool)
                .await?;
                assert!(unlocked);
                let loaded = h
                    .root
                    .read_character_quest_state(&authority, fence.character_id)
                    .await
                    .map_err(debug)?;
                assert_eq!(loaded.tracks().get(phase), Some(&4));
                assert_eq!(loaded.tracks().get(counter.track), Some(&counter.maximum));
                Ok(())
            })
            .await
        },
    );
    eprintln!(
        "POSTGRES_CASE_COMPLETED hive_outpost duration={:?} success={}",
        start.elapsed(),
        result.is_ok()
    );
    result
}
