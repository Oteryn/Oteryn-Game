//! Secret Library levers use the production World callbacks and native damage owner.
use super::fixture::{Harness, debug, id, run};
use super::{Dependencies, TestResult, prepare_current_session, reset};
use crate::foundation::{
    ChannelRuntimeV1, ExactActorRef, MovementLocalPosition, OwnerDamageCommand,
};
use crate::gameplay_transport::connection::FirstEntryOutcome;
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
            let world = super::quest_world_callbacks_fixtures::world_with_cells(
                &callback, trigger, &arena,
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
            drop(owner);
            drop(authority);
            drop(seal);
            h.cleanup().await
        })
    })
}
