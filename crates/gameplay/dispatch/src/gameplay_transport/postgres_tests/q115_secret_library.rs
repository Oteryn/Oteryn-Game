//! Secret Library levers use the production World callbacks and native damage owner.
use super::fixture::{Harness, debug, id, run};
use super::{Dependencies, TestResult, prepare_current_session, reset};
use crate::foundation::{
    ChannelRuntimeV1, CommandId, CommandRef, ExactActorRef, MovementLocalPosition,
    OwnerDamageCommand,
};
use crate::gameplay_transport::connection::{
    AdmittedSession, FirstEntryOutcome, FreshAdmissionAuthority, UseCommand,
};
use crate::gameplay_transport::{ComposedFreshAdmission, encounter_phases};
use oteryn_gameplay_entities::content_adapters::NativeGameplayRuntimeExt;
use oteryn_gameplay_quests::quest::world_callbacks::Position;
use oteryn_protocol_oteryn::world_object::{UseDisposition, WorldObjectTarget};
use std::sync::Arc;

#[test]
fn secret_library_ghulosh_bookstand_holds_the_first_threshold_postgres() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    scenario("ghulosh", 75)
}

#[test]
fn secret_library_gorzindel_bookstand_requires_the_knowledge_postgres() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    scenario("gorzindel", 100)
}

