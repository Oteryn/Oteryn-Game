//! USE-AUTOWALK-1: real session ingress, Movement, door USE and PostgreSQL map pickup.
use super::autowalk_fixtures::{COIN, DOOR, at, bundle, object, place, pos, read, result, send};

use super::fixture::{Harness, debug, id, join_two, run};
use super::{Dependencies, TestResult, prepare_current_session};
use crate::content::channel_content_pin::ChannelContentPin;
use crate::durability::DurabilityRoot;
use crate::durability::character_authority::ReconciledCharacterAuthority;
use crate::foundation::{ChannelRuntimeV1, MovementLocalPosition};
use crate::gameplay_transport::capabilities::SelectedCapabilities;
use crate::gameplay_transport::connection::{
    AdmittedSession, ConnectionEnd, FirstEntryOutcome, FreshAdmissionAuthority, IDLE_LIVENESS,
    serve_admitted,
};
use crate::gameplay_transport::{AdmissionRetryBudget, AutoWalkTarget, ComposedFreshAdmission};
use crate::map::boot::{BootPins, boot};
use crate::map::facts::ItemDefinition;
use crate::map::overlay::TilePos;
use crate::map::view::MapFacts;
use oteryn_protocol_oteryn::item_view::{
    ItemMoveDestination, ItemMoveIntent, ItemMoveOutcome, ItemMoveSelection,
    encode_item_move_intent_for,
};
use oteryn_protocol_oteryn::world_object::{UseDisposition, encode_use_intent};
use oteryn_protocol_oteryn::{
    MessageType, decode_command_result, decode_snapshot_chunk,
    decode_state_delta, decode_wire_envelope,
};
use std::time::Duration;
use tokio::io::{AsyncWriteExt, DuplexStream};

const SNOW: &str = "oteryn:item.tibia.i799";
const FOOTPRINT: &str = "oteryn:item.tibia.i6594";
const BAG: &str = "oteryn:item.tibia.i2854";
const MOVE_SELECTION: ItemMoveSelection = ItemMoveSelection {
    equip_drop: false,
    container_tree: false,
    world_interaction: true,
    manual_sort: false,
};

#[test]
fn autowalk_real_session_use_move_cancel_and_stale_on_postgres() -> TestResult {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| scenario(false, None).map_err(|error| error.to_string()))?
        .join()
        .map_err(|_| "autowalk e2e panicked")?
        .map_err(Into::into)
}

#[test]
fn target_move_real_dispatch_walk_turn_follow_and_cancel_on_postgres() -> TestResult {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| scenario(true, None).map_err(|error| error.to_string()))?
        .join()
        .map_err(|_| "target move e2e panicked")?
        .map_err(Into::into)
}

#[test]
fn map_pickup_expiry_after_mint_leaves_the_move_pending() -> TestResult {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| {
            scenario(false, Some(PickupExpiry::AfterMint)).map_err(|error| error.to_string())
        })?
        .join()
        .unwrap_or_else(|failure| std::panic::resume_unwind(failure))
        .map_err(Into::into)
}

#[test]
fn map_pickup_lost_mint_ack_with_busy_receipt_settles_on_resume_postgres() -> TestResult {
    if crate::bestiary_postgres_harness::configured_admin().is_none() {
        return Ok(());
    }
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| {
            scenario(false, Some(PickupExpiry::MintAckLost)).map_err(|error| error.to_string())
        })?
        .join()
        .map_err(|_| "map pickup recovery panicked")?
        .map_err(Into::into)
}

#[test]
fn map_pickup_rolled_back_mint_restores_origin_on_resume_postgres() -> TestResult {
    if crate::bestiary_postgres_harness::configured_admin().is_none() {
        return Ok(());
    }
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| {
            scenario(false, Some(PickupExpiry::MintRolledBack)).map_err(|error| error.to_string())
        })?
        .join()
        .map_err(|_| "rolled-back map pickup recovery panicked")?
        .map_err(Into::into)
}

#[test]
fn map_pickup_sequences_an_inline_mint_miss_and_recovers_a_busy_probe_postgres() -> TestResult {
    if crate::bestiary_postgres_harness::configured_admin().is_none() {
        return Ok(());
    }
    let started = std::time::Instant::now();
    super::kill_reward_e2e_fixtures::scenario_thread::run("map-mint-recovery", || {
        scenario(false, Some(PickupExpiry::InlineMintMiss))?;
        scenario(false, Some(PickupExpiry::MintRolledBack))
    })?;
    eprintln!("CHANNEL_MINT_PG elapsed={:?}", started.elapsed());
    Ok(())
}

#[derive(Clone, Copy)]
enum PickupExpiry {
    AfterMint,
    MintAckLost,
    MintRolledBack,
    MintRolledBackWithoutResume,
    InlineMintMiss,
}

#[test]
fn map_pickup_reconciles_rolled_back_origin_after_grace_postgres() -> TestResult {
    if crate::bestiary_postgres_harness::configured_admin().is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run("map-mint-grace", || {
        scenario(false, Some(PickupExpiry::MintRolledBackWithoutResume))
    })
}

#[test]
fn snowbunny_live_step_gates_publication_on_postgres() -> TestResult {
    if crate::bestiary_postgres_harness::configured_admin().is_none() {
        return Ok(());
    }
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| {
            scenario_with_movement_case(false, None, Some(MovementCase::Snow { lose_ack: false }))
                .map_err(|error| error.to_string())
        })?
        .join()
        .map_err(|_| "snowbunny transaction scenario panicked")??;
    Ok(())
}

#[test]
fn snowbunny_live_step_publishes_after_lost_commit_ack() -> TestResult {
    if crate::bestiary_postgres_harness::configured_admin().is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run("snowbunny-lost-ack", || {
        scenario_with_movement_case(false, None, Some(MovementCase::Snow { lose_ack: true }))
    })
}

#[test]
fn snowbunny_staff_ghost_step_skips_progress_and_projection() -> TestResult {
    super::kill_reward_e2e_fixtures::scenario_thread::run("snowbunny-staff-ghost", || {
        scenario_with_movement_case(false, None, Some(MovementCase::GhostSnow))
    })
}

#[test]
fn snowbunny_step_and_progress_share_one_postgres_transaction() -> TestResult {
    if crate::bestiary_postgres_harness::configured_admin().is_none() {
        return Ok(());
    }
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| snowbunny_transaction_scenario().map_err(|error| error.to_string()))?
        .join()
        .map_err(|_| "snowbunny transaction scenario panicked")??;
    Ok(())
}

fn snowbunny_transaction_scenario() -> TestResult {
    run(async |admin| {
        let h = Harness::create_with_admission_seed(admin, "snowbunny_step", true, false).await?;
        let character = crate::domain::CharacterId::from_bytes(id(41))?;
        let event = id(91);

        // This table stands in for the durable movement write already present in the transaction
        // handed to commit_snowbunny_progress.  It lets the test observe transaction rollback
        // without adding a test-only branch to production SQL.
        sqlx::query("CREATE TABLE snowbunny_step_probe(event BYTEA PRIMARY KEY)")
            .execute(&h.pool)
            .await?;
        sqlx::query(
            "CREATE FUNCTION reject_snowbunny_progress() RETURNS trigger LANGUAGE plpgsql AS \
             $$ BEGIN RAISE EXCEPTION 'forced snowbunny progress failure'; END $$",
        )
        .execute(&h.pool)
        .await?;
        sqlx::query(
            "CREATE TRIGGER reject_snowbunny_progress BEFORE INSERT ON \
             game_character_achievement_progress FOR EACH ROW EXECUTE FUNCTION \
             reject_snowbunny_progress()",
        )
        .execute(&h.pool)
        .await?;

        let mut failed = h.pool.begin().await?;
        sqlx::query("INSERT INTO snowbunny_step_probe(event) VALUES($1)")
            .bind(event.as_slice())
            .execute(&mut *failed)
            .await?;
        assert!(
            crate::durability::account_achievement::commit_snowbunny_progress(
                failed,
                character,
                &event,
                tokio::time::Instant::now() + Duration::from_secs(5),
            )
            .await
            .is_err()
        );
        let steps: i64 = sqlx::query_scalar("SELECT count(*) FROM snowbunny_step_probe")
            .fetch_one(&h.pool)
            .await?;
        assert_eq!(steps, 0, "progress failure rolls the durable step back");

        sqlx::query(
            "DROP TRIGGER reject_snowbunny_progress ON game_character_achievement_progress",
        )
        .execute(&h.pool)
        .await?;
        let mut committed = h.pool.begin().await?;
        sqlx::query("INSERT INTO snowbunny_step_probe(event) VALUES($1)")
            .bind(event.as_slice())
            .execute(&mut *committed)
            .await?;
        crate::durability::account_achievement::commit_snowbunny_progress(
            committed,
            character,
            &event,
            tokio::time::Instant::now() + Duration::from_secs(5),
        )
        .await?;
        crate::durability::account_achievement::commit_snowbunny_progress(
            h.pool.begin().await?,
            character,
            &event,
            tokio::time::Instant::now() + Duration::from_secs(5),
        )
        .await?;
        let progress: i64 = sqlx::query_scalar(
            "SELECT progress FROM game_character_achievement_progress WHERE \
             character_id=encode($1,'hex')::uuid AND achievement_key=$2",
        )
        .bind(id(41).as_slice())
        .bind(crate::durability::account_achievement::SNOWBUNNY_KEY)
        .fetch_one(&h.pool)
        .await?;
        assert_eq!(
            progress, 1,
            "replaying one committed snow step adds exactly one"
        );
        Ok(())
    })
}

