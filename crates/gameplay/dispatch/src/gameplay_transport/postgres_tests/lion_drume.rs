//! The authored USE, opposing forces, native kill queue and Character writer.
use super::encounter_command_fixtures::{kill, tick, use_lever};
use super::fixture::{Harness, debug, id, run};
use super::{Dependencies, TestResult, prepare_current_session, reset};
use crate::foundation::{ChannelRuntimeV1, ExactActorRef, MovementLocalPosition};
use crate::gameplay_transport::connection::FirstEntryOutcome;
use oteryn_gameplay_entities::content_adapters::NativeGameplayRuntimeExt;
use oteryn_gameplay_quests::quest::{hero_of_bounac as lion, world_callbacks};
use oteryn_protocol_oteryn::world_object::UseDisposition;
use std::sync::Arc;

#[test]
fn lion_drume_staged_lever_and_terminal_credit_postgres() -> TestResult {
    scenario(true)
}

#[test]
fn lion_defenders_exhausted_ejects_without_drume_credit_postgres() -> TestResult {
    scenario(false)
}

fn scenario(victory: bool) -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run("lion-drume", move || {
        run(async |admin| {
            reset();
            let h = Harness::create_with_admission_seed(admin, "lion_drume", false, false).await?;
            let fresh = prepare_current_session(&h).await?;
            let callback = world_callbacks::load()?.into_iter()
                .find(|c| c.key == "oteryn:quest-callback/lion-drume-entry")
                .ok_or("Drume callback")?;
            let source = callback.selector.native.as_ref().ok_or("Drume selector")?;
            let encounter = callback.effects.encounter.as_ref().ok_or("Drume encounter")?;
            let skirmish = encounter.skirmish.as_ref().ok_or("Drume skirmish")?;
            let from = encounter.players.first().ok_or("first station")?.from;
            let start = crate::content::NativeEntryStart {
                x: i32::from(from.x), y: i32::from(from.y), floor: -i16::from(from.floor),
            };
            let cells = encounter.players.iter().flat_map(|p| [p.from, p.to])
                .chain(encounter.monsters.iter().map(|m| m.position))
                .chain([skirmish.exit, skirmish.boss.position, skirmish.escort.position])
                .collect::<Vec<_>>();
            let world = super::quest_world_callbacks_fixtures::world_with_cells(
                &callback, source.position, &cells,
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
                        x: start.x,
                        y: start.y,
                        floor: start.floor,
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
                (start.x, start.y, start.floor),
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
                        x: start.x,
                        y: start.y,
                        floor: start.floor,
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
                    50,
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
            assert!(
                owner
                    .refresh_source_party_presence(deps.actor, admitted.game_session_id)
                    .await
            );
            assert!(
                owner
                    .states
                    .quest_sessions
                    .lock()
                    .map_err(|_| "quest sessions")?
                    .get(&admitted.game_session_id)
                    .and_then(|s| s.copy.as_ref())
                    .and_then(|copy| copy.character_revision())
                    .is_some(),
                "admitted quest snapshot"
            );
            let key = oteryn_world_bundle::bundle::placement_key(
                source.position.floor, source.position.x, source.position.y, source.ordinal,
            ).ok_or("lever key")?;
            let mut placement = world.base().digest().to_vec();
            placement.extend_from_slice(&key.to_be_bytes());
            assert_eq!(use_lever(&owner, &admitted, &placement, 0, 1).await, UseDisposition::Rejected);

            super::qengine_outfit_stories_fixtures::seed_quest_prerequisites(
                &h, &owner, &admitted, &[(lion::MISSION.into(), 4)], 0xc1,
            ).await?;
            owner.refresh_quest_session(admitted.game_session_id, false).await;
            owner.clock_origin -= std::time::Duration::from_secs(1);
            assert_eq!(use_lever(&owner, &admitted, &placement, 0, 3).await, UseDisposition::Committed);
            let admitted_at = owner.owner_now().get();
            let cooldowns: i64 = sqlx::query_scalar(
                "SELECT count(*) FROM game_character_boss_cooldowns WHERE boss_key='oteryn:boss.drume'"
            ).fetch_one(&h.pool).await?;
            assert_eq!(cooldowns, 1);

            let roster = actors(&owner).await?;
            assert_eq!(roster.len(), encounter.monsters.len());
            assert!(!roster.iter().any(|(_, key)| key == &skirmish.boss.creature));
            let side = if victory {
                &encounter.monsters[skirmish.defenders..]
            } else {
                &encounter.monsters[..skirmish.defenders]
            };
            let mut command = 10;
            for (actor, key) in roster.iter().filter(|(_, key)| side.iter().any(|m| m.creature == *key)) {
                kill(&owner, &admitted, *actor, key, command).await?;
                command += 1;
            }
            tick(&owner, admitted_at + 1).await?;
            let current = actors(&owner).await?;
            if victory {
                let boss = current.iter().find(|(_, key)| key == &skirmish.boss.creature)
                    .ok_or("victory did not publish a boss")?.0;
                assert!(current.iter().any(|(_, key)| key == &skirmish.escort.creature));
                tick(&owner, admitted_at + 2).await?;
                assert_eq!(actors(&owner).await?, current, "the boss wave publishes once");
                kill(&owner, &admitted, boss, &skirmish.boss.creature, command).await?;
                assert_eq!(owner.drain_kill_rewards(admitted.game_session_id).await,
                    crate::gameplay_transport::kill_reward::DrainOutcome::Drained);
            } else {
                assert!(current.is_empty());
                let at = owner.runtime.lock().await.read_actor_position(deps.actor).map_err(debug)?.position();
                assert_eq!((at.x, at.y, at.floor), (i32::from(skirmish.exit.x), i32::from(skirmish.exit.y), -i16::from(skirmish.exit.floor)));
            }
            let progress = super::classic_quests_fixtures::progress(&owner, &admitted, &authority, lion::MISSION).await?;
            assert_eq!(progress, if victory { 5 } else { 4 });
            drop(owner);
            drop(authority);
            drop(seal);
            h.cleanup().await
        })
    })
}

async fn actors(
    owner: &crate::gameplay_transport::ComposedFreshAdmission<'_, '_, '_>,
) -> TestResult<Vec<(ExactActorRef, String)>> {
    let runtime = owner.runtime.lock().await;
    runtime.current_live_creature_census().map_err(debug)?.into_iter()
        .map(|actor| Ok((actor, runtime.companion_snapshot(actor).map_err(debug)?.state.policy.definition_key.clone())))
        .collect()
}