fn scenario(name: &'static str, health_percent: i64) -> TestResult {
    super::kill_reward_e2e_fixtures::scenario_thread::run("secret_library_phases", move || {
        run(async move |admin| {
            reset();
            let h =
                Harness::create_with_admission_seed(admin, "secret_library_phases", false, false)
                    .await?;
            // Keep the independent native source registered for genuine peer bootstrap.
            let _source = super::house_transfer_fixtures::RecoverySource::start(&h).await?;
            let fresh = prepare_current_session(&h).await?;
            let callback = oteryn_gameplay_quests::quest::world_callbacks::load()?
                .into_iter()
                .find(|c| c.key == format!("oteryn:quest-callback/secret-library/{name}"))
                .ok_or("production Library callback")?;
            let trigger = callback.selector.position.ok_or("lever position")?;
            let encounter = callback.effects.encounter.as_ref().ok_or("room")?;
            let origin = encounter.players.first().ok_or("staging tile")?.from;
            let start_floor = u8::try_from(-origin.floor)?;
            let low = encounter.room_min;
            let high = encounter.room_max;
            let arena: Vec<_> = (low.x..=high.x)
                .flat_map(|x| {
                    (low.y..=high.y).map(move |y| Position {
                        x,
                        y,
                        floor: low.floor,
                    })
                })
                .collect();
            let world = super::quest_world_callbacks_fixtures::world_cells(
                &callback, trigger, callback.selector.appearance.ok_or("Library lever look")?,
                1, &[], &[oteryn_gameplay_encounters::bosses::phase_controller::secret_library::TOME_PORTAL],
                None, &arena,
            )?;
            let mut deps = Dependencies::new()?;
            let (controller, activated) =
                super::death_ml_loss_composed_fixtures::production_generation_with_pin(
                    deps.admitted.world_id,
                    "content-1",
                )?;
            let generation = controller.active().ok_or("active generation")?;
            let native = generation.native_gameplay().ok_or("native profiles")?;
            let cells = world
                .movement_cells(activated.qualified_room().movement_cells())
                .map_err(debug)?;
            let frame = world.frame_binding_digest(deps.admitted.world_id);
            let room = activated
                .qualified_room()
                .bundle_view(
                    cells.clone(),
                    frame,
                    world.map_revision_digest(),
                    crate::content::NativeEntryStart {
                        x: i32::from(origin.x),
                        y: i32::from(origin.y),
                        floor: -i16::from(origin.floor),
                    },
                )
                .ok_or("bundle room")?;
            let pin = crate::content::channel_content_pin::ChannelContentPin::from_activation(
                deps.admitted.world_id,
                1,
                generation.identity().server_artifact_digest(),
                generation.identity().client_artifact_digest(),
                frame,
                world.map_revision_digest(),
                (origin.x.into(), origin.y.into(), start_floor.into()),
            );
            let mut runtime = ChannelRuntimeV1::from_committed_assignment(
                deps.admitted.world_id,
                deps.admitted.channel_id,
                crate::foundation::NodeId::decode(&id(1)).map_err(debug)?,
                1,
                1,
                1,
                "runtime-scope-assignment:1",
                256,
                pin,
            )
            .map_err(debug)?;
            let reservation = runtime
                .reserve_fresh_session(deps.admitted.game_session_id)
                .map_err(debug)?;
            deps.actor = runtime.commit_fresh_session(reservation).map_err(debug)?;
            runtime
                .initialize_pinned_test_position(
                    deps.actor,
                    MovementLocalPosition {
                        x: i32::from(origin.x),
                        y: i32::from(origin.y),
                        floor: -i16::from(origin.floor),
                    },
                )
                .map_err(debug)?;
            native
                .install_companion_policies(&mut runtime)
                .map_err(debug)?;
            deps.runtime = tokio::sync::Mutex::new(runtime);
            let seal = h.recovery.seal_current().map_err(debug)?;
            let authority = h
                .root
                .open_character_authority(&seal)
                .await
                .map_err(debug)?;
            let mut owner = deps.owner(&h, &authority);
            owner.active_generation = Some(generation);
            owner.movement_cells = (&cells).into();
            owner.rooms = crate::gameplay_transport::SeamRooms::new(Some(&room), Some(&room));
            owner.quest_catalogue = Some(Arc::new(
                oteryn_gameplay_quests::quest::loader::load_embedded_quest_state("content-1")
                    .map_err(debug)?
                    .catalogue()
                    .clone(),
            ));
            let mut admitted = deps.admitted;
            admitted.runtime_actor = Some(deps.actor);
            admitted.first_entry = FirstEntryOutcome::Positioned;
            let fence = owner
                .current_quest_fence(admitted.game_session_id)
                .await
                .map_err(|()| "fence")?
                .ok_or("fence")?;
            admitted.item_fence = Some(fence.item_fence());
            sqlx::query("INSERT INTO game_control_scope_grants VALUES (session_user,encode($1,'hex')::uuid,encode($2,'hex')::uuid,4)")
            .bind(id(42).as_slice()).bind(id(43).as_slice()).execute(&h.pool).await?;
            sqlx::query("SELECT game_content_record_activation(encode($1,'hex')::uuid,encode($2,'hex')::uuid,1,NULL,$3,$4,$5)")
            .bind(id(42).as_slice()).bind(id(43).as_slice()).bind(generation.identity().server_artifact_digest().as_slice())
            .bind(generation.identity().client_artifact_digest().as_slice()).bind(frame.as_slice()).execute(&h.pool).await?;
            // Bind native progression at root revision one, before starter or build writes.
            // The generic historical seed carries incompatible policy/evidence revisions.
            Box::pin(
                super::srx3_activity_source_fixture::prepare_player_with_operation(
                    &h,
                    &owner,
                    &mut admitted,
                    250,
                    "monk",
                    fresh.operation(),
                ),
            )
            .await?;
            assert!(
                owner
                    .progression_binding(admitted.game_session_id)
                    .is_some()
            );
            h.root
                .grant_starter_items(
                    &authority,
                    &h.node,
                    &admitted.item_fence.ok_or("native starter fence")?,
                    &crate::gameplay_transport::item_ref_admission::NativeItemWeights(native),
                    &crate::durability::starter_grant::StarterTemplate {
                        definition: crate::durability::item_mint::TypedDefinitionRef {
                            family: "Item".into(),
                            production_key: "oteryn:item.tibia.i2854".into(),
                            revision_ref: "definition-r1".into(),
                        },
                        ..crate::durability::starter_grant::StarterTemplate::main()
                    },
                )
                .await
                .map_err(debug)?;

            owner.admit_quest_session(&admitted).await;
            super::qengine_outfit_stories_fixtures::seed_quest_prerequisites(
                &h,
                &owner,
                &admitted,
                &[(
                    "oteryn:quest-progress/quest/u11_80/the_secret_library/library/monument_open"
                        .into(),
                    1,
                )],
                0xc1,
            )
            .await?;
            owner
                .refresh_quest_session(admitted.game_session_id, false)
                .await;
            assert!(
                owner
                    .refresh_source_party_presence(deps.actor, admitted.game_session_id)
                    .await
            );

            let key =
                oteryn_world_bundle::bundle::placement_key(trigger.floor, trigger.x, trigger.y, 1)
                    .ok_or("bookstand key")?;
            let mut placement = world.base().digest().to_vec();
            placement.extend_from_slice(&key.to_be_bytes());
            assert_eq!(
                super::questpc8_authored_programmes_fixtures::use_target(
                    &mut owner,
                    &mut admitted,
                    1,
                    &WorldObjectTarget { placement, expected_revision: 0 },
                ).await?,
                UseDisposition::Committed
            );
            let paid: bool = sqlx::query_scalar(
                "SELECT EXISTS (
                    SELECT 1 FROM game_character_boss_cooldowns c
                    JOIN game_source_boss_admissions a USING (admission,boss_key)
                    WHERE c.character_id=encode($1,'hex')::uuid AND c.boss_key=$2
                      AND c.available_at > floor(extract(epoch FROM statement_timestamp())*1000)::bigint
                )",
            ).bind(fence.character_id.as_bytes().as_slice()).bind(format!("oteryn:boss.{name}"))
            .fetch_one(&h.pool).await?;
            assert!(paid, "wire admission charges each staged participant");
            let boss = &encounter.monsters.first().ok_or("room boss")?.creature;
            let mut runtime = owner.runtime.lock().await;
            let target: ExactActorRef = runtime
                .positioned_melee_census()
                .map_err(debug)?
                .into_iter()
                .find(|(actor, _, _)| {
                    runtime.matches_live_creature_identity(*actor, boss.as_bytes())
                })
                .ok_or("native room boss")?
                .0;
            let health = runtime.companion_snapshot(target).map_err(debug)?.health;
            let damage = runtime
                .borrow_exact_actor_commit()
                .commit_damage(
                    target,
                    OwnerDamageCommand {
                        target: boss.as_bytes(),
                        occurrence: b"library-phase",
                        binding: b"library-phase\0first-attempt",
                        damage: health,
                    },
                )
                .map_err(debug)?;
            assert_eq!(damage.health_after, (health * health_percent / 100).max(1));
            drop(runtime);
            match name {
                "ghulosh" => advance_ghulosh(&owner, &admitted, boss).await?,
                "gorzindel" => advance_gorzindel(&owner, &admitted, boss, encounter).await?,
                _ => return Err("unknown Library boss".into()),
            }
            assert_eq!(
                owner.drain_kill_rewards(admitted.game_session_id).await,
                crate::gameplay_transport::kill_reward::DrainOutcome::Drained
            );
            let credit: i64 = sqlx::query_scalar(
                "SELECT count(*) FROM game_character_quest_receipts WHERE transition_key=$1",
            )
            .bind(format!("oteryn:quest-transition/secret-library/{name}"))
            .fetch_one(&h.pool)
            .await?;
            assert_eq!(credit, 1);
            eprintln!("POSTGRES_CASE_COMPLETED q115_secret_library {name}");
            drop(owner);
            drop(authority);
            drop(seal);
            h.cleanup().await
        })
    })
}