async fn snowbunny_live_step(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
    lose_ack: bool,
    ghost: bool,
) -> TestResult {
    use oteryn_protocol_oteryn::world_spatial::{
        COMMAND_TYPE_WORLD_ACTOR_STEP_INTENT, StepDirection, StepDisposition, decode_step_result,
        encode_step_intent,
    };

    sqlx::raw_sql(
        "CREATE SEQUENCE snowbunny_write_attempt; \
         GRANT USAGE ON SEQUENCE snowbunny_write_attempt TO oteryn_game_runtime;",
    )
    .execute(&h.pool)
    .await?;
    sqlx::query(
        "CREATE FUNCTION reject_snowbunny_progress() RETURNS trigger LANGUAGE plpgsql AS \
         $$ BEGIN PERFORM nextval('snowbunny_write_attempt'); \
         RAISE EXCEPTION 'forced snowbunny progress failure'; END $$",
    )
    .execute(&h.pool)
    .await?;
    sqlx::query(
        "CREATE TRIGGER reject_snowbunny_progress BEFORE INSERT ON \
         game_character_achievement_progress FOR EACH ROW EXECUTE FUNCTION \
         reject_snowbunny_progress()",
    )
    .execute(&h.pool)
    .await?;

    let actor = admitted.runtime_actor.ok_or("actor")?;
    let before = owner
        .runtime
        .lock()
        .await
        .read_actor_position(actor)
        .map_err(debug)?;
    let map = owner.bundle_map().ok_or("bundle map")?;
    let source = pos(1, 1);
    let tile = map
        .overlay
        .base()
        .tile(source.x, source.y, source.floor)
        .ok_or("snow tile")?;
    let snow = *tile.ids().get(1).ok_or("snow palette")?;
    let appearance = || {
        map.facts
            .base_entry(source, 1, snow)
            .map(|entry| entry.appearance_id)
    };
    let progress = || async {
        sqlx::query_scalar::<_, i64>(
            "SELECT progress FROM game_character_achievement_progress WHERE \
             character_id=encode($1,'hex')::uuid AND achievement_key=$2",
        )
        .bind(id(41).as_slice())
        .bind(crate::durability::account_achievement::SNOWBUNNY_KEY)
        .fetch_optional(&h.pool)
        .await
    };
    assert_eq!(appearance(), Some(799));
    let (mut server, mut client) = tokio::io::duplex(1 << 20);
    let client_flow = async {
        let exercise = async {
            loop {
                if decode_wire_envelope(&read(&mut client).await?)?.message_type()
                    == MessageType::SnapshotCommit
                {
                    break;
                }
            }
            if ghost {
                owner
                    .runtime
                    .lock()
                    .await
                    .set_staff_visibility(actor, admitted.game_session_id, true, false)
                    .map_err(debug)?;
            }
            let step = encode_step_intent(StepDirection::East);
            send(&mut client, 1, COMMAND_TYPE_WORLD_ACTOR_STEP_INTENT, &step).await?;
            let (reply, steps) = result(&mut client, 1).await?;
            let attempted: bool =
                sqlx::query_scalar("SELECT is_called FROM snowbunny_write_attempt")
                    .fetch_one(&h.pool)
                    .await?;
            if ghost {
                assert_eq!(
                    decode_step_result(&reply).map_err(debug)?,
                    StepDisposition::Moved
                );
                assert!(!attempted, "staff ghosts do not write Snowbunny progress");
                assert_eq!(appearance(), Some(799));
                assert_eq!(progress().await?, None);
                return Ok(());
            }
            assert!(
                attempted,
                "live STEP reached the injected PostgreSQL write failure"
            );
            assert_eq!(
                decode_step_result(&reply).map_err(debug)?,
                StepDisposition::Rejected
            );
            assert_eq!(steps, 0);
            assert_eq!(
                owner
                    .runtime
                    .lock()
                    .await
                    .read_actor_position(actor)
                    .map_err(debug)?,
                before
            );
            assert_eq!(appearance(), Some(799));
            assert_eq!(progress().await?, None);

            sqlx::query(
                "DROP TRIGGER reject_snowbunny_progress ON game_character_achievement_progress",
            )
            .execute(&h.pool)
            .await?;
            send(&mut client, 2, COMMAND_TYPE_WORLD_ACTOR_STEP_INTENT, &step).await?;
            let (reply, _) = result(&mut client, 2).await?;
            assert_eq!(
                decode_step_result(&reply).map_err(debug)?,
                StepDisposition::Moved
            );
            let after = owner
                .runtime
                .lock()
                .await
                .read_actor_position(actor)
                .map_err(debug)?;
            assert_eq!(after.position(), at(2, 1));
            assert_eq!(after.revision(), before.revision() + 1);
            assert_eq!(appearance(), Some(6594));
            assert_eq!(progress().await?, Some(1));
            Ok::<(), Box<dyn std::error::Error>>(())
        }
        .await;
        client.shutdown().await?;
        exercise
    };
    use crate::durability::account_achievement::LOSE_SNOWBUNNY_COMMIT_ACK;
    let (_, result) = join_two(
        LOSE_SNOWBUNNY_COMMIT_ACK.scope(std::cell::Cell::new(lose_ack), async {
            let result = DurabilityRoot::with_holder_owner(serve_admitted(
                &mut server,
                admitted,
                owner,
                IDLE_LIVENESS,
            ))
            .await;
            assert!(!LOSE_SNOWBUNNY_COMMIT_ACK.with(std::cell::Cell::get));
            result
        }),
        client_flow,
    )
    .await;
    result
}

#[derive(Clone, Copy)]
enum MovementCase {
    Snow { lose_ack: bool },
    GhostSnow,
    ProjectedHole,
    Party { icon_facts: bool },
}

#[test]
fn autowalk_routes_around_live_projected_hole() -> TestResult {
    super::kill_reward_e2e_fixtures::scenario_thread::run("autowalk-live-hole", || {
        scenario_with_movement_case(false, None, Some(MovementCase::ProjectedHole))
    })
}

#[test]
fn party_walkthrough_allows_step_out_of_protection_zone() -> TestResult {
    super::kill_reward_e2e_fixtures::scenario_thread::run("party-walkthrough", || {
        for icon_facts in [false, true] {
            scenario_with_movement_case(false, None, Some(MovementCase::Party { icon_facts }))?;
        }
        Ok(())
    })
}

fn scenario(target_move: bool, expire_pickup: Option<PickupExpiry>) -> TestResult {
    scenario_with_movement_case(target_move, expire_pickup, None)
}

