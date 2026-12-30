//! Chosen Outlaw Camp route through the shipped map, USE, STEP and the quest journal.
use super::fixture::{Harness, debug, id};
use super::outlaw_camp_treasure_fixtures::TREASURE_KEY;
use super::quest_world_callbacks_fixtures::wire;
use super::questpc8_authored_programmes_fixtures::use_target as use_object;
use super::{
    AdmittedSession, ComposedFreshAdmission, Dependencies, TestResult, prepare_current_session,
};
use crate::content::channel_content_pin::ChannelContentPin;
use crate::content::{CollisionClass, LogicalCell};
use crate::durability::{fresh_admission::FreshAdmissionStore, item_mint::TypedDefinitionRef};
use crate::foundation::ChannelRuntimeV1;
use crate::gameplay_transport::capabilities::SelectedCapabilities;
use crate::gameplay_transport::connection::{FirstEntryOutcome, FreshAdmissionAuthority};
use crate::gameplay_transport::item_ref_admission::NativeItemWeights;
use crate::gameplay_transport::quest_log::QuestLogLines;
use crate::map::{
    overlay::TilePos,
    view::{MapFacts, placement_key},
};
use oteryn_protocol_oteryn::quest_log::{
    COMMAND_TYPE_QUEST_LOG_QUERY, QuestLogQuery, QuestLogView, decode_quest_log,
    encode_quest_log_query,
};
use oteryn_protocol_oteryn::world_object::{
    MapUseTarget, UseDisposition, UseIntent, UseTarget, WorldObjectTarget, encode_item_use_intent,
};
use oteryn_protocol_oteryn::world_spatial::{StepDirection, StepDirection::*};
use std::collections::{BTreeMap, VecDeque};
use std::sync::Arc;
use std::time::{Duration, Instant};

const QUEST: &str = "oteryn:quest.the_outlaw_camp_quest";
const STAGE: &str = "oteryn:quest-progress/authored/outlaw-camp/stage";
const ENTRANCE: &str = "oteryn:quest-progress/authored/outlaw-camp/entrance";
const TREASURE: &str = "oteryn:quest-progress/quest/u6_4/outlaw_camp_quest";
const TERMINAL: &str = "oteryn:quest-callback/authored-outlaw-camp-s3-treasure";
const START: TilePos = TilePos {
    x: 32620,
    y: 32247,
    floor: -7,
};
const SURFACE_ENTRANCE: TilePos = TilePos {
    x: 32619,
    y: 32246,
    floor: -7,
};
const MINE: TilePos = TilePos {
    x: 32620,
    y: 32200,
    floor: -10,
};
const PASSAGE: TilePos = TilePos {
    x: 32620,
    y: 32199,
    floor: -10,
};
const CHEST: TilePos = TilePos {
    x: 32620,
    y: 32198,
    floor: -10,
};

#[test]
fn outlaw_camp_full_journey() -> TestResult {
    let Ok(admin) = std::env::var("OTERYN_TEST_POSTGRES_ADMIN_URL") else {
        return Ok(());
    };
    let started = Instant::now();
    super::kill_reward_e2e_fixtures::scenario_thread::run("outlaw-camp", move || {
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()?
            .block_on(journey(admin, false))
    })?;
    eprintln!(
        "POSTGRES_CASE_COMPLETED outlaw_camp_full_journey duration={:?}",
        started.elapsed()
    );
    Ok(())
}

#[test]
fn outlaw_camp_power_switches_commit_ground_custody_and_scene() -> TestResult {
    let Ok(admin) = std::env::var("OTERYN_TEST_POSTGRES_ADMIN_URL") else {
        return Ok(());
    };
    super::kill_reward_e2e_fixtures::scenario_thread::run("outlaw-camp-power", move || {
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()?
            .block_on(journey(admin, true))
    })?;
    eprintln!("POSTGRES_CASE_COMPLETED outlaw_camp_power_switches_commit_ground_custody_and_scene");
    Ok(())
}

