//! The native entrance uses the fenced selected vessel and an ordinary Ground drop.
use super::fixture::{Harness, debug, id, run};
use super::l6_world_pickups_fixtures::{ExpectedTeleport, ExpectedTile, NativeCrop};
use super::{Dependencies, TestResult, prepare_current_session, reset};
use crate::foundation::{ChannelRuntimeV1, MovementLocalPosition};
use crate::gameplay_transport::connection::{
    FirstEntryOutcome, FreshAdmissionAuthority, UseCommand,
};
use crate::gameplay_transport::item_move::{LoopMove, LoopMoveResult, LoopTarget};
use crate::gameplay_transport::item_view::ItemKey;
use oteryn_gameplay_entities::content_adapters::NativeGameplayRuntimeExt;
use oteryn_protocol_oteryn::actor_spell::SpellTargetPosition;
use oteryn_protocol_oteryn::item_view::WorldTilePosition;
use oteryn_protocol_oteryn::world_object::{UseDisposition, UseIntent, UseTarget};
use oteryn_protocol_oteryn::world_spatial::StepDirection;
use std::sync::Arc;

const TOP: &[u8] = include_bytes!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../../content/world/placements/region-z06-x129-y127.b3"
));
const BELOW: &[u8] = include_bytes!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../../content/world/placements/region-z07-x129-y127.b3"
));
const CAVE: &[u8] = include_bytes!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../../content/world/placements/region-z08-x129-y127.b3"
));

#[test]
fn nomads_entrance_pour_commits_scimitar_and_opens_native_descent_postgres() -> TestResult {
    scenario(true)
}

#[test]
fn nomads_entrance_pour_without_scimitar_preserves_water_postgres() -> TestResult {
    scenario(false)
}