fn scenario_with_movement_case(
    target_move: bool,
    expire_pickup: Option<PickupExpiry>,
    movement_case: Option<MovementCase>,
) -> TestResult {
    run(async move |admin| {
        let h = Harness::create_with_admission_seed(admin, "autowalk", true, false).await?;
        if matches!(expire_pickup, Some(PickupExpiry::InlineMintMiss | PickupExpiry::MintRolledBack | PickupExpiry::MintRolledBackWithoutResume)) {
            eprintln!("CHANNEL_MINT_PG fixture database created");
        }
        let recovery = if expire_pickup.is_some() {
            let source = super::house_transfer_fixtures::RecoverySource::start(&h).await?;
            super::house_transfer_fixtures::prepare_owned_session(&h).await?;
            Some(source)
        } else {
            prepare_current_session(&h).await?;
            None
        };
        let seal = h.recovery.seal_current().map_err(debug)?;
        let authority = h
            .root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;
        let mut deps = Dependencies::new()?;
        let (controller, pin) = super::death_ml_loss_composed_fixtures::production_generation_with_pin(
            deps.admitted.world_id,
            "content-1",
        )?;
        let active = controller.active().ok_or("active")?;
        deps.room = pin.qualified_room().clone();
        let native = active.native_gameplay().ok_or("native")?;
        let index = native.item_index().ok_or("item index")?;
        let reference = |key: &str| {
            index
                .definition_ref("Item", key, "definition-r1")
                .ok_or("item ref")
        };
        let (mut bytes, mut pins) = bundle(reference(DOOR)?.get() - 1, reference(COIN)?.get() - 1)?;
        if matches!(
            movement_case,
            Some(MovementCase::Snow { .. } | MovementCase::GhostSnow)
        ) {
            use oteryn_world_bundle::writer;
            let mut snow = writer::read(&bytes).map_err(debug)?;
            let palette = snow.manifest.palette.len().try_into()?;
            for (key, palette_id) in [(SNOW, reference(SNOW)?), (FOOTPRINT, reference(FOOTPRINT)?)]
            {
                snow.manifest.palette.push(writer::PaletteEntry {
                    key: key.into(),
                    family: writer::Family::Item,
                    id: palette_id.get() - 1,
                    terrain: None,
                });
            }
            let start = snow.sectors[0]
                .tiles
                .iter_mut()
                .find(|tile| (tile.x, tile.y) == (1, 1))
                .ok_or("snow origin")?;
            start.items.push(oteryn_world_bundle::sector::Item {
                palette,
                depth: 0,
                attrs: Default::default(),
            });
            bytes =
                writer::write(&snow.manifest, &snow.sectors, &Default::default()).map_err(debug)?;
            pins.digest = writer::read(&bytes).map_err(debug)?.digest;
        }
        if matches!(
            movement_case,
            Some(MovementCase::ProjectedHole | MovementCase::Party { .. })
        ) {
            use oteryn_world_bundle::writer;
            let mut scene = writer::read(&bytes).map_err(debug)?;
            let ground = u32::try_from(scene.manifest.palette.len())?;
            if matches!(movement_case, Some(MovementCase::ProjectedHole)) {
                for key in ["oteryn:item.tibia.i593", "oteryn:item.tibia.i594"] {
                    scene.manifest.palette.push(writer::PaletteEntry {
                        key: key.into(),
                        family: writer::Family::Item,
                        id: reference(key)?.get() - 1,
                        terrain: None,
                    });
                }
            }
            for tile in &mut scene.sectors[0].tiles {
                match (movement_case, tile.x, tile.y) {
                    (Some(MovementCase::ProjectedHole), 2, 1) => {
                        tile.items.push(oteryn_world_bundle::sector::Item {
                            palette: ground,
                            depth: 0,
                            attrs: Default::default(),
                        })
                    }
                    (Some(MovementCase::ProjectedHole), 3, 1) => tile.items.truncate(1),
                    (Some(MovementCase::Party { .. }), 1, 1) => tile.flags |= 1,
                    _ => {}
                }
            }
            bytes = writer::write(&scene.manifest, &scene.sectors, &scene.spawns).map_err(debug)?;
            pins.digest = writer::read(&bytes).map_err(debug)?.digest;
        }
        let base = crate::map::load(&bytes, &pins).map_err(debug)?;
        let world = boot(
            &bytes,
            &BootPins {
                map_revision: crate::map::overlay::map_revision(&base),
                bundle: pins,
                start: pos(1, 1),
            },
            deps.admitted.world_id,
            deps.admitted.channel_id,
            |key| {
                Some(ItemDefinition {
                    reference: reference(key).ok()?,
                    solid: Some(key == DOOR),
                    blocks_projectile: key == DOOR,
                    pickupable: key == COIN,
                    door: key == DOOR,
                })
            },
        )
        .map_err(debug)?;
        assert!(
            world
                .facts()
                .doors()
                .contains(crate::map::view::placement_key(pos(6, 1), 1).ok_or("door key")?)
        );
        let cells = world
            .movement_cells(deps.room.movement_cells())
            .map_err(debug)?;
        let frame = world.frame_binding_digest(deps.admitted.world_id);
        deps.combat_room = Some(
            deps.room
                .bundle_view(
                    cells.clone(),
                    frame,
                    world.map_revision_digest(),
                    crate::content::NativeEntryStart {
                        x: 1,
                        y: 1,
                        floor: 7,
                    },
                )
                .ok_or("bundle combat view")?,
        );
        let channel_pin = ChannelContentPin::from_activation(
            deps.admitted.world_id,
            1,
            active.identity().server_artifact_digest(),
            active.identity().client_artifact_digest(),
            frame,
            world.map_revision_digest(),
            (1, 1, 7),
        );
        let mut runtime = ChannelRuntimeV1::from_committed_assignment(
            deps.admitted.world_id,
            deps.admitted.channel_id,
            crate::foundation::NodeId::decode(&id(1)).map_err(debug)?,
            1,
            1,
            1,
            "runtime-scope-assignment:1",
            3, // Player, follow target and the additional bound corpse fixture.
            channel_pin,
        )
        .map_err(debug)?;
        let reservation = runtime
            .reserve_fresh_session(deps.admitted.game_session_id)
            .map_err(debug)?;
        deps.actor = runtime.commit_fresh_session(reservation).map_err(debug)?;
        runtime
            .initialize_pinned_test_position(deps.actor, at(1, 1))
            .map_err(debug)?;
        deps.runtime = tokio::sync::Mutex::new(runtime);
        let mut owner = deps.owner(&h, &authority);
        if let Some(recovery) = &recovery {
            owner.evidence = &recovery.evidence;
        }
        owner.active_generation = Some(active);
        owner.movement_cells = (&cells).into();
        // Domain-1 remains usable without map-view selection: corpses share the actor's wire frame.
        let corpse_identity = {
            let mut runtime = owner.runtime.lock().await;
            let creature = runtime.admit_pinned_test_creature(at(2, 2)).map_err(debug)?;
            runtime.commit_monster_lab_damage(creature, b"native-floor-corpse", 20).map_err(debug)?;
            let mut death = runtime.borrow_combat_death();
            let receipt = death.committed_lethal_receipt(creature).map_err(debug)?;
            death.project_committed_lethal(receipt).map_err(debug)?;
            runtime.bind_corpse_item(creature, id(88), "Item", COIN, "definition-r1").map_err(debug)?;
            creature.corpse_identity()
        };
        let current =
            crate::durability::fresh_admission::FreshAdmissionStore::from_root(h.root.clone())
                .current_session_at(deps.admitted.game_session_id)
                .await?
                .0;
        let fence = crate::gameplay_transport::item_fence_of(current).ok_or("item fence")?;
        sqlx::query("INSERT INTO game_control_scope_grants VALUES (session_user, encode($1,'hex')::uuid, encode($2,'hex')::uuid, 4)")
            .bind(id(42).as_slice()).bind(id(43).as_slice()).execute(&h.pool).await?;
        sqlx::query("SELECT game_content_record_activation(encode($1,'hex')::uuid, encode($2,'hex')::uuid, 1, NULL, $3, $4, $5)")
            .bind(id(42).as_slice()).bind(id(43).as_slice()).bind(active.identity().server_artifact_digest().as_slice())
            .bind(active.identity().client_artifact_digest().as_slice()).bind(frame.as_slice()).execute(&h.pool).await?;
        // Seed a real carried backpack; the map coin is minted only by command 9 below.
        seed_backpack(&h, &owner, fence).await?;
        let mut admitted = deps.admitted;
        admitted.runtime_actor = Some(deps.actor);
        admitted.first_entry = FirstEntryOutcome::Positioned;
        admitted.item_fence = Some(fence);
        admitted.continuity.selected_capabilities =
            SelectedCapabilities::select(owner.offered_capabilities(), &[4, 6, 11, 15, 18, 31])
                .ok_or("selection")?;
        assert_eq!(
            admitted.continuity.selected_capabilities.as_slice(),
            &[4, 6, 11, 15, 18, 31]
        );
        assert_eq!(
            cells.index().lookup(
                cells.scope(),
                crate::content::LogicalCell { x: 1, y: 2, z: 7 }
            ),
            Ok(crate::content::CollisionClass::Walkable)
        );
        {
            let mut r = owner.runtime.lock().await;
            assert!(
                r.player_control_facts(deps.actor, admitted.game_session_id)
                    .is_ok()
            );
            assert_eq!(
                r.borrow_movement_position()
                    .read(deps.actor)
                    .map_err(debug)?
                    .context(),
                r.pinned_movement_context()
            );
        }
        if target_move {
            admitted.continuity.selected_capabilities = SelectedCapabilities::select(
                owner.offered_capabilities(),
                &[4, 6, 11, 13, 15, 18, 31, 64, 605],
            )
            .ok_or("target selection")?;
        }
        deps.bind_lease(fence).await?;
        owner
            .runtime
            .lock()
            .await
            .bind_attacker_lease(
                deps.actor,
                admitted.game_session_id,
                current.current_character_lease(),
            )
            .map_err(debug)?;
        if let Some(case) = movement_case {
            let result = match case {
                MovementCase::Snow { lose_ack } => {
                    snowbunny_live_step(&h, &owner, admitted, lose_ack, false).await
                }
                MovementCase::GhostSnow => {
                    snowbunny_live_step(&h, &owner, admitted, false, true).await
                }
                MovementCase::ProjectedHole => {
                    let moved =
                        crate::map::view::placement_key(pos(2, 1), 1).ok_or("hole placement")?;
                    let map = owner.bundle_map().ok_or("map")?;
                    let target = {
                        let runtime = owner.runtime.lock().await;
                        owner
                            .wire_position_frame(&runtime)
                            .and_then(|frame| frame.project(at(3, 1)))
                            .ok_or("target movement frame")?
                    };
                    let route = || async {
                        owner
                            .item_walk_route(
                                deps.actor,
                                admitted.game_session_id,
                                AutoWalkTarget::Cell(target),
                            )
                            .await
                            .map_err(|_| "no route")?
                            .ok_or("missing route")
                    };
                    use oteryn_protocol_oteryn::world_spatial::StepDirection::East;
                    assert_eq!(route().await?.steps.front(), Some(&East));
                    assert!(map.facts.transform_movement_item(moved, 594));
                    let route = route().await?;
                    assert!(!route.deferred && !route.steps.is_empty());
                    assert_ne!(
                        route.steps.front(),
                        Some(&East),
                        "the route cannot step onto the projected hole"
                    );
                    Ok(())
                }
                MovementCase::Party { icon_facts } => {
                    super::fresh_session_fixtures::publish_open_world_policy(&h).await?;
                    deps.initialize(&owner).await;
                    party_walkthrough(&owner, admitted, deps.actor, icon_facts).await
                }
            };
            drop(owner);
            drop(authority);
            drop(seal);
            let cleanup = h.cleanup().await;
            result?;
            return cleanup;
        }
        if let Some(expiry) = expire_pickup {
            deps.initialize(&owner).await;
            place(&owner, admitted, at(1, 4)).await?;
            let result = expire_map_pickup_after_mint(&h, &owner, admitted, expiry).await;
            drop(owner);
            drop(authority);
            drop(seal);
            let cleanup = h.cleanup().await;
            result?;
            return cleanup;
        }
        if target_move {
            assert!(owner.ensure_source_map_initialized().await);
            owner.states.loop_ground.invalidate();
            let target = {
                let runtime = owner.runtime.lock().await;
                owner
                    .wire_position_frame(&runtime)
                    .and_then(|frame| frame.project(at(1, 2)))
                    .ok_or("target movement frame")?
            };
            let holder = crate::gameplay_transport::fixture_checkout(
                owner.root.checkout_semantic_pass(),
            )
            .map_err(debug)?;
            let planned = crate::gameplay_transport::without_holder_wait(async {
                Ok(owner
                    .item_walk_route(
                        deps.actor,
                        admitted.game_session_id,
                        AutoWalkTarget::Cell(target),
                    )
                    .await)
            })
            .await;
            drop(holder);
            assert!(
                matches!(planned, Ok(Ok(Some(route))) if !route.steps.is_empty()),
                "a coordinate walk must plan while the unrelated Ground holder is occupied"
            );
            // The dropped pass returns its holder in the background.
            owner.root.await_ready().await.map_err(debug)?;
        }
        assert!(owner.ensure_source_map_initialized().await);
        let target = object(world.base().digest(), pos(1, 6), 0)?;
        let door = crate::map::view::placement_key(pos(1, 6), 1).ok_or("door placement")?;
        assert!(owner.bundle_map().is_some_and(|map| map.facts.doors().contains(door)));
        owner.states.loop_ground.invalidate();
        let holder = crate::gameplay_transport::fixture_checkout(
            owner.root.checkout_semantic_pass(),
        )
        .map_err(debug)?;
        let harvest = crate::gameplay_transport::without_holder_wait(async {
            Ok(owner
                .use_map_harvest_object(
                    deps.actor,
                    crate::gameplay_transport::connection::UseCommand {
                        game_session_id: admitted.game_session_id,
                        command_id: 1,
                        item_fence: admitted.item_fence,
                    },
                    &target,
                )
                .await)
        })
        .await;
        assert!(
            matches!(harvest, Ok(Ok(None))),
            "authored door uses its own receipt owner"
        );
        let route = crate::gameplay_transport::without_holder_wait(async {
            Ok(owner
                .item_walk_route(
                    deps.actor,
                    admitted.game_session_id,
                    AutoWalkTarget::Object(target),
                )
                .await)
        })
        .await;
        drop(holder);
        let route = match route {
            Ok(Ok(Some(route))) => route,
            _ => return Err("authored door route depends on unrelated ground holder".into()),
        };
        assert_eq!(
            route.steps.into_iter().collect::<Vec<_>>(),
            vec![oteryn_protocol_oteryn::world_spatial::StepDirection::South; 4]
        );
        let open = owner
            .item_walk_route(
                deps.actor,
                admitted.game_session_id,
                AutoWalkTarget::Object(object(world.base().digest(), pos(1, 6), 0)?),
            )
            .await
            .map_err(|()| "open route: path search failed")?
            .ok_or("open route: target or actor unavailable")?;
        assert_eq!(
            open.steps.into_iter().collect::<Vec<_>>(),
            vec![oteryn_protocol_oteryn::world_spatial::StepDirection::South; 4]
        );
        let target = object(world.base().digest(), pos(6, 1), 0)?;
        let route = owner
            .item_walk_route(
                deps.actor,
                admitted.game_session_id,
                AutoWalkTarget::Object(target.clone()),
            )
            .await
            .map_err(|()| "detour route")?
            .ok_or("route")?;
        assert!(route.steps.len() > 4, "wall forces a detour");
        let mut walked = route.expected.position();
        for step in route.steps {
            walked = next(walked, step);
            assert!(!(walked.x == 3 && walked.y <= 2));
        }
        assert_eq!(crate::movement::path_search::chebyshev(walked, at(6, 1)), 1);
        assert!(
            owner
                .item_walk_route(
                    deps.actor,
                    admitted.game_session_id,
                    AutoWalkTarget::Object(object(world.base().digest(), pos(12, 1), 0)?)
                )
                .await
                .is_err()
        );
        // Prepare the independent pickup's own holder and Character authority before
        // starting the walk. Both writers retain the same node and session fences.
        let independent_pickup = if target_move {
            None
        } else {
            let root = h.independent_root()?;
            assert!(root.maintain_ready_once().await?);
            let authority = root.open_character_authority(&seal).await.map_err(debug)?;
            Some((root, authority))
        };
        let (mut server, mut client) = tokio::io::duplex(1 << 20);
        let client_flow = async {
            let result = match &independent_pickup {
                Some((root, authority)) => {
                    client_scenario(
                        &mut client,
                        &owner,
                        root,
                        authority,
                        admitted,
                        world.base().digest(),
                    )
                    .await
                }
                None => super::target_move::client_scenario(&mut client, &owner, admitted).await,
            };
            client.shutdown().await?;
            result
        };
        let server_flow = serve_admitted(&mut server, admitted, &owner, IDLE_LIVENESS);
        // The wire owner and the independent pickup are different holder retry owners,
        // even though this fixture polls both futures on one task.
        let (end, result) = join_two(
            crate::durability::DurabilityRoot::with_holder_owner(server_flow),
            crate::durability::DurabilityRoot::with_holder_owner(client_flow),
        )
        .await;
        drop(independent_pickup);
        result?;
        assert!(
            matches!(end, ConnectionEnd::AdmittedThenDisconnected(_)),
            "{end:?}"
        );
        if target_move {
            let ConnectionEnd::AdmittedThenDisconnected(mut resumed) = end else {
                return Err("connection end".into());
            };
            resumed.continuity.selected_capabilities = SelectedCapabilities::select(
                owner.offered_capabilities(),
                &[4, 6, 13, 31],
            )
            .ok_or("without target capability")?;
            let before = owner
                .runtime
                .lock()
                .await
                .borrow_movement_position()
                .read(deps.actor)
                .map_err(debug)?;
            let (mut server, mut client) = tokio::io::duplex(1 << 20);
            let client_flow = async {
                let result = super::target_move::without_capability(&mut client, corpse_identity).await;
                client.shutdown().await?;
                result
            };
            let (end, result) = join_two(
                serve_admitted(&mut server, resumed, &owner, IDLE_LIVENESS),
                client_flow,
            )
            .await;
            result?;
            assert!(matches!(end, ConnectionEnd::AdmittedThenDisconnected(_)));
            assert_eq!(
                owner
                    .runtime
                    .lock()
                    .await
                    .borrow_movement_position()
                    .read(deps.actor)
                    .map_err(debug)?,
                before
            );
        }
        assert_eq!(owner.runtime.lock().await.bound_corpse(corpse_identity).ok_or("bound corpse")?.position.floor, 7);

        let bag = h
            .root
            .read_character_backpack(&authority, fence.character_id)
            .await?
            .ok_or("backpack")?;
        if !target_move {
            assert_eq!(
                bag.entries.len(),
                1,
                "far move committed exactly one map pickup"
            );
            assert_eq!(bag.entries[0].item.definition.production_key, COIN);
        }
        drop(owner);
        drop(authority);
        drop(seal);
        h.cleanup().await
    })
}