async fn journey(admin: String, power_only: bool) -> TestResult {
    use oteryn_gameplay_quests::quest::{
        loader::load_embedded_quest_state, log::loader::load_embedded_quest_log,
    };
    let loaded = load_embedded_quest_state("content-1").map_err(debug)?;
    let catalogue = Arc::new(loaded.catalogue().clone());
    assert!(
        catalogue.transition(TERMINAL).is_some(),
        "Outlaw Camp terminal binding is absent"
    );
    let journal = load_embedded_quest_log(&loaded)?.content;
    let journal_index = u32::try_from(
        journal
            .active()
            .quests()
            .iter()
            .position(|q| q.key == QUEST)
            .ok_or("canonical Outlaw Treasure journal")?,
    )?;
    let log = QuestLogLines::new(journal).ok_or("quest log bounds")?;
    let h = Harness::create_with_admission_seed(admin, "outlaw_camp_journey", false, false).await?;
    let request = prepare_current_session(&h).await?;
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let mut deps = Dependencies::new()?;
    let mut admitted = deps.admitted;
    let (controller, activated) = super::death_ml_loss_composed::production_generation_with_pin(
        admitted.world_id,
        "content-1",
    )?;
    let generation = controller.active().ok_or("active generation")?;
    let native = generation.native_gameplay().ok_or("native gameplay")?;
    // The World compiler loads all floors in the region; the exact anchors
    // and passability are checked below by the live claims and movement.
    let world = super::source_world_crop::compiled_region(START, START, START, native)?;
    let claims = crate::content::world_reward_claims::bind_embedded_reward_claims(
        world.base().as_ref(),
        &|_| true,
    )?;
    let cells = world
        .movement_cells(activated.qualified_room().movement_cells())
        .map_err(debug)?;
    let server_digest = generation.identity().server_artifact_digest();
    let client_digest = generation.identity().client_artifact_digest();
    let frame = world.frame_binding_digest(admitted.world_id);
    let start = crate::content::NativeEntryStart {
        x: i32::from(START.x),
        y: i32::from(START.y),
        floor: -i16::from(START.floor),
    };
    deps.combat_room = Some(
        activated
            .qualified_room()
            .bundle_view(cells.clone(), frame, world.map_revision_digest(), start)
            .ok_or("Outlaw Camp bundle room")?,
    );
    let pin = ChannelContentPin::from_activation(
        admitted.world_id,
        1,
        server_digest,
        client_digest,
        frame,
        world.map_revision_digest(),
        (start.x, start.y, start.floor),
    );
    let mut runtime = ChannelRuntimeV1::from_committed_assignment(
        admitted.world_id,
        admitted.channel_id,
        crate::foundation::NodeId::decode(&id(1)).map_err(debug)?,
        1,
        1,
        1,
        "runtime-scope-assignment:1",
        2,
        pin,
    )
    .map_err(debug)?;
    let reservation = runtime
        .reserve_fresh_session(admitted.game_session_id)
        .map_err(debug)?;
    deps.actor = runtime.commit_fresh_session(reservation).map_err(debug)?;
    runtime
        .initialize_first_entry_position(deps.actor)
        .map_err(debug)?;
    let current = FreshAdmissionStore::from_root(h.root.clone())
        .current_session_at(admitted.game_session_id)
        .await?
        .0;
    runtime
        .bind_attacker_lease(
            deps.actor,
            admitted.game_session_id,
            current.current_character_lease(),
        )
        .map_err(debug)?;
    deps.runtime = tokio::sync::Mutex::new(runtime);
    let fence = crate::gameplay_transport::item_fence_of(current).ok_or("item fence")?;
    sqlx::query("INSERT INTO game_control_scope_grants VALUES (session_user, encode($1,'hex')::uuid, encode($2,'hex')::uuid, 4)")
        .bind(id(42).as_slice()).bind(id(43).as_slice()).execute(&h.pool).await?;
    sqlx::query("SELECT game_content_record_activation(encode($1,'hex')::uuid, encode($2,'hex')::uuid, 1, NULL, $3, $4, $5)")
        .bind(id(42).as_slice()).bind(id(43).as_slice()).bind(server_digest.as_slice())
        .bind(client_digest.as_slice()).bind(frame.as_slice()).execute(&h.pool).await?;
    h.root
        .initialize_admission_equipment(
            &authority,
            &h.node,
            &fence,
            server_digest,
            request.operation(),
        )
        .await
        .map_err(debug)?;
    h.root
        .grant_starter_items(
            &authority,
            &h.node,
            &fence,
            &NativeItemWeights(native),
            &crate::durability::starter_grant::StarterTemplate {
                definition: TypedDefinitionRef {
                    family: "Item".into(),
                    production_key: "oteryn:item.tibia.i2854".into(),
                    revision_ref: "definition-r1".into(),
                },
                ..crate::durability::starter_grant::StarterTemplate::main()
            },
        )
        .await
        .map_err(debug)?;
    admitted.runtime_actor = Some(deps.actor);
    admitted.first_entry = FirstEntryOutcome::Positioned;
    admitted.item_fence = Some(fence);

    let mut owner = deps.owner(&h, &authority);
    owner.active_generation = Some(generation);
    owner.quest_catalogue = Some(Arc::clone(&catalogue));
    owner.quest_log_content = Some(log.clone());
    owner.movement_cells = (&cells).into();
    admitted.continuity.selected_capabilities =
        SelectedCapabilities::select(owner.offered_capabilities(), &[4, 6, 11, 13, 15, 16, 18])
            .ok_or("journey capabilities")?;
    owner.admit_progression_session(&mut admitted).await;
    deps.initialize(&owner).await;
    owner.admit_quest_session(&admitted).await;
    super::questpc8_magic_sword_fixtures::raise_level(&owner, &admitted, 45, 201).await?;
    assert_snapshot(&h, &owner, &admitted, &[], (0, 0, false)).await?;

    if power_only {
        return power_switches(&mut owner, &mut admitted, power_only).await;
    }

    for number in [3301, 3302, 3303] {
        let claim = format!("oteryn:reward-claim.quest.key.id{number}");
        let [placement] = claims
            .served
            .iter()
            .find(|entry| entry.key.as_str() == claim)
            .ok_or_else(|| format!("missing production World claim {number}"))?
            .placements
            .as_slice()
        else {
            return Err(format!("ambiguous key placement {number}").into());
        };
        let (cell, _) = crate::map::view::placement_of(placement.bundle_placement_key)
            .ok_or("key source coordinates")?;
        let path = surface_path(&owner, actor_cell(&owner, &admitted).await?, cell, true)?;
        for direction in path {
            step(&mut owner, &mut admitted, direction).await?;
        }
        let target = target(&owner, placement.bundle_placement_key)?;
        let command = admitted.continuity.next_command_id;
        assert_eq!(
            use_object(&mut owner, &mut admitted, command, &target).await?,
            UseDisposition::Committed
        );
        let keys = match number {
            3301 => &[3301][..],
            3302 => &[3301, 3302][..],
            _ => &[3301, 3302, 3303][..],
        };
        assert_snapshot(
            &h,
            &owner,
            &admitted,
            keys,
            (i64::from(number == 3303), 0, false),
        )
        .await?;
    }

    let keys = [3301, 3302, 3303];
    let path = surface_path(
        &owner,
        actor_cell(&owner, &admitted).await?,
        SURFACE_ENTRANCE,
        false,
    )?;
    for direction in path {
        step(&mut owner, &mut admitted, direction).await?;
    }
    assert_eq!(
        actor_cell(&owner, &admitted).await?,
        MINE,
        "the guarded entrance reaches the mine"
    );
    assert_snapshot(&h, &owner, &admitted, &keys, (1, 1, false)).await?;

    let door = target(
        &owner,
        placement_key(PASSAGE, 1).ok_or("passage placement")?,
    )?;
    let command = admitted.continuity.next_command_id;
    assert_eq!(
        use_object(&mut owner, &mut admitted, command, &door).await?,
        UseDisposition::Locked
    );
    assert_snapshot(&h, &owner, &admitted, &keys, (1, 1, false)).await?;
    let oven = super::quest_world_callbacks_fixtures::callback("outlaw-camp-oven")?;
    assert_eq!(
        use_lever(&mut owner, &mut admitted, &oven).await?,
        UseDisposition::Committed,
    );
    let claim = claims
        .served
        .iter()
        .find(|entry| entry.key.as_str() == "oteryn:reward-claim.quest.key.id3304")
        .ok_or("production key 3304 claim")?;
    let [placement] = claim.placements.as_slice() else {
        return Err("key 3304 placement".into());
    };
    let (key_cell, _) = crate::map::view::placement_of(placement.bundle_placement_key)
        .ok_or("key 3304 coordinates")?;
    position_actor(
        &owner,
        &admitted,
        TilePos {
            y: key_cell.y + 1,
            ..key_cell
        },
    )
    .await?;
    let key = target(&owner, placement.bundle_placement_key)?;
    let command = admitted.continuity.next_command_id;
    assert_eq!(
        use_object(&mut owner, &mut admitted, command, &key).await?,
        UseDisposition::Committed
    );
    power_switches(&mut owner, &mut admitted, power_only).await?;
    position_actor(&owner, &admitted, MINE).await?;
    let keys = [3301, 3302, 3303, 3304];
    unlock(&mut owner, &mut admitted, door).await?;
    assert_snapshot(&h, &owner, &admitted, &keys, (1, 1, false)).await?;
    step(&mut owner, &mut admitted, North).await?;
    assert_eq!(actor_cell(&owner, &admitted).await?, PASSAGE);
    assert_snapshot(&h, &owner, &admitted, &keys, (2, 1, false)).await?;

    let chest = target(&owner, placement_key(CHEST, 2).ok_or("treasure placement")?)?;
    let command = admitted.continuity.next_command_id;
    assert_eq!(
        use_object(&mut owner, &mut admitted, command, &chest).await?,
        UseDisposition::Committed
    );
    assert_snapshot(&h, &owner, &admitted, &keys, (3, 1, true)).await?;
    let commands = std::mem::take(
        &mut Arc::get_mut(&mut owner.states)
            .ok_or("isolated Outlaw owner state")?
            .command_ingress,
    );
    drop(owner);

    // Reload the durable quest copy while retaining the Channel's command stream.
    // The reconnecting client resends the original command after losing its reply.
    let mut reconnect = deps.owner(&h, &authority);
    reconnect.active_generation = Some(generation);
    reconnect.quest_catalogue = Some(catalogue);
    reconnect.quest_log_content = Some(log);
    reconnect.movement_cells = (&cells).into();
    Arc::get_mut(&mut reconnect.states)
        .ok_or("isolated Outlaw reconnect state")?
        .command_ingress = commands;
    reconnect.admit_progression_session(&mut admitted).await;
    deps.initialize(&reconnect).await;
    reconnect.admit_quest_session(&admitted).await;
    assert_eq!(
        use_object(&mut reconnect, &mut admitted, command, &chest).await?,
        UseDisposition::Committed
    );
    assert_snapshot(&h, &reconnect, &admitted, &keys, (3, 1, true)).await?;
    let fresh_command = admitted.continuity.next_command_id;
    assert_eq!(
        use_object(&mut reconnect, &mut admitted, fresh_command, &chest).await?,
        UseDisposition::Rejected
    );
    assert_snapshot(&h, &reconnect, &admitted, &keys, (3, 1, true)).await?;

    let cmd = admitted.continuity.next_command_id;
    let result = wire(
        &reconnect,
        &mut admitted,
        cmd,
        COMMAND_TYPE_QUEST_LOG_QUERY,
        encode_quest_log_query(&QuestLogQuery::ListOnly).map_err(debug)?,
    )
    .await?;
    let Some(QuestLogView::List(entries)) = decode_quest_log(&result).map_err(debug)?.view else {
        return Err("expected Quest Log list".into());
    };
    assert!(
        entries
            .iter()
            .any(|entry| entry.quest_index == journal_index && entry.completed)
    );
    Ok(())
}

