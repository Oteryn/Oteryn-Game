//! Tibia Tales is a journal of independent missions. Keep Kazzan and Arito on
//! one character to check the shared start and cumulative platinum. The other
//! native scenes use fresh players. Never seed Jack's Sea of Light prerequisite.
use super::classic_quests_fixtures::{install_positions, talk, talk_expecting};
use super::fixture::{Harness, debug, id, run};
use super::kill_reward_e2e_fixtures::scenario_thread::{run_with_stack, with_fixture};
use super::l6_world_pickups_fixtures::{ExpectedTeleport, ExpectedTile, NativeCrop};
use super::m39_bone_journey_fixtures::{carried, stage};
use super::{Dependencies, TestResult, prepare_current_session, reset};
use crate::foundation::{ChannelRuntimeV1, MovementLocalPosition};
use crate::gameplay_transport::connection::{
    FirstEntryOutcome, FreshAdmissionAuthority, UseCommand,
};
use crate::gameplay_transport::item_move::{LoopMove, LoopMoveResult, LoopTarget};
use crate::gameplay_transport::item_view::ItemKey;
use crate::gameplay_transport::spell_premium_coordinator::{
    SpellPremiumCoordinator, purchase_fixture,
};
use oteryn_gameplay_entities::content_adapters::NativeGameplayRuntimeExt;
use oteryn_gameplay_quests::quest::world_callbacks::Position;
use oteryn_protocol_oteryn::actor_spell::SpellTargetPosition;
use oteryn_protocol_oteryn::item_view::WorldTilePosition;
use oteryn_protocol_oteryn::npc_service::NpcIntentDisposition;
use oteryn_protocol_oteryn::world_object::{UseDisposition, UseIntent, UseTarget};
use oteryn_protocol_oteryn::world_spatial::StepDirection;
use std::sync::Arc;
use std::time::Instant;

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

fn case(name: &'static str, body: impl FnOnce() -> TestResult + Send + 'static) -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    let start = Instant::now();
    run_with_stack("tibia-tales", 256 << 20, body)?;
    eprintln!(
        "POSTGRES_CASE_COMPLETED {name} duration={:?}",
        start.elapsed()
    );
    Ok(())
}

#[test]
fn tibia_tales_shared_journal() -> TestResult {
    case("tibia_tales_shared_journal", || {
        for route in [Treaty::UmarFirst, Treaty::UbaidFirst, Treaty::Peace] {
            run(async move |admin| {
                reset();
                let h =
                    Harness::create_with_admission_seed(admin, "tibia_tales", true, false).await?;
                with_fixture(h, async |h| shared_journal(h, route).await).await
            })?;
        }
        Ok(())
    })
}

#[test]
fn tibia_tales_independent_missions() -> TestResult {
    case("tibia_tales_independent_missions", || {
        for (name, selector) in [
            ("qengine-rewards-tibia-tales-spider-cult", "spider-egg-"),
            (
                "qengine-rewards-tibia-tales-hallowed",
                "sanctify-grave-4208",
            ),
            (
                "qengine-rewards-tibia-tales-exterminator",
                "poison-slime-pool-31821",
            ),
            ("qengine-rewards-tibia-tales-booze", "fill-ale-bottle"),
            ("qengine-rewards-tibia-tales-outfox", "outfox-helmet"),
        ] {
            let target = super::tibia_tales_fixtures::physical_callbacks(selector)?
                .first()
                .and_then(|c| c.selector.position)
                .ok_or("mission target")?;
            super::quest_world_callbacks_fixtures::scenario(name, target, false)?;
        }
        Ok(())
    })
}

#[test]
fn tibia_tales_bone_and_crystal_rewards() -> TestResult {
    case("tibia_tales_bone_and_crystal_rewards", || {
        super::qengine_rewards_fixtures::scenario_on_large_stack("qengine-rewards-m39-bone")?;
        // Separate native scene for the final supported action at the crystal.
        super::qengine_rewards_fixtures::scenario_on_large_stack("qengine-rewards-m56-wax")
    })
}

#[derive(Clone, Copy)]
enum Treaty {
    UmarFirst,
    UbaidFirst,
    Peace,
}