async fn expire_map_pickup_after_mint(
    harness: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
    expiry: PickupExpiry,
) -> TestResult {
    use crate::gameplay_transport::connection::ControlLossResult;
    use crate::gameplay_transport::loop_move::map_pickup::{
        EXPIRE_MAP_PICKUP_AFTER_MINT, MAP_MINT_ACK_LOST, MAP_MINT_RECEIPT_BUSY, MAP_MINT_ROLLBACK,
    };
    use crate::gameplay_transport::COMMAND_HOLDER_WINDOW;
    use std::{cell::RefCell, sync::Arc};
    use tokio::sync::Notify;

    let (mut server, mut client) = tokio::io::duplex(1 << 20);
    let barrier = Arc::new((Notify::new(), Notify::new()));
    let receipt_busy = Arc::new(Notify::new());
    let server_flow = async {
        let serve = DurabilityRoot::with_holder_owner(serve_admitted(
            &mut server,
            admitted,
            owner,
            IDLE_LIVENESS,
        ));
        let end = match expiry {
            PickupExpiry::AfterMint => EXPIRE_MAP_PICKUP_AFTER_MINT.scope((), serve).await,
            PickupExpiry::InlineMintMiss => {
                MAP_MINT_ROLLBACK.scope(
                    (),
                    MAP_MINT_ACK_LOST.scope(RefCell::new(Some(Arc::clone(&barrier))), serve),
                ).await
            }
            PickupExpiry::MintAckLost | PickupExpiry::MintRolledBack | PickupExpiry::MintRolledBackWithoutResume => {
                let observe_busy = MAP_MINT_RECEIPT_BUSY
                    .scope(
                        Arc::clone(&receipt_busy),
                        MAP_MINT_ACK_LOST.scope(RefCell::new(Some(Arc::clone(&barrier))), serve),
                    );
                if matches!(expiry, PickupExpiry::MintRolledBack | PickupExpiry::MintRolledBackWithoutResume) {
                    MAP_MINT_ROLLBACK.scope((), observe_busy).await
                } else {
                    observe_busy.await
                }
            }
        };
        drop(server);
        end
    };
    let client_barrier = &barrier;
    let client_receipt_busy = &receipt_busy;
    let client_flow = async move {
        let mut coin = None;
        loop {
            let frame = read(&mut client).await?;
            let envelope = decode_wire_envelope(&frame)?;
            if envelope.message_type() == MessageType::SnapshotChunk {
                for domain in decode_snapshot_chunk(envelope.payload())?.1 {
                    if domain.domain_id == 17 {
                        let map = oteryn_protocol_oteryn::world_map::decode_world_map_snapshot(
                            domain.payload,
                        )
                        .map_err(debug)?;
                        coin = map
                            .tiles
                            .iter()
                            .find(|tile| (tile.position.x, tile.position.y) == (1, 5))
                            .and_then(|tile| {
                                tile.items.iter().find_map(|item| match item.origin {
                                    oteryn_protocol_oteryn::world_map::MapOrigin::Handle(
                                        handle,
                                    ) => Some((handle, item.definition)),
                                    _ => None,
                                })
                            });
                    }
                }
            }
            if envelope.message_type() == MessageType::SnapshotCommit {
                break;
            }
        }
        let (handle, definition) = coin.ok_or("authored coin handle")?;
        let payload = encode_item_move_intent_for(
            &ItemMoveIntent {
                source: handle,
                destination: ItemMoveDestination::MainBackpack,
            },
            MOVE_SELECTION,
        )
        .map_err(debug)?;
        send(
            &mut client,
            1,
            oteryn_protocol_oteryn::item_view::COMMAND_TYPE_ITEM_MOVE_INTENT,
            &payload,
        )
        .await?;
        if matches!(expiry, PickupExpiry::InlineMintMiss) {
            tokio::time::timeout(Duration::from_secs(10), client_barrier.0.notified()).await?;
            super::maintain_ready(owner.root).await?;
            client_barrier.1.notify_one();
        } else if matches!(expiry, PickupExpiry::MintAckLost | PickupExpiry::MintRolledBack | PickupExpiry::MintRolledBackWithoutResume) {
            tokio::time::timeout(Duration::from_secs(10), client_barrier.0.notified()).await?;
            let holder =
                tokio::time::timeout(COMMAND_HOLDER_WINDOW, owner.root.issue_ready_semantic_pass())
                    .await??;
            let release_at = tokio::time::Instant::now() + COMMAND_HOLDER_WINDOW;
            client_barrier.1.notify_one();
            tokio::time::timeout_at(release_at, client_receipt_busy.notified()).await?;
            // Starting after MINT, a full command window outlasts the original deadline.
            // Return the holder before waiting for EOF or starting the replacement.
            tokio::time::sleep_until(release_at).await;
            holder.run(|_, _| Box::pin(async { Ok(()) })).await?;
        }
        let command_result = loop {
            let frame = match read(&mut client).await {
                Ok(frame) => frame,
                Err(error)
                    if error
                        .downcast_ref::<std::io::Error>()
                        .is_some_and(|error| error.kind() == std::io::ErrorKind::UnexpectedEof) =>
                {
                    break None;
                }
                Err(error) => return Err(error),
            };
            let envelope = decode_wire_envelope(&frame)?;
            if envelope.message_type() == MessageType::CommandResult {
                let reply = decode_command_result(envelope.payload())?;
                break Some((reply.command_id, reply.status, reply.payload.to_vec()));
            }
        };
        client.shutdown().await?;
        if matches!(expiry, PickupExpiry::InlineMintMiss) {
            let (ordinal, _, payload) = command_result.ok_or("confirmed MINT miss stranded the original ordinal")?;
            assert_eq!(ordinal, 1);
            assert_eq!(
                oteryn_protocol_oteryn::item_view::decode_item_move_result_for(&payload, MOVE_SELECTION)
                    .map_err(debug)?,
                ItemMoveOutcome::Rejected,
            );
            return Ok(definition);
        }
        if let Some(result) = command_result {
            return Err(format!("an issued pickup got a terminal result: {result:?}").into());
        }
        Ok(definition)
    };
    let (end, result) =
        tokio::time::timeout(Duration::from_secs(30), join_two(server_flow, client_flow)).await?;
    let definition = result?;
    assert!(
        matches!(end, ConnectionEnd::AdmittedThenDisconnected(_)),
        "{end:?}"
    );
    let ConnectionEnd::AdmittedThenDisconnected(lost) = end else {
        return Err("pickup connection end".into());
    };
    let command = crate::foundation::CommandRef::new(
        admitted.game_session_id,
        crate::foundation::CommandId::new(1).map_err(debug)?,
    );
    if matches!(expiry, PickupExpiry::InlineMintMiss) {
        assert!(owner.states.command_ingress.resumable(&lost));
        let origin = crate::map::view::placement_key(pos(1, 5), 1).ok_or("coin origin")?;
        assert_eq!(owner.states.loop_ground.pending_origin(origin), Some(None));
        let minted: i64 = sqlx::query_scalar("SELECT count(*) FROM game_map_item_mint_receipts")
            .fetch_one(&harness.pool).await?;
        assert_eq!(minted, 0);
        return Ok(());
    }
    assert!(owner.states.command_ingress.pending_reconciliation(command));
    let counts: (i64, i64) = sqlx::query_as(
        "SELECT (SELECT count(*) FROM game_map_item_mint_receipts mint JOIN
         game_item_ground_locations ground USING (item_instance_id)),
         (SELECT count(*) FROM game_item_loop_move_receipts)",
    )
    .fetch_one(&harness.pool)
    .await?;
    let rolled_back = matches!(expiry, PickupExpiry::MintRolledBack | PickupExpiry::MintRolledBackWithoutResume);
    if rolled_back {
        assert_eq!(counts, (0, 0), "the MINT and custody move both rolled back");
        let mints: i64 = sqlx::query_scalar("SELECT count(*) FROM game_map_item_mint_receipts")
            .fetch_one(&harness.pool)
            .await?;
        assert_eq!(mints, 0);
        let origin = crate::map::view::placement_key(pos(1, 5), 1).ok_or("coin origin")?;
        assert_eq!(owner.states.loop_ground.pending_origin(origin), Some(Some(command)));
    } else {
        assert_eq!(
            counts,
            (1, 0),
            "only the MINT committed and the coin is still on Ground"
        );
    }

    let (reference, wire, _) = owner
        .states
        .command_ingress
        .pending_use_receipt(lost.game_session_id, lost.item_fence)
        .flatten()
        .ok_or("original pickup receipt binding")?;
    assert_eq!(reference, command);
    owner.root.await_ready().await?;
    if matches!(expiry, PickupExpiry::MintRolledBackWithoutResume) {
        use crate::gameplay_transport::connection::GraceExpiryResult;
        use crate::gameplay_transport::loop_move::map_pickup::reconcile_ground_origins;
        let actor = lost.runtime_actor.ok_or("lost pickup actor")?;
        super::seed_control_loss(&harness.pool, &owner.runtime, actor, lost.game_session_id, -1).await?;
        assert_eq!(
            tokio::time::timeout(Duration::from_secs(30), owner.expire_control_loss(lost)).await?,
            GraceExpiryResult::Released,
        );
        let scope = lost.runtime_actor.ok_or("lost pickup actor")?.runtime_scope();
        let bundle = owner.bundle_map().ok_or("pickup map")?.overlay.base().digest();
        assert_eq!(reconcile_ground_origins(owner, scope, bundle).await.map_err(debug)?, Some(()));
        let origin = crate::map::view::placement_key(pos(1, 5), 1).ok_or("coin origin")?;
        assert_eq!(owner.states.loop_ground.pending_origin(origin), Some(None), "rolled-back origin must be released without resume");
        return Ok(());
    }
    // A pass that hit its deadline leaves the outcome unknown; the node asks again.
    let mut loss = ControlLossResult::Unknown;
    for _ in 0..5 {
        owner.root.await_ready().await?;
        loss = owner
            .lose_control_for_cause(lost, Duration::ZERO, None)
            .await;
        if loss != ControlLossResult::Unknown {
            break;
        }
    }
    assert_eq!(loss, ControlLossResult::Recorded);
    let (successor, reply) = super::item_mutation_receipt::resume_replay_move(
        owner,
        lost,
        command,
        &wire,
        lost.continuity.server_sequence,
    )
    .await?;
    assert!(!owner.states.command_ingress.pending_reconciliation(command));
    assert_eq!(
        successor.continuity.next_command_id,
        command.command_id().get() + 1
    );
    assert_eq!(
        oteryn_protocol_oteryn::item_view::decode_item_move_result_for(&reply, MOVE_SELECTION)
            .map_err(debug)?,
        ItemMoveOutcome::Rejected
    );
    if rolled_back {
        let origin = crate::map::view::placement_key(pos(1, 5), 1).ok_or("coin origin")?;
        assert_eq!(owner.states.loop_ground.pending_origin(origin), Some(None));
        let mut view = crate::gameplay_transport::world_map::SessionMapView::starting_after(
            successor.continuity.world_map_revision,
        );
        let mut items = crate::gameplay_transport::item_view::SessionItemView::resume(
            successor.continuity.item_view,
        );
        let actor = successor.runtime_actor.ok_or("resumed pickup actor")?;
        let update = owner.observe_world_map(actor, &mut view, &mut items)
            .await.ok_or("resumed map projection")?.map_err(debug)?;
        let Some(crate::gameplay_transport::world_map::MapUpdate::Snapshot(snapshot)) = update else {
            return Err("expected a rebuilt map snapshot".into());
        };
        let map = oteryn_protocol_oteryn::world_map::decode_world_map_snapshot(&snapshot.payload)
            .map_err(debug)?;
        let tile = map.tiles.iter().find(|tile| {
            (tile.position.x, tile.position.y, tile.position.floor) == (1, 5, 7)
        }).ok_or("original coin tile")?;
        assert_eq!(tile.items.iter().filter(|item| {
            item.definition == definition
                && matches!(item.origin, oteryn_protocol_oteryn::world_map::MapOrigin::Handle(_))
        }).count(), 1, "the original authored coin is visible and movable again");
    }
    Ok(())
}