fn scene_cell(position: oteryn_gameplay_quests::quest::world_callbacks::Position) -> TilePos {
    TilePos {
        x: position.x,
        y: position.y,
        floor: position.floor,
    }
}

async fn position_actor(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &AdmittedSession,
    cell: TilePos,
) -> TestResult {
    super::qengine_kill_stories_fixtures::move_actor(
        owner,
        admitted.runtime_actor.ok_or("positioned actor")?,
        crate::foundation::MovementLocalPosition {
            x: i32::from(cell.x),
            y: i32::from(cell.y),
            floor: -i16::from(cell.floor),
        },
    )
    .await
}

async fn use_lever(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    callback: &oteryn_gameplay_quests::quest::world_callbacks::Callback,
) -> TestResult<UseDisposition> {
    let selector = callback
        .selector
        .native
        .as_ref()
        .ok_or("source lever selector")?;
    let cell = scene_cell(selector.position);
    let approach = TilePos {
        x: cell.x + 1,
        ..cell
    };
    if actor_cell(owner, admitted).await? != approach {
        position_actor(owner, admitted, approach).await?;
    }
    let target = target(
        owner,
        placement_key(cell, selector.ordinal).ok_or("lever placement")?,
    )?;
    let command = admitted.continuity.next_command_id;
    use_object(owner, admitted, command, &target).await
}