async fn shared_journal(h: &Harness, route: Treaty) -> TestResult {
    prepare_current_session(h).await?;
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
    let mut owner = deps.owner(h, &authority);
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
    super::item_look_fixtures::seed_main_backpack(
        h,
        &[
            (bucket, 1),
            (&offering.item, 1),
            ("oteryn:item.tibia.i7533", 1),
        ],
    )
    .await?;
    let subtype = i16::from(callback.effects.pour_fluid.ok_or("water")?);
    let mut tx = h.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role = replica")
        .execute(&mut *tx)
        .await?;
    sqlx::query("INSERT INTO game_item_fluid_states SELECT item_instance_id,world_id,$2,minted_transaction_id FROM game_item_instances WHERE item_instance_id=encode($1,'hex')::uuid")
                .bind(id(71).as_slice()).bind(subtype).execute(&mut *tx).await?;

    tx.commit().await?;
    // Prepare Premium and externally acquired parchment, scimitar and water.
    let (consumer, clock, activation, _) = purchase_fixture::current(id(40));
    h.root
        .latch_premium_activation(
            &activation.activation_id,
            activation.switch_over_us,
            activation.switch_over_us + 60_000_000,
        )
        .await
        .map_err(debug)?;
    let premium = SpellPremiumCoordinator::new(
        consumer,
        Some(clock),
        Some(activation),
        Some(h.root.clone()),
    );
    owner.premium_coordinator = Some(&premium);
    owner.admit_progression_session(&mut admitted).await;
    owner.admit_quest_session(&admitted).await;
    owner.admit_premium(id(40), admitted.game_session_id);
    assert!(
        owner
            .session_premium_gate(admitted.game_session_id)
            .await
            .premium_current()
    );
    super::qd_world_fixtures::select_talk_capabilities(
        &owner,
        &mut admitted,
        &[3, 4, 6, 11, 15, 16, 18],
    )?;
    let at = |x, y| Position {
        x,
        y,
        floor: wall.position.floor,
    };
    let entrance = at(start.0, start.1);
    let [
        kazzan,
        melchior,
        umar,
        ubaid,
        arito,
        muhad,
        ratter,
        servant,
        joe,
    ] = install_positions(
        &owner,
        &admitted,
        [
            "oteryn:npc.kazzan",
            "oteryn:npc.melchior",
            "oteryn:npc.umar",
            "oteryn:npc.ubaid",
            "oteryn:npc.arito",
            "oteryn:npc.muhad",
            "oteryn:npc.corym_ratter",
            "oteryn:npc.corym_servant",
            "oteryn:npc.one_eyed_joe",
        ],
        [
            at(start.0 - 1, start.1 + 1),
            at(start.0, start.1 + 1),
            at(start.0 + 1, start.1 + 1),
            at(start.0 - 1, start.1 - 1),
            at(start.0 + 1, start.1 - 1),
            Position {
                x: landing.x + 1,
                ..landing
            },
            at(start.0 - 1, start.1 + 2),
            at(start.0, start.1 + 2),
            at(start.0 + 1, start.1 + 2),
        ],
    )
    .await?;
    let shared = "oteryn:quest-progress/quest/u8_1/tibia_tales/default_start";
    let treaty = "oteryn:quest-progress/quest/u8_1/tibia_tales/to_appease_the_mighty_quest";
    assert_eq!(stage(h, shared).await?, None);
    assert_eq!(carried(h, 3035).await?, 0);
    let mut op = 1000;
    let mut visits = vec![
        (kazzan, &["hi", "mission", "yes", "yes", "bye"][..], 1),
        (melchior, &["hi", "word of greeting", "bye"], 1),
    ];
    let marid = &["djanni'hah", "mission", "kazzan", "appeasement", "bye"][..];
    let efreet = &["djanni'hah", "mission", "kazzan", "bye"][..];
    match route {
        Treaty::UmarFirst => visits.extend([
            (umar, marid, 2),
            (kazzan, &["hi", "report", "bye"][..], 2),
            (ubaid, efreet, 3),
        ]),
        Treaty::UbaidFirst => visits.extend([(ubaid, efreet, 2), (umar, marid, 3)]),
        Treaty::Peace => visits.push((
            umar,
            &["djanni'hah", "mission", "kazzan", "peace", "bye"],
            3,
        )),
    }
    visits.push((kazzan, &["hi", "mission", "report", "bye"], 4));
    for (npc, words, expected) in visits {
        for &word in words {
            let disposition = if word == "report" {
                NpcIntentDisposition::Rejected
            } else {
                NpcIntentDisposition::Ok
            };
            talk_expecting(&mut owner, &admitted, npc, op, word, disposition).await?;
            op += 1;
        }
        assert_eq!(stage(h, treaty).await?, Some(expected));
        assert_eq!(carried(h, 3035).await?, if expected == 4 { 20 } else { 0 });
    }
    assert_eq!(stage(h, shared).await?, Some(1));
    if !matches!(route, Treaty::UmarFirst) {
        return Ok(());
    }
    let task = &callback
        .storage
        .iter()
        .find(|s| s.preserve)
        .ok_or("Arito stage")?
        .track;
    assert_eq!(stage(h, task).await?, None);
    for word in ["hi", "nomads", "yes", "bye"] {
        talk(&mut owner, &admitted, arito, op, word).await?;
        op += 1;
    }
    assert_eq!(stage(h, task).await?, Some(1));
    let fence = owner
        .current_quest_fence(admitted.game_session_id)
        .await
        .map_err(|()| "after referral")?
        .ok_or("current fence")?;
    let command = |command_id| UseCommand {
        game_session_id: admitted.game_session_id,
        command_id,
        item_fence: Some(fence.item_fence()),
    };
    let dropped = owner
        .move_loop_item(
            deps.actor,
            command(op),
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
    let outcome = owner
        .tame_mount(
            deps.actor,
            command(op + 1),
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

    assert_eq!(outcome.disposition, UseDisposition::Committed);
    assert_eq!(stage(h, task).await?, Some(1));
    assert_eq!(
        stage(
            h,
            "oteryn:quest-progress/quest/u8_1/tibia_tales/nomads_land_entrance_opened"
        )
        .await?,
        Some(1)
    );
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
    let landed = (wall.position.x, wall.position.y, region.0 + 1);
    assert_eq!(
        (position.x, position.y, position.floor),
        (
            i32::from(landed.0),
            i32::from(landed.1),
            i16::from(landed.2)
        )
    );
    // Advance the test owner clock across each paced step and the descent's stairhop.
    let mut directions =
        vec![StepDirection::North; usize::from(wall.position.y - portal.position.y - 1)];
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

    op += 2;
    for word in ["hi", "arito", "yes", "yes", "bye"] {
        talk(&mut owner, &admitted, muhad, op, word).await?;
        op += 1;
    }
    assert_eq!(stage(h, task).await?, Some(2));
    assert_eq!(
        stage(
            h,
            "oteryn:quest-progress/quest/u8_1/tibia_tales/aritos_task_door"
        )
        .await?,
        Some(1)
    );
    super::l6_native_signs_fixtures::relocate(
        &owner,
        deps.actor,
        admitted.game_session_id,
        entrance,
    )
    .await?;
    for word in ["hi", "yes", "acquitted"] {
        talk(&mut owner, &admitted, arito, op, word).await?;
        op += 1;
    }
    assert_eq!(stage(h, task).await?, Some(3));
    assert_eq!(stage(h, treaty).await?, Some(4));
    assert_eq!(stage(h, shared).await?, Some(1));
    // Kazzan and Arito pay 20 and 50 platinum respectively.
    assert_eq!(carried(h, 3035).await?, 20 + 50);
    // The paid stage leaves only Arito's ordinary answers, never a second payment.
    talk(&mut owner, &admitted, arito, op, "acquitted").await?;
    assert_eq!(carried(h, 3035).await?, 20 + 50);
    // Start two more branches while retaining the completed assignments.
    // NPCs are placed near the player as in classic_quests_fixtures.
    op += 1;
    talk(&mut owner, &admitted, arito, op, "bye").await?;
    let threats = "oteryn:quest-progress/quest/u11_50/hidden_threats/quest_line";
    for (npc, words, track, value) in [
        (ratter, &["hi", "help", "yes", "bye"][..], threats, 1),
        (
            servant,
            &["hi", "decreasing resources", "defy", "bye"],
            threats,
            2,
        ),
        (
            joe,
            &["hi", "mission", "yes", "yes"],
            "oteryn:quest-progress/quest/u10_70/the_cursed_crystal/questline",
            0,
        ),
    ] {
        for &word in words {
            op += 1;
            talk(&mut owner, &admitted, npc, op, word).await?;
        }
        assert_eq!(stage(h, track).await?, Some(value), "{track}");
    }
    assert_eq!(stage(h, task).await?, Some(3));
    assert_eq!(stage(h, treaty).await?, Some(4));
    assert_eq!(carried(h, 3035).await?, 20 + 50);
    Ok(())
}