fn live_actor(runtime: &ChannelRuntimeV1, creature: &str) -> TestResult<ExactActorRef> {
    runtime
        .positioned_melee_census()
        .map_err(debug)?
        .into_iter()
        .find(|(actor, _, _)| runtime.matches_live_creature_identity(*actor, creature.as_bytes()))
        .map(|(actor, _, _)| actor)
        .ok_or_else(|| format!("missing live {creature}").into())
}

async fn room_turn(owner: &ComposedFreshAdmission<'_, '_, '_>, now: u64) {
    let mut runtime = owner.runtime.lock().await;
    let states = owner.states.spell_states.lock().await;
    encounter_phases::tick(&mut runtime, &states, now);
}

async fn advance_ghulosh(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &AdmittedSession,
    boss: &str,
) -> TestResult {
    let now = owner.owner_now().get();
    defeat(owner, admitted, "oteryn:creature.the_book_of_death", 20).await?;
    for stage in 0..3 {
        room_turn(owner, now + stage * 100_000).await;
        {
            let mut runtime = owner.runtime.lock().await;
            let states = owner.states.spell_states.lock().await;
            let gaze = live_actor(&runtime, "oteryn:creature.ghulosh_deathgaze")?;
            let helper = live_actor(&runtime, "oteryn:creature.concentrated_death")?;
            let at = runtime
                .read_actor_position(helper)
                .map_err(debug)?
                .position();
            let hits = if stage == 2 { 3 } else { 1 };
            for hit in 0..hits {
                assert!(
                    states
                        .encounter_phases
                        .commit_library_deathgaze_beam(
                            &mut runtime,
                            gaze,
                            &format!("q115-library-beam/{stage}/{hit}"),
                            &[at],
                            1_200,
                            now + stage * 100_000 + hit,
                        )
                        .map_err(debug)?
                );
            }
        }
        room_turn(owner, now + stage * 100_000 + 10).await;
        if stage != 2 {
            let mut runtime = owner.runtime.lock().await;
            let target = live_actor(&runtime, boss)?;
            let health = runtime.companion_snapshot(target).map_err(debug)?.health;
            let occurrence = format!("library-gate/{stage}");
            let binding = format!("{occurrence}\0player-hit");
            let outcome = runtime
                .borrow_exact_actor_commit()
                .commit_damage(
                    target,
                    OwnerDamageCommand {
                        target: boss.as_bytes(),
                        occurrence: occurrence.as_bytes(),
                        binding: binding.as_bytes(),
                        damage: health,
                    },
                )
                .map_err(debug)?;
            assert!(outcome.health_after > 0 && outcome.health_after < health);
        }
    }
    defeat(owner, admitted, boss, 21).await
}