async fn power_switches(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    retry: bool,
) -> TestResult {
    use crate::gameplay_transport::{
        connection::UseCommand,
        item_move::LoopMoveResult,
        item_view::ItemKey,
        loop_move::{SourceItemOrigin, relocate_source_item},
    };
    use oteryn_gameplay_quests::quest::world_callbacks::Offering;
    let switch = super::quest_world_callbacks_fixtures::callback("outlaw-camp-power-switch")?;
    let burn = super::quest_world_callbacks_fixtures::callback("outlaw-camp-power-burn")?;
    let switch_scene = switch.effects.scene.as_ref().ok_or("switch scene")?;
    let burn_scene = burn.effects.scene.as_ref().ok_or("burn scene")?;
    let transfer = switch_scene.ground_move.as_ref().ok_or("ring movement")?;
    let ring = burn.offerings.first().ok_or("ring offering")?;
    let fence = admitted.item_fence.ok_or("item fence")?;
    if switch_scene.idle_turn {
        // Without the ring the switch only turns, and it turns back.
        for _ in 0..2 {
            assert_eq!(
                use_lever(owner, admitted, &switch).await?,
                UseDisposition::Committed
            );
        }
    } else {
        assert_eq!(
            use_lever(owner, admitted, &switch).await?,
            UseDisposition::Rejected
        );
    }
    super::quest_world_callbacks_fixtures::offering(
        owner,
        fence,
        &Offering {
            position: transfer.from,
            item: ring.item.clone(),
            count: ring.count,
        },
        1,
    )
    .await?;
    owner.states.loop_ground.invalidate();
    let source = owner
        .root
        .read_item_loop_ground_for_scope(fence.runtime_scope)
        .await?;
    let [source] = source.as_slice() else {
        return Err("one placed Power Ring".into());
    };
    assert_eq!(
        use_lever(owner, admitted, &switch).await?,
        UseDisposition::Committed
    );
    let moved = owner
        .root
        .read_item_loop_ground_for_scope(fence.runtime_scope)
        .await?;
    let [moved] = moved.as_slice() else {
        return Err("one moved Power Ring".into());
    };
    assert_eq!(moved.item.item_instance_id, source.item.item_instance_id);
    assert_eq!(moved.item.ground.spatial_position, spatial(transfer.to));
    let count_visuals = |owner: &ComposedFreshAdmission<'_, '_, '_>| {
        owner
            .observe_movement_effects(0)
            .iter()
            .filter(|(_, at, effect)| {
                (at.x, at.y, at.floor, *effect)
                    == (transfer.from.x, transfer.from.y, transfer.from.floor, 11)
            })
            .count()
    };
    assert_eq!(count_visuals(owner), 1);
    if retry && burn_scene.idle_turn {
        let selector = burn.selector.native.as_ref().ok_or("burn selector")?;
        let key = placement_key(scene_cell(selector.position), selector.ordinal)
            .ok_or("burn placement")?;
        let stale = target(owner, key)?;
        assert_eq!(
            use_lever(owner, admitted, &burn).await?,
            UseDisposition::Committed
        );
        let command = admitted.continuity.next_command_id;
        assert_eq!(
            use_object(owner, admitted, command, &stale).await?,
            UseDisposition::StaleState
        );
        assert_eq!(
            use_lever(owner, admitted, &burn).await?,
            UseDisposition::Committed
        );
        let ground = owner
            .root
            .read_item_loop_ground_for_scope(fence.runtime_scope)
            .await?;
        assert_eq!(ground.len(), 1);
        assert_eq!(
            ground[0].item.item_instance_id,
            source.item.item_instance_id
        );
        assert_eq!(count_visuals(owner), 1);
    } else if !burn_scene.idle_turn {
        assert_eq!(
            use_lever(owner, admitted, &burn).await?,
            UseDisposition::Rejected
        );
    }
    // Materialize the captured barrel through the ordinary map MOVE, then
    // position it on the plate through the fenced Ground owner for this scenario.
    let origin = TilePos {
        x: 32662,
        y: 32198,
        floor: -7,
    };
    let adjacent = TilePos {
        x: origin.x + 1,
        ..origin
    };
    position_actor(owner, admitted, adjacent).await?;
    let map = owner.bundle_map().ok_or("native World")?;
    let actor = admitted.runtime_actor.ok_or("journey actor")?;
    let permit = owner
        .optional_spell_lane_permit()
        .await
        .ok_or("Ground owner lane")?;
    let command = |command_id| UseCommand {
        game_session_id: admitted.game_session_id,
        command_id,
        item_fence: Some(fence),
    };
    let result = relocate_source_item(
        owner,
        &permit,
        actor,
        command(2000),
        ItemKey::MapBase {
            bundle_digest: map.overlay.base().digest(),
            placement_key: placement_key(origin, 1).ok_or("barrel placement")?,
            reset_epoch: owner.reset_epoch,
        },
        // The barrel tile has no door state, so its door revision reads as zero.
        SourceItemOrigin::Door {
            tile: origin,
            key: placement_key(origin, 1).ok_or("barrel placement")?,
            revision: 0,
        },
        adjacent,
    )
    .await
    .map_err(|_| "source relocation control lost")?;
    assert!(matches!(result, LoopMoveResult::Committed), "{result:?}");
    let ground = owner
        .root
        .read_item_loop_ground_for_scope(fence.runtime_scope)
        .await?;
    let requirement = &burn.world_requirements[0];
    let barrel = ground
        .iter()
        .find(|row| {
            row.item.definition.production_key
                == requirement
                    .ground_stack
                    .as_ref()
                    .and_then(|stack| stack.first())
                    .map_or("", |item| item.item.as_str())
        })
        .ok_or("live Ground barrel")?;
    let native = owner
        .active_generation
        .and_then(|generation| generation.native_gameplay())
        .ok_or("native Item authority")?;
    use crate::durability::item_loop_move::{LoopDestination, LoopGround, LoopMoveRequest};
    let ground = &barrel.item.ground;
    let receipt = owner
        .root
        .commit_item_loop_move(
            &permit,
            owner.character,
            owner.holder,
            &fence,
            crate::foundation::CommandRef::new(
                admitted.game_session_id,
                crate::foundation::CommandId::new(2001).map_err(debug)?,
            ),
            &NativeItemWeights(native),
            LoopMoveRequest {
                item: barrel.item.item_instance_id,
                count: None,
                pickup_cell: Some(ground.spatial_position.clone()),
                destination: LoopDestination::Ground(LoopGround {
                    spatial_position: spatial(requirement.position),
                    map_revision: ground.map_revision.clone(),
                    content_revision: ground.content_revision.clone(),
                    placement_context: ground.native_room_placement_context.clone(),
                }),
            },
        )
        .await?;
    assert!(receipt.is_ok(), "barrel placement: {receipt:?}");
    drop(permit);
    owner.states.loop_ground.invalidate();

    if retry {
        // Fixing the barrel alone must not restore the spent attempt.
        for _ in 0..2 {
            assert_eq!(
                use_lever(owner, admitted, &burn).await?,
                UseDisposition::Committed
            );
        }
        let retained = owner
            .root
            .read_item_loop_ground_for_scope(fence.runtime_scope)
            .await?;
        assert_eq!(retained.len(), 2);
        assert!(
            retained
                .iter()
                .any(|row| row.item.item_instance_id == source.item.item_instance_id)
        );
        super::quest_world_callbacks_fixtures::offering(
            owner,
            fence,
            &Offering {
                position: transfer.from,
                item: ring.item.clone(),
                count: ring.count,
            },
            2,
        )
        .await?;
        owner.states.loop_ground.invalidate();
        for _ in 0..2 {
            assert_eq!(
                use_lever(owner, admitted, &switch).await?,
                UseDisposition::Committed
            );
        }
        let moved = owner
            .root
            .read_item_loop_ground_for_scope(fence.runtime_scope)
            .await?;
        assert_eq!(
            moved
                .iter()
                .filter(|row| row.item.ground.spatial_position == spatial(transfer.to))
                .count(),
            2
        );
        assert_eq!(count_visuals(owner), 2);
    }
    assert_eq!(
        use_lever(owner, admitted, &burn).await?,
        UseDisposition::Committed
    );
    let ground = owner
        .root
        .read_item_loop_ground_for_scope(fence.runtime_scope)
        .await?;
    let [barrel] = ground.as_slice() else {
        return Err("only the retained barrel remains".into());
    };
    assert_eq!(
        barrel.item.ground.spatial_position,
        spatial(burn.world_requirements[0].position)
    );
    let map = owner.bundle_map().ok_or("native World")?;
    for edit in switch_scene.open.iter().chain(&burn_scene.open) {
        let cell = scene_cell(edit.position);
        if edit.remove.is_none()
            && let Some(appearance) = edit.create
        {
            assert_eq!(
                map.facts
                    .movement_items(cell)
                    .iter()
                    .filter(|entry| entry.facts.appearance_id == appearance)
                    .count(),
                1,
                "the burn publishes exactly one field at {cell:?}",
            );
        }
        if let Some(appearance) = edit.remove {
            let base = map
                .overlay
                .base()
                .tile(cell.x, cell.y, cell.floor)
                .ok_or("scene edit tile")?;
            assert!(
                !base
                    .ids()
                    .iter()
                    .zip(base.depths())
                    .filter(|(_, depth)| **depth == 0)
                    .enumerate()
                    .any(|(ordinal, (id, _))| {
                        let Ok(ordinal) = u8::try_from(ordinal) else {
                            return false;
                        };
                        let Some(key) = placement_key(cell, ordinal) else {
                            return false;
                        };
                        map.facts
                            .base_entry(cell, ordinal, *id)
                            .is_some_and(|facts| {
                                facts.appearance_id == appearance && !map.facts.base_hidden(key)
                            })
                    })
            );
        }
    }
    Ok(())
}