async fn seed_backpack(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    fence: crate::durability::item_transfer::CurrentCharacterItemFence,
) -> TestResult {
    use crate::durability::item_mint::{
        GroundPlacement, ItemMintCause, ItemMintOutcome, ItemMintRequest, TypedDefinitionRef,
    };
    use crate::durability::item_transfer::{ItemTransferDestination, ItemTransferRequest};
    use crate::gameplay_transport::item_ref_admission::{NativeItemWeights, generation_item_facts};
    let native = owner
        .active_generation
        .and_then(|g| g.native_gameplay())
        .ok_or("native")?;
    let index = native.item_index().ok_or("index")?;
    let definition = crate::gameplay_transport::item_look::typed_definition(
        index,
        index
            .definition_ref("Item", BAG, "definition-r1")
            .ok_or("bag")?,
    )
    .ok_or("definition")?;
    let facts = generation_item_facts(native, &definition).map_err(debug)?;
    let mut mint = h
        .root
        .freeze_item_mint(
            owner.character,
            owner.holder,
            ItemMintRequest {
                cause: ItemMintCause::for_test(
                    owner.world_id,
                    owner.channel_id,
                    fence.scope_ownership_generation,
                    1,
                    1,
                    TypedDefinitionRef {
                        family: "LootTable".into(),
                        production_key: "fixture:autowalk".into(),
                        revision_ref: "definition-r1".into(),
                    },
                    "fixture:autowalk".into(),
                    0,
                ),
                item: definition,
                quantity: 1,
                ground: GroundPlacement {
                    spatial_position:
                        crate::durability::map_item_mint_audit::map_item_spatial_position(1, 1, -7),
                    corpse_ref: id(3).to_vec(),
                    map_revision: crate::map::overlay::map_revision(
                        owner.bundle_map().ok_or("map")?.overlay.base(),
                    ),
                    content_revision: "content-1".into(),
                    native_room_placement_context: vec![1],
                },
                content_revision: "content-1".into(),
                ruleset_revision: "ruleset-1".into(),
                sim_revision: "sim-1".into(),
            },
        )
        .await
        .map_err(debug)?;
    let permit = owner.optional_spell_lane_permit().await.ok_or("lane")?;
    let ItemMintOutcome::Committed(item) = h
        .root
        .commit_item_mint(&permit, owner.character, owner.holder, &mut mint)
        .await
        .map_err(debug)?
    else {
        return Err("mint".into());
    };
    let mut transfer = h
        .root
        .freeze_item_transfer(
            owner.character,
            owner.holder,
            fence,
            ItemTransferRequest {
                weight_generation_digest: native.source_digest(),
                command: crate::foundation::CommandRef::new(
                    fence.game_session_id,
                    crate::foundation::CommandId::new(900).map_err(debug)?,
                ),
                source_item_instance_id: item.item_instance_id,
                destination: ItemTransferDestination::ContainerSlot,
                item: facts,
                backpack: None,
                content_revision: "content-1".into(),
                ruleset_revision: "ruleset-1".into(),
                sim_revision: "sim-1".into(),
            },
            &NativeItemWeights(native),
        )
        .await
        .map_err(debug)?;
    h.root
        .commit_item_transfer(
            &permit,
            owner.character,
            owner.holder,
            fence,
            &mut transfer,
            &NativeItemWeights(native),
        )
        .await
        .map_err(debug)?;
    Ok(())
}