fn scenario(drop_scimitar: bool) -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run("nomads-entrance", move || {
        run(async move |admin| {
            reset();
            let h =
                Harness::create_with_admission_seed(admin, "nomads_entrance", true, false).await?;
            prepare_current_session(&h).await?;
            let callbacks = oteryn_gameplay_quests::quest::world_callbacks::load()?;
            let callback = callbacks
                .iter()
                .find(|c| c.key == "oteryn:quest-callback/nomads-land-entrance")
                .ok_or("production entrance")?;
            let passage = callbacks
                .iter()
                .find(|c| c.key == "oteryn:quest-callback/nomads-land-cave-passage")
                .ok_or("production cave passage")?;
            let portal = passage.selector.native.as_ref().ok_or("cave portal")?;
            let landing = passage.teleport.ok_or("walkable cave landing")?;
            let mut deps = Dependencies::new()?;
            let (controller, activated) =
                super::death_ml_loss_composed_fixtures::production_generation_with_pin(
                    deps.admitted.world_id,
                    "content-1",
                )?;
            let generation = controller.active().ok_or("active generation")?;
            let native = generation.native_gameplay().ok_or("native profiles")?;
            let target = callback.selector.native.as_ref().ok_or("water tile")?;
            let wall = callback.effects.target_transform.as_ref().ok_or("wall")?;
            let offering = callback.offerings.first().ok_or("scimitar")?;
            let start = (wall.position.x, target.position.y);
            let bounds = (start.0 - 2, start.1 - 2, start.0 + 2, start.1 + 2);
            let region = (
                u8::try_from(-wall.position.floor)?,
                start.0 / 256,
                start.1 / 256,
            );
            let original = passage
                .effects
                .native_teleport_from
                .ok_or("original teleport")?;
            let original_landing = (original.x, original.y, u8::try_from(-original.floor)?);
            let world = super::l6_world_pickups_fixtures::native_scene_with_appearances(
                native,
                vec![
                    NativeCrop {
                        bytes: TOP,
                        region,
                        bounds,
                        start,
                        expected: vec![ExpectedTile {
                            position: (target.position.x, target.position.y),
                            ids: vec![u32::from(target.appearance)],
                            counted_entry: None,
                        }],
                    },
                    NativeCrop {
                        bytes: BELOW,
                        region: (region.0 + 1, region.1, region.2),
                        bounds: (bounds.0, portal.position.y, bounds.2, bounds.3),
                        start,
                        expected: vec![],
                    },
                    NativeCrop {
                        bytes: CAVE,
                        region: (u8::try_from(-landing.floor)?, region.1, region.2),
                        bounds: (landing.x - 1, landing.y - 1, landing.x + 1, landing.y + 1),
                        start,
                        expected: vec![],
                    },
                    NativeCrop {
                        bytes: CAVE,
                        region: (original_landing.2, region.1, region.2),
                        bounds: (
                            original_landing.0,
                            original_landing.1,
                            original_landing.0,
                            original_landing.1,
                        ),
                        start,
                        expected: vec![],
                    },
                ],
                &[ExpectedTeleport {
                    position: (portal.position.x, portal.position.y, region.0 + 1),
                    ordinal: usize::from(portal.ordinal),
                    destination: original_landing,
                }],
                &[wall.to],
            )?;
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
                        x: i32::from(start.0),
                        y: i32::from(start.1),
                        floor: i16::from(region.0),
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
                (i32::from(start.0), i32::from(start.1), i16::from(region.0)),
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
                        x: i32::from(start.0),
                        y: i32::from(start.1),
                        floor: i16::from(region.0),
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
            deps.initialize(&owner).await;
            let mut admitted = deps.admitted;
            admitted.runtime_actor = Some(deps.actor);
            admitted.first_entry = FirstEntryOutcome::Positioned;
            let fence = owner
                .current_quest_fence(admitted.game_session_id)
                .await
                .map_err(|()| "fence")?
                .ok_or("fence")?;
            admitted.item_fence = Some(fence.item_fence());
            // An item move proves the Character lease that a live join binds.
            owner
                .runtime
                .lock()
                .await
                .bind_attacker_lease(
                    deps.actor,
                    admitted.game_session_id,
                    crate::foundation::CharacterLease::new(
                        crate::foundation::CharacterId::decode(fence.character_id.as_bytes())
                            .map_err(debug)?,
                        fence.character_lease_generation,
                    )
                    .map_err(debug)?,
                )
                .map_err(debug)?;
            sqlx::query("INSERT INTO game_control_scope_grants VALUES (session_user,encode($1,'hex')::uuid,encode($2,'hex')::uuid,4)")
            .bind(id(42).as_slice()).bind(id(43).as_slice()).execute(&h.pool).await?;
            sqlx::query("SELECT game_content_record_activation(encode($1,'hex')::uuid,encode($2,'hex')::uuid,1,NULL,$3,$4,$5)")
            .bind(id(42).as_slice()).bind(id(43).as_slice()).bind(generation.identity().server_artifact_digest().as_slice())
            .bind(generation.identity().client_artifact_digest().as_slice()).bind(frame.as_slice()).execute(&h.pool).await?;
            let tool = callback.item_on_target.as_ref().ok_or("water vessel")?;
            let bucket = tool
                .alternatives
                .iter()
                .find(|key| key.as_str() == "oteryn:item.tibia.i2873")
                .ok_or("portable water vessel")?;
            super::item_look_fixtures::seed_main_backpack(&h, &[(bucket, 1), (&offering.item, 1)])
                .await?;
            let subtype = i16::from(callback.effects.pour_fluid.ok_or("water")?);
            let mut tx = h.pool.begin().await?;
            sqlx::query("SET LOCAL session_replication_role = replica")
                .execute(&mut *tx)
                .await?;
            sqlx::query("INSERT INTO game_item_fluid_states SELECT item_instance_id,world_id,$2,minted_transaction_id FROM game_item_instances WHERE item_instance_id=encode($1,'hex')::uuid")
                .bind(id(71).as_slice()).bind(subtype).execute(&mut *tx).await?;
            let stage = callback
                .storage
                .iter()
                .find(|state| state.preserve)
                .ok_or("Arito stage")?;
            // The seeded stage was written at Character revision two, so the root and its
            // progression stand there too. The pour then writes the track at revision three.
            for statement in [
                "UPDATE game_character_roots SET character_revision=2 WHERE character_id=encode($1,'hex')::uuid AND character_revision=1",
                "UPDATE game_character_progression_state SET character_revision=2 WHERE character_id=encode($1,'hex')::uuid AND character_revision=1",
            ] {
                let raised = sqlx::query(statement)
                    .bind(id(41).as_slice())
                    .execute(&mut *tx)
                    .await?;
                assert_eq!(raised.rows_affected(), 1);
            }
            // Character integrity wants one receipt for every revision after the first.
            let receipt = sqlx::query("INSERT INTO game_character_quest_receipts(character_id,cause_kind,cause_id,cause_ordinal,transition_key,quest_key,request_binding,pinned_content_revision,definition_hash,completes,track_keys,values_before,values_after,original_character_revision,committed_character_revision,level_before,level_after,experience_before,experience_after,profile_revision,ruleset_revision,content_revision,simulation_revision,evidence_revision,declaration_revision,policy_revision,reward_revision,committed_at) SELECT character_id,'command',encode($2,'hex')::uuid,1,'oteryn:test/aritos-task-seed',$3,sha256(uuid_send(character_id)),'content-1',sha256(uuid_send(character_id)),false,$4,$5,$6,1,2,level,level,total_experience,total_experience,profile_revision,ruleset_revision,content_revision,simulation_revision,evidence_revision,declaration_revision,policy_revision,reward_revision,1 FROM game_character_progression_state WHERE character_id=encode($1,'hex')::uuid")
                .bind(id(41).as_slice()).bind(id(95).as_slice()).bind(&callback.quest)
                .bind([stage.track.as_str()].as_slice()).bind([0_i64].as_slice())
                .bind([stage.minimum].as_slice()).execute(&mut *tx).await?;
            assert_eq!(receipt.rows_affected(), 1);
            sqlx::query("INSERT INTO game_character_quest_tracks(character_id,track_key,quest_key,value,committed_character_revision) VALUES(encode($1,'hex')::uuid,$2,$3,$4,2)")
                .bind(id(41).as_slice()).bind(&stage.track).bind(&callback.quest)
                .bind(stage.minimum).execute(&mut *tx).await?;
            tx.commit().await?;

            let command = |command_id| UseCommand {
                game_session_id: admitted.game_session_id,
                command_id,
                item_fence: admitted.item_fence,
            };
            if drop_scimitar {
                let dropped = owner
                    .move_loop_item(
                        deps.actor,
                        command(101),
                        LoopMove {
                            item: ItemKey::Instance(id(72)),
                            target: LoopTarget::Ground(WorldTilePosition {
                                x: i32::from(offering.position.x),
                                y: i32::from(offering.position.y),
                                floor: i16::from(offering.position.floor),
                            }),
                            count: None,
                            slot: None,
                        },
                    )
                    .await;
                assert_eq!(dropped, LoopMoveResult::Committed);
            }
            let outcome = owner
                .tame_mount(
                    deps.actor,
                    command(102),
                    UseIntent {
                        target: UseTarget::Item(std::num::NonZeroU64::MIN),
                        use_with: None,
                        use_with_position: Some(SpellTargetPosition {
                            x: i32::from(target.position.x),
                            y: i32::from(target.position.y),
                            floor: -i16::from(target.position.floor),
                        }),
                        use_with_map_item: None,
                    },
                    Some(ItemKey::Instance(id(71))),
                    None,
                    false,
                )
                .await
                .map_err(|()| "pour route")?
                .ok_or("selected water route")?;
            assert_eq!(
                outcome.disposition,
                if drop_scimitar {
                    UseDisposition::Committed
                } else {
                    UseDisposition::Rejected
                }
            );
            let fluid: Option<i16> = sqlx::query_scalar("SELECT fluid_subtype FROM game_item_fluid_states WHERE item_instance_id=encode($1,'hex')::uuid")
                .bind(id(71).as_slice()).fetch_optional(&h.pool).await?;
            assert_eq!(fluid, (!drop_scimitar).then_some(subtype));
            let debits: Vec<(i16, i16)> = sqlx::query_as(
                "SELECT fluid_before,fluid_after FROM game_item_fluid_transitions
                 WHERE item_instance_id=encode($1,'hex')::uuid",
            )
            .bind(id(71).as_slice())
            .fetch_all(&h.pool)
            .await?;
            assert_eq!(
                debits,
                if drop_scimitar {
                    vec![(subtype, 0)]
                } else {
                    vec![]
                }
            );
            if drop_scimitar {
                // The quest pour answers its command with its own quest receipt; the
                // generic consumable receipt reader must not call that command stale.
                let receipts: Vec<String> = sqlx::query_scalar(
                    "SELECT r.kind FROM game_item_fluid_transitions f
                     CROSS JOIN LATERAL game_consumable_route_receipt(
                         f.game_session_id,f.command_id,f.character_id,'\\x01'::bytea,2,'\\x01'::bytea) r
                     WHERE f.item_instance_id=encode($1,'hex')::uuid",
                )
                .bind(id(71).as_slice())
                .fetch_all(&h.pool)
                .await?;
                assert_eq!(receipts, Vec::<String>::new());
            }
            let remaining: i64 = sqlx::query_scalar("SELECT quantity FROM game_item_instances WHERE item_instance_id=encode($1,'hex')::uuid")
                .bind(id(72).as_slice()).fetch_one(&h.pool).await?;
            assert_eq!(remaining, i64::from(!drop_scimitar));

            owner
                .paced_step(deps.actor, admitted.game_session_id, StepDirection::North)
                .await;
            let position = deps
                .runtime
                .lock()
                .await
                .read_actor_position(deps.actor)
                .map_err(debug)?;
            let position = position.position();
            let landed = if drop_scimitar {
                (wall.position.x, wall.position.y, region.0 + 1)
            } else {
                (start.0, start.1, region.0)
            };
            assert_eq!(
                (position.x, position.y, position.floor),
                (
                    i32::from(landed.0),
                    i32::from(landed.1),
                    i16::from(landed.2)
                )
            );
            if drop_scimitar {
                // Advance the test owner clock across each paced step and the descent's stairhop.
                let mut directions = vec![
                    StepDirection::North;
                    usize::from(wall.position.y - portal.position.y - 1)
                ];
                directions.extend([StepDirection::West, StepDirection::North]);
                for direction in directions {
                    owner.clock_origin = owner
                        .clock_origin
                        .checked_sub(std::time::Duration::from_secs(1))
                        .ok_or("test movement clock")?;
                    owner
                        .paced_step(deps.actor, admitted.game_session_id, direction)
                        .await;
                }
                let position = deps
                    .runtime
                    .lock()
                    .await
                    .read_actor_position(deps.actor)
                    .map_err(debug)?;
                assert_eq!(
                    position.position(),
                    MovementLocalPosition {
                        x: i32::from(landing.x),
                        y: i32::from(landing.y),
                        floor: i16::from(-landing.floor),
                    }
                );
            }
            Ok(())
        })
    })
}