fn spatial(position: oteryn_gameplay_quests::quest::world_callbacks::Position) -> Vec<u8> {
    crate::durability::map_item_mint_audit::map_item_spatial_position(
        position.x,
        position.y,
        position.floor,
    )
}

async fn actor_cell(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &AdmittedSession,
) -> TestResult<TilePos> {
    let cell = owner
        .runtime
        .lock()
        .await
        .read_actor_position(admitted.runtime_actor.ok_or("journey actor")?)
        .map_err(debug)?
        .position();
    Ok(TilePos {
        x: cell.x.try_into()?,
        y: cell.y.try_into()?,
        floor: (-cell.floor).try_into()?,
    })
}

fn surface_path(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    start: TilePos,
    goal: TilePos,
    adjacent: bool,
) -> TestResult<Vec<StepDirection>> {
    let cells = owner.effective_movement_cells();
    let mut parents = BTreeMap::from([(start, (start, North))]);
    let mut pending = VecDeque::from([start]);
    while let Some(cell) = pending.pop_front() {
        if cell == goal || adjacent && cell.x.abs_diff(goal.x) <= 1 && cell.y.abs_diff(goal.y) <= 1
        {
            let mut path = Vec::new();
            let mut current = cell;
            while current != start {
                let (parent, direction) = parents[&current];
                path.push(direction);
                current = parent;
            }
            path.reverse();
            return Ok(path);
        }
        for direction in [North, East, South, West] {
            let (dx, dy) = direction.delta();
            let x = i32::from(cell.x) + dx;
            let y = i32::from(cell.y) + dy;
            if !(32595..=32665).contains(&x) || !(32225..=32265).contains(&y) {
                continue;
            }
            let next = TilePos {
                x: x.try_into()?,
                y: y.try_into()?,
                floor: start.floor,
            };
            if adjacent && next == SURFACE_ENTRANCE {
                continue;
            }
            let logical = LogicalCell {
                x,
                y,
                z: -i32::from(next.floor),
            };
            if !matches!(
                cells.index().lookup(cells.scope(), logical),
                Ok(CollisionClass::Walkable)
            ) {
                continue;
            }
            if let std::collections::btree_map::Entry::Vacant(entry) = parents.entry(next) {
                entry.insert((cell, direction));
                pending.push_back(next);
            }
        }
    }
    Err(format!("no surface route from {start:?} to {goal:?}").into())
}