fn next(
    mut at: MovementLocalPosition,
    step: oteryn_protocol_oteryn::world_spatial::StepDirection,
) -> MovementLocalPosition {
    let (dx, dy) = step.delta();
    at.x += dx;
    at.y += dy;
    at
}

async fn client_scenario(
    client: &mut DuplexStream,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    pickup_root: &DurabilityRoot,
    pickup_authority: &ReconciledCharacterAuthority<'_, '_>,
    admitted: AdmittedSession,
    digest: [u8; 32],
) -> TestResult {
    let mut coin = None;
    let mut disappearing = None;
    loop {
        let frame = read(client).await?;
        let envelope = decode_wire_envelope(&frame)?;
        if envelope.message_type() == MessageType::SnapshotChunk {
            for domain in decode_snapshot_chunk(envelope.payload())?.1 {
                if domain.domain_id == 17 {
                    let map = oteryn_protocol_oteryn::world_map::decode_world_map_snapshot(
                        domain.payload,
                    )
                    .map_err(debug)?;
                    disappearing = map
                        .tiles
                        .iter()
                        .find(|tile| (tile.position.x, tile.position.y) == (7, 5))
                        .and_then(|tile| {
                            tile.items.iter().find_map(|item| match item.origin {
                                oteryn_protocol_oteryn::world_map::MapOrigin::Handle(handle) => {
                                    Some(handle)
                                }
                                _ => None,
                            })
                        });
                    coin = map
                        .tiles
                        .iter()
                        .find(|tile| (tile.position.x, tile.position.y) == (1, 5))
                        .and_then(|tile| {
                            tile.items.iter().find_map(|item| match item.origin {
                                oteryn_protocol_oteryn::world_map::MapOrigin::Handle(handle) => {
                                    Some(handle)
                                }
                                _ => None,
                            })
                        });
                }
            }
        }
        if envelope.message_type() == MessageType::SnapshotCommit {
            break;
        }
    }
    // Far USE walks around a wall and toggles the real map door.
    send(
        client,
        1,
        2,
        &encode_use_intent(&object(digest, pos(6, 1), 0)?).map_err(debug)?,
    )
    .await?;
    let (used, steps) = result(client, 1).await?;
    assert_eq!(
        oteryn_protocol_oteryn::world_object::decode_use_result(&used).map_err(debug)?,
        UseDisposition::Committed
    );
    assert!(steps > 4);
    // Far MOVE reaches the source then performs the actual fenced map MINT/TRANSFER.
    let payload = encode_item_move_intent_for(
        &ItemMoveIntent {
            source: coin.ok_or("coin handle")?,
            destination: ItemMoveDestination::MainBackpack,
        },
        MOVE_SELECTION,
    )
    .map_err(debug)?;
    send(client, 2, 9, &payload).await?;
    let (moved, steps) = result(client, 2).await?;
    assert_eq!(
        oteryn_protocol_oteryn::item_view::decode_item_move_result_for(&moved, MOVE_SELECTION)
            .map_err(debug)?,
        ItemMoveOutcome::Moved
    );
    assert!(steps > 0);
    // A client step replaces the queue after its first committed step. It runs through the
    // ordinary one-step buffer after the pending USE receives its terminal refusal.
    send(
        client,
        3,
        2,
        &encode_use_intent(&object(digest, pos(6, 1), 1)?).map_err(debug)?,
    )
    .await?;
    loop {
        let frame = read(client).await?;
        let envelope = decode_wire_envelope(&frame)?;
        if envelope.message_type() == MessageType::StateDelta
            && decode_state_delta(envelope.payload())?.domain_id == 1
        {
            break;
        }
        if envelope.message_type() == MessageType::CommandResult {
            let result = decode_command_result(envelope.payload())?;
            return Err(format!(
                "expected a walk step before command {} result {:?}",
                result.command_id, result.payload
            )
            .into());
        }
    }
    send(
        client,
        4,
        1,
        &oteryn_protocol_oteryn::world_spatial::encode_step_intent(
            oteryn_protocol_oteryn::world_spatial::StepDirection::West,
        ),
    )
    .await?;
    let (cancelled, extra) = result(client, 3).await?;
    assert_eq!(
        oteryn_protocol_oteryn::world_object::decode_use_result(&cancelled).map_err(debug)?,
        UseDisposition::TooFar
    );
    assert_eq!(extra, 0, "no queued step after client input");
    let _ = result(client, 4).await?;
    loop {
        let frame = read(client).await?;
        let envelope = decode_wire_envelope(&frame)?;
        if envelope.message_type() == MessageType::StateDelta
            && decode_state_delta(envelope.payload())?.domain_id == 1
        {
            break;
        }
    }
    // An unreachable target refuses without moving.
    send(
        client,
        5,
        2,
        &encode_use_intent(&object(digest, pos(12, 1), 0)?).map_err(debug)?,
    )
    .await?;
    let (refused, steps) = result(client, 5).await?;
    assert_eq!(steps, 0);
    assert_eq!(
        oteryn_protocol_oteryn::world_object::decode_use_result(&refused).map_err(debug)?,
        UseDisposition::TooFar
    );
    loop {
        let frame = read(client).await?;
        let envelope = decode_wire_envelope(&frame)?;
        if envelope.message_type() == MessageType::StateDelta {
            let delta = decode_state_delta(envelope.payload())?;
            if delta.domain_id == 23 {
                assert_eq!(
                    oteryn_protocol_oteryn::tutorial_notices::decode_tutorial_notice(delta.payload)
                        .map_err(debug)?,
                    oteryn_protocol_oteryn::tutorial_notices::TutorialNotice::StatusText(
                        "There is no way.".into()
                    )
                );
                break;
            }
        }
    }
    // A refused world action retains its ordinary 200 ms cooldown.
    tokio::time::sleep(Duration::from_millis(200)).await;
    // Teleport/forced relocation invalidates the position revision before the next step.
    send(
        client,
        6,
        2,
        &encode_use_intent(&object(digest, pos(6, 1), 1)?).map_err(debug)?,
    )
    .await?;
    first_step(client).await?;
    let before_relocation = owner
        .runtime
        .lock()
        .await
        .borrow_movement_position()
        .read(admitted.runtime_actor.ok_or("actor")?)
        .map_err(debug)?
        .position();
    place(
        owner,
        admitted,
        MovementLocalPosition {
            y: before_relocation.y + 1,
            ..before_relocation
        },
    )
    .await?;
    place(owner, admitted, before_relocation).await?;
    let cancelled = result_at_rest(client, 6, before_relocation).await?;
    assert_eq!(
        oteryn_protocol_oteryn::world_object::decode_use_result(&cancelled).map_err(debug)?,
        UseDisposition::TooFar
    );
    assert_eq!(
        owner
            .runtime
            .lock()
            .await
            .borrow_movement_position()
            .read(admitted.runtime_actor.ok_or("actor")?)
            .map_err(debug)?
            .position(),
        before_relocation
    );
    // An independent committed pickup removes the original source while this walk runs.
    // Its command is not retried against a replacement item; the existing route says STALE.
    let payload = encode_item_move_intent_for(
        &ItemMoveIntent {
            source: disappearing.ok_or("second coin handle")?,
            destination: ItemMoveDestination::MainBackpack,
        },
        MOVE_SELECTION,
    )
    .map_err(debug)?;
    send(client, 7, 9, &payload).await?;
    first_step(client).await?;
    send(client, 7, 9, &payload).await?; // same pending CommandId never starts a second action
    pick_origin(owner, pickup_root, pickup_authority, admitted, pos(7, 5)).await?;
    let (stale, steps) = result(client, 7).await?;
    assert!(steps > 0, "a duplicate does not cancel the pending walk");
    assert_eq!(
        oteryn_protocol_oteryn::item_view::decode_item_move_result_for(&stale, MOVE_SELECTION)
            .map_err(debug)?,
        ItemMoveOutcome::Stale
    );
    // Death cancels a queue even when the position itself has not changed.
    send(
        client,
        8,
        2,
        &encode_use_intent(&object(digest, pos(1, 6), 0)?).map_err(debug)?,
    )
    .await?;
    first_step(client).await?;
    let actor = admitted.runtime_actor.ok_or("actor")?;
    let cell = owner
        .runtime
        .lock()
        .await
        .borrow_movement_position()
        .read(actor)
        .map_err(debug)?
        .position();
    owner.states.spell_states.lock().await.deaths.push((
        actor,
        admitted.game_session_id,
        crate::gameplay_transport::actor_spell::PlayerDeath {
            public_cause: None,
            occurrence: crate::durability::character_death::PlayerDeathOccurrence::from_bytes(id(
                99,
            ))
            .map_err(debug)?,
            cell,
        },
    ));
    let (dead, steps) = result(client, 8).await?;
    assert_eq!(steps, 0);
    assert_eq!(
        oteryn_protocol_oteryn::world_object::decode_use_result(&dead).map_err(debug)?,
        UseDisposition::TooFar
    );
    client.shutdown().await?;
    Ok(())
}