async fn advance_gorzindel(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &AdmittedSession,
    boss: &str,
    encounter: &oteryn_gameplay_quests::quest::world_callbacks::Encounter,
) -> TestResult {
    const TOME: &str = "oteryn:creature.stolen_tome_of_portals";
    let actor = admitted.runtime_actor.ok_or("Library participant")?;
    let session = admitted.game_session_id;
    let (origin, source) = {
        let runtime = owner.runtime.lock().await;
        let origin = runtime.read_actor_position(actor).map_err(debug)?;
        let tome = live_actor(&runtime, TOME)?;
        let source = runtime.read_actor_position(tome).map_err(debug)?.position();
        (origin, source)
    };
    defeat(owner, admitted, TOME, 20).await?;
    room_turn(owner, owner.owner_now().get()).await;
    let entered = {
        let map = owner.bundle_map().ok_or("Library map")?;
        let closed = crate::map::floor::BundleDoors(&map.facts);
        let mut runtime = owner.runtime.lock().await;
        let proof = crate::map::floor::prepare_quest_encounter_ejection(
            &runtime,
            &owner.movement_cells,
            actor,
            session,
            origin,
            source,
            &closed,
        )
        .map_err(debug)?;
        runtime.commit_source_step(proof).map_err(debug)?
    };
    let permit = owner.spell_lane_permit().await.ok_or("Library step lane")?;
    let side = owner
        .step_quest_callback(&permit, actor, session, origin, entered)
        .await;
    drop(permit);
    assert_ne!(side.position(), entered.position());
    room_turn(owner, owner.owner_now().get().saturating_add(10_000_000)).await;
    let center = owner
        .runtime
        .lock()
        .await
        .read_actor_position(actor)
        .map_err(debug)?
        .position();
    assert_ne!(
        center,
        side.position(),
        "independent side room timer returned the entrant"
    );
    for (i, knowledge) in encounter
        .monsters
        .iter()
        .filter(|monster| {
            monster
                .creature
                .starts_with("oteryn:creature.stolen_knowledge_of_")
        })
        .enumerate()
    {
        defeat(owner, admitted, &knowledge.creature, 21 + u64::try_from(i)?).await?;
    }
    let now = owner.owner_now().get().saturating_add(10_000_000);
    room_turn(owner, now).await;
    room_turn(owner, now + 1_000_000).await;
    defeat(owner, admitted, boss, 30).await
}

async fn defeat(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &AdmittedSession,
    creature: &str,
    command: u64,
) -> TestResult {
    let queue = owner.states.attack.lock().await.kills().clone();
    let mut runtime = owner.runtime.lock().await;
    let states = owner.states.spell_states.lock().await;
    let actor = admitted.runtime_actor.ok_or("Library actor")?;
    let session = admitted.game_session_id;
    let lease = runtime
        .bound_attacker_lease(actor, session)
        .map_err(debug)?;
    let target = live_actor(&runtime, creature)?;
    let health = runtime.companion_snapshot(target).map_err(debug)?.health;
    let now = owner.owner_now();
    let result = runtime
        .borrow_exact_actor_commit_at_us(now.get())
        .commit_damage_for_bound_attacker(
            target,
            actor,
            CommandRef::new(session, CommandId::new(command).map_err(debug)?),
            0,
            OwnerDamageCommand {
                target: creature.as_bytes(),
                occurrence: b"q115-library",
                binding: b"q115-library-kill",
                damage: health,
            },
        )
        .map_err(debug)?;
    assert_eq!(result.health_after, 0, "lethal hit on {creature}");
    crate::gameplay_transport::kill_reward::record_creature_kill(
        &mut runtime,
        crate::gameplay_transport::kill_reward::KillSink {
            prey: Some(&states),
            activity: &[],
            queue: &queue,
            rewards: owner.reward_table(),
            charms: None,
        },
        target,
        crate::combat::CapturedRewardPrincipal {
            character: lease.character_id(),
            lease_generation: lease.generation(),
            session,
            actor,
        },
        now.get() / 1000,
        Some(now),
    );
    Ok(())
}

async fn use_lever(
    owner: &crate::gameplay_transport::ComposedFreshAdmission<'_, '_, '_>,
    admitted: &crate::gameplay_transport::connection::AdmittedSession,
    placement: &[u8],
    revision: u64,
    command: u64,
) -> UseDisposition {
    let Some(actor) = admitted.runtime_actor else {
        return UseDisposition::Rejected;
    };
    owner
        .use_object(
            actor,
            UseCommand {
                game_session_id: admitted.game_session_id,
                command_id: command,
                item_fence: admitted.item_fence,
            },
            WorldObjectTarget {
                placement: placement.to_vec(),
                expected_revision: revision,
            },
        )
        .await
        .disposition
}