async fn step(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    direction: StepDirection,
) -> TestResult {
    let command = admitted.continuity.next_command_id;
    super::questpc8_authored_programmes_fixtures::step(owner, admitted, command, direction).await
}

fn target(owner: &ComposedFreshAdmission<'_, '_, '_>, key: u64) -> TestResult<WorldObjectTarget> {
    let map = owner.bundle_map().ok_or("native World")?;
    let mut placement = map.overlay.base().digest().to_vec();
    placement.extend_from_slice(&key.to_be_bytes());
    Ok(WorldObjectTarget {
        placement,
        expected_revision: map.facts.object_revision(key),
    })
}

async fn unlock(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    door: WorldObjectTarget,
) -> TestResult {
    let index = owner
        .active_generation
        .and_then(|generation| generation.native_gameplay())
        .and_then(|native| native.item_index())
        .ok_or("key definitions")?;
    let copper = index
        .definition_ref("Item", "oteryn:item.tibia.i2970", "definition-r1")
        .ok_or("copper key definition")?;
    let treasure = index
        .definition_ref("Item", TREASURE_KEY, "definition-r1")
        .ok_or("treasure key definition")?;
    let payload = encode_item_use_intent(&UseIntent {
        target: UseTarget::Item(std::num::NonZeroU64::MIN),
        use_with: None,
        use_with_map_item: Some(MapUseTarget::Object(door)),
        use_with_position: None,
    })
    .map_err(debug)?;
    // The collected copper keys refuse the treasure lock without changing its revision.
    for (reference, offset) in [(copper, 0), (copper, 1), (treasure, 0)] {
        owner.clock_origin = owner
            .clock_origin
            .checked_sub(Duration::from_secs(2))
            .ok_or("clock")?;
        let (next, result, _) = super::item_craft_fixtures::exchange_selected(
            owner,
            *admitted,
            admitted.continuity.next_command_id,
            &payload,
            Some(reference),
            offset,
        )
        .await?;
        *admitted = next;
        if reference == treasure {
            assert_eq!(result, UseDisposition::Committed);
        } else {
            assert_eq!(result, UseDisposition::KeyMismatch);
        }
    }
    Ok(())
}