async fn first_step(client: &mut DuplexStream) -> TestResult {
    loop {
        let frame = read(client).await?;
        let envelope = decode_wire_envelope(&frame)?;
        if envelope.message_type() == MessageType::StateDelta
            && decode_state_delta(envelope.payload())?.domain_id == 1
        {
            return Ok(());
        }
        if envelope.message_type() == MessageType::CommandResult {
            let result = decode_command_result(envelope.payload())?;
            return Err(format!(
                "expected a walk step before command {} result {:?}",
                result.command_id, result.payload
            )
            .into());
        }
    }
}

async fn pick_origin(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    root: &DurabilityRoot,
    authority: &ReconciledCharacterAuthority<'_, '_>,
    admitted: AdmittedSession,
    pos: TilePos,
) -> TestResult {
    use crate::durability::map_item_mint::{MapItemMintOutcome, MapItemMintRequest};
    use crate::gameplay_transport::item_ref_admission::generation_item_facts;
    let native = owner
        .active_generation
        .and_then(|g| g.native_gameplay())
        .ok_or("native")?;
    let index = native.item_index().ok_or("index")?;
    let definition = crate::gameplay_transport::item_look::typed_definition(
        index,
        index
            .definition_ref("Item", COIN, "definition-r1")
            .ok_or("coin")?,
    )
    .ok_or("definition")?;
    let item = generation_item_facts(native, &definition).map_err(debug)?;
    let fence = admitted.item_fence.ok_or("fence")?;
    let request = MapItemMintRequest {
        flat_crate: None,
        key_number: None,
        command: crate::foundation::CommandRef::new(
            admitted.game_session_id,
            crate::foundation::CommandId::new(901).map_err(debug)?,
        ),
        base_bundle_digest: owner.bundle_map().ok_or("map")?.overlay.base().digest(),
        placement_key: crate::map::view::placement_key(pos, 1).ok_or("key")?,
        reset_epoch: 0,
        item,
        quantity: 1,
        content_revision: format!(
            "sha256:{}",
            native
                .source_digest()
                .iter()
                .map(|byte| format!("{byte:02x}"))
                .collect::<String>()
        ),
        ruleset_revision: crate::interaction_chest_use::entry_chest::RULESET_REVISION.into(),
        sim_revision: crate::interaction_chest_use::entry_chest::SIM_REVISION.into(),
    };
    // The independent pickup shares the non-blocking durability holder with
    // served movement. Serialize its reservation preflight under the same lane.
    let permit = owner.optional_spell_lane_permit().await.ok_or("lane")?;
    // Movement's gating reads do not take the item lane. Retry their busy holder
    // under one existing command budget, retaining the same request and candidate.
    let retry = AdmissionRetryBudget::for_command(root);
    let mut candidate = retry
        .retry_unavailable(async || {
            root.freeze_map_item_mint(authority, owner.holder, fence, request.clone())
                .await
                .map_err(pickup_refusal)
        })
        .await
        .map_err(|error| format!("independent pickup freeze: {error:?}"))?;
    let committed = retry
        .retry_unavailable(async || {
            root.commit_map_item_mint(&permit, authority, owner.holder, fence, &mut candidate)
                .await
                .map_err(pickup_refusal)
        })
        .await
        .map_err(|error| format!("independent pickup commit: {error:?}"))?;
    assert!(matches!(committed, MapItemMintOutcome::Committed(_)));

    owner.states.loop_ground.invalidate();
    Ok(())
}

fn pickup_refusal(
    error: crate::durability::map_item_mint::MapItemMintError,
) -> crate::gameplay_transport::connection::AdmissionRefusal {
    use crate::durability::{DurabilityError, map_item_mint::MapItemMintError};
    use crate::gameplay_transport::connection::AdmissionRefusal;
    match error {
        MapItemMintError::Unavailable(DurabilityError::RootNotReady) => {
            AdmissionRefusal::Unavailable
        }
        _ => AdmissionRefusal::Rejected,
    }
}

async fn result_at_rest(
    client: &mut DuplexStream,
    id: u64,
    at: MovementLocalPosition,
) -> TestResult<Vec<u8>> {
    loop {
        let frame = read(client).await?;
        let envelope = decode_wire_envelope(&frame)?;
        if envelope.message_type() == MessageType::StateDelta {
            let delta = decode_state_delta(envelope.payload())?;
            if delta.domain_id == 1 {
                // The relocation's revision update is legitimate even after returning to the
                // same tile. Every observed position must stay at that tile after cancellation.
                let value = oteryn_protocol_oteryn::world_spatial_entities::decode_world_spatial_entities_delta_with_item_handles(delta.payload).map_err(debug)?;
                assert_eq!(
                    (
                        value.actor_position.x,
                        value.actor_position.y,
                        value.actor_position.floor
                    ),
                    (at.x, at.y, at.floor)
                );
            }
        }
        if envelope.message_type() == MessageType::CommandResult {
            let result = decode_command_result(envelope.payload())?;
            assert_eq!(result.command_id, id);
            return Ok(result.payload.to_vec());
        }
    }
}

async fn party_walkthrough(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
    actor: crate::foundation::ExactActorRef,
    icon_facts: bool,
) -> TestResult {
    use crate::foundation::{
        CharacterLease, GameSessionId, PartyMemberSnapshot, PartyPresence, PartySnapshot,
    };
    use oteryn_protocol_oteryn::world_spatial::{StepDirection, StepDisposition};
    {
        let mut runtime = owner.runtime.lock().await;
        let peer_session = GameSessionId::decode(&id(98)).map_err(debug)?;
        let reservation = runtime.reserve_fresh_session(peer_session).map_err(debug)?;
        let peer = runtime.commit_fresh_session(reservation).map_err(debug)?;
        runtime
            .initialize_pinned_test_position(peer, at(2, 1))
            .map_err(debug)?;
        let peer_character = crate::foundation::CharacterId::decode(&id(99)).map_err(debug)?;
        runtime
            .bind_attacker_lease(
                peer,
                peer_session,
                CharacterLease::new(peer_character, 1).map_err(debug)?,
            )
            .map_err(debug)?;
        let party = PartySnapshot {
            world: *admitted.world_id.as_bytes(),
            character: id(99),
            party_id: Some(id(97)),
            revision: Some(1),
            leader: Some(id(41)),
            shared_xp_enabled: false,
            members: [id(41), id(99)]
                .into_iter()
                .zip(1..)
                .map(|(character, invitation_order)| PartyMemberSnapshot {
                    character,
                    invitation_order,
                    presence_revision: 1,
                    presence: PartyPresence::Channel,
                    channel: Some(*admitted.channel_id.as_bytes()),
                })
                .collect(),
            observed_database_micros: 1,
        };
        if icon_facts {
            use crate::durability::world_party::{PartyIconFacts, PartyIconPlayer};
            use oteryn_gameplay_dispatch_core::gameplay_transport::party_skull::IconTurn;
            let binding = runtime.binding();
            let key = (binding.runtime_scope(), binding.scope_generation().get());
            let IconTurn::Read(read) = owner.states.party_icon_updates.icon_turn(key, id(41))
            else {
                return Err("party icon read turn".into());
            };
            let players = [
                PartySnapshot {
                    character: id(41),
                    ..party.clone()
                },
                party,
            ]
            .into_iter()
            .map(|party| {
                (
                    party.character,
                    PartyIconPlayer {
                        party,
                        level: None,
                        skull: 0,
                        pz_blocked: false,
                    },
                )
            })
            .collect();
            read.finish(PartyIconFacts {
                players,
                ..Default::default()
            });
        } else {
            runtime
                .project_world_party(peer, peer_session, party)
                .map_err(debug)?;
        }
    }
    assert_eq!(
        owner
            .observe_special_movement_policy(actor, admitted.game_session_id)
            .await
            .map_err(debug)?,
        Some(false)
    );
    let (outcome, _) = owner
        .ordinary_paced_step(
            actor,
            admitted.game_session_id,
            StepDirection::East,
            None,
            None,
        )
        .await;
    assert_eq!(
        outcome.disposition,
        StepDisposition::Moved,
        "party member outside PZ is walkable"
    );
    assert_eq!(
        owner
            .runtime
            .lock()
            .await
            .read_actor_position(actor)
            .map_err(debug)?
            .position(),
        at(2, 1)
    );
    Ok(())
}