async fn assert_snapshot(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &AdmittedSession,
    expected_keys: &[u16],
    expected: (i64, i64, bool),
) -> TestResult {
    let fence = admitted.item_fence.ok_or("journey item fence")?;
    let state = h
        .root
        .read_character_quest_state(owner.character, fence.character_id)
        .await
        .map_err(debug)?;
    let (stage, entrance, completed) = expected;
    let track = |key| state.tracks().get(key).copied().unwrap_or_default();
    assert_eq!(track(STAGE), stage);
    assert_eq!(track(ENTRANCE), entrance);
    assert_eq!(track(TREASURE), i64::from(completed));
    assert_eq!(
        state.states().get(QUEST).is_some_and(|s| s.completed),
        completed
    );
    let inventory = h
        .root
        .read_item_use_inventory(owner.character, owner.holder, fence)
        .await
        .map_err(debug)?;
    let mut numbers: Vec<_> = inventory.keys.iter().map(|(_, n)| *n).collect();
    numbers.sort_unstable();
    assert_eq!(numbers, expected_keys);

    let rewards: Vec<(String, i64)> = sqlx::query_as(
        "SELECT i.definition_production_key,sum(i.quantity)::bigint
         FROM game_quest_callback_carried(encode($1,'hex')::uuid,encode($2,'hex')::uuid) c
         JOIN game_item_instances i ON i.item_instance_id=c.item
         WHERE i.lifecycle=1 AND i.definition_production_key IN
            ('oteryn:item.tibia.i3039','oteryn:item.tibia.i3295','oteryn:item.tibia.i2853')
         GROUP BY i.definition_production_key ORDER BY i.definition_production_key",
    )
    .bind(fence.character_id.as_bytes().as_slice())
    .bind(owner.world_id.as_bytes().as_slice())
    .fetch_all(&h.pool)
    .await?;
    let wanted = if completed {
        vec![
            ("oteryn:item.tibia.i2853".into(), 1),
            ("oteryn:item.tibia.i3039".into(), 1),
            ("oteryn:item.tibia.i3295".into(), 1),
        ]
    } else {
        Vec::new()
    };
    assert_eq!(rewards, wanted);
    let bag_contents: Vec<(String, i64)> = sqlx::query_as(
        "SELECT child.definition_production_key, child.quantity::bigint
         FROM game_quest_callback_carried(encode($1,'hex')::uuid,encode($2,'hex')::uuid) c
         JOIN game_item_nested_entries entry ON entry.item_instance_id=c.item
         JOIN game_item_instances child USING (item_instance_id)
         JOIN game_item_instances bag ON bag.item_instance_id=entry.parent_item_instance_id
         WHERE child.lifecycle=1 AND bag.definition_production_key='oteryn:item.tibia.i2853'
         ORDER BY child.definition_production_key",
    )
    .bind(fence.character_id.as_bytes().as_slice())
    .bind(owner.world_id.as_bytes().as_slice())
    .fetch_all(&h.pool)
    .await?;
    assert_eq!(
        bag_contents,
        if completed {
            wanted[1..].to_vec()
        } else {
            Vec::new()
        }
    );
    let terminal_count: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM game_character_quest_receipts
         WHERE character_id=encode($1,'hex')::uuid AND transition_key=$2",
    )
    .bind(fence.character_id.as_bytes().as_slice())
    .bind(TERMINAL)
    .fetch_one(&h.pool)
    .await?;
    assert_eq!(terminal_count, i64::from(completed));
    Ok(())
}
