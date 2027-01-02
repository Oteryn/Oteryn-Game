//! A ladder, a door and a rope spot used while the write connection of the Channel is taken for
//! the whole use.
use super::fixture::{Harness, debug, id};
use super::house_transfer_fixtures::{RecoverySource, prepare_owned_session};
use super::{Dependencies, TestResult};
use crate::durability::observe_passes;
use crate::foundation::{ChannelContentPin, ExactActorRef, MovementLocalPosition, WorldId};
use crate::gameplay_transport::ComposedFreshAdmission;
use crate::gameplay_transport::channel_journal::{ChannelJournal, Timing, tests::rules};
use crate::gameplay_transport::connection::UseCommand;
use crate::gameplay_transport::quest_callbacks::claims_use;
use crate::map::view::MapFacts;
use oteryn_gameplay_quests::quest::world_callbacks::Position;
use oteryn_protocol_oteryn::world_object::{
    MapUseTarget, UseDisposition, UseIntent, UseTarget, WorldObjectTarget,
};
use std::sync::Arc;

#[test]
fn plain_object_ladder_and_door_wait_for_no_connection_postgres() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run_async(async move |admin| {
        let h =
            Harness::create_with_admission_seed(admin, "plain_object_memory", true, false).await?;
        let result = ladder_and_door(&h).await;
        let cleanup = h.cleanup().await;
        result.and(cleanup)
    })
}

#[test]
fn plain_object_rope_waits_for_no_connection_postgres() -> TestResult {
    use super::kill_reward_e2e_fixtures::scenario_thread::{
        LARGE_STACK_BYTES, run_async_with_stack,
    };
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    run_async_with_stack(LARGE_STACK_BYTES, async |admin| {
        super::vertical_move_fixtures::rope_client_scenario(
            admin,
            async |h, owner, admitted, rope| Some(rope_spot(h, owner, admitted, rope).await),
        )
        .await
    })
}

/// The list of the Channel, and the copies that the first step of a session leaves.
async fn remember(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    command: UseCommand,
    actor: ExactActorRef,
) -> TestResult {
    let fence = command.item_fence.ok_or("item fence")?;
    owner
        .states
        .journal
        .set(Arc::new(ChannelJournal::new(
            true,
            fence.runtime_scope,
            fence.scope_ownership_generation,
            rules(),
            Timing::default(),
        )))
        .map_err(|_| "one list for one Channel")?;
    assert!(
        !owner
            .prove_owner(fence.runtime_scope, fence.scope_ownership_generation)
            .await
            .map_err(debug)?
    );
    let session = command.game_session_id;
    // A step reads the policy of the World for every later command, a USE only for itself.
    assert_eq!(
        owner
            .observe_special_movement_policy(actor, session)
            .await
            .map_err(debug)?,
        Some(false)
    );
    let (read, passes) =
        observe_passes(owner.command_special_movement_policy(actor, session, true)).await;
    assert!(read.is_some() && passes > 0, "the cold control");
    drop(read);
    assert!(owner.states.owner_copies.optional_pvp(session).is_some());
    assert!(owner.states.owner_copies.pvp(session).is_some());
    Ok(())
}

/// One USE with the write connection held from before it to after it. It asks for none.
async fn used(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    actor: ExactActorRef,
    command: UseCommand,
    intent: &UseIntent,
) -> TestResult<UseDisposition> {
    owner.root.await_ready().await.map_err(debug)?;
    let held =
        crate::gameplay_transport::fixture_checkout(owner.root.checkout_ready()).map_err(debug)?;
    let (outcome, passes) =
        observe_passes(owner.use_map_object_from_memory(actor, command, intent, None, None)).await;
    drop(held);
    owner.root.await_ready().await.map_err(debug)?;
    assert_eq!(passes, 0, "a plain object asks the database nothing");
    // What ends every command must not take the copies of the next step.
    let session = command.game_session_id;
    owner.states.owner_copies.after_command(session);
    assert!(owner.states.owner_copies.optional_pvp(session).is_some());
    Ok(outcome.ok_or("memory answers a plain object")?.disposition)
}

async fn position(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    actor: ExactActorRef,
) -> TestResult<MovementLocalPosition> {
    super::full_world_support::position(owner, actor).await
}

fn object(owner: &ComposedFreshAdmission<'_, '_, '_>, key: u64) -> TestResult<UseIntent> {
    let map = owner.bundle_map().ok_or("bundle map")?;
    Ok(UseIntent {
        target: UseTarget::WorldObject(target(owner, key, map.facts.object_revision(key))?),
        use_with: None,
        use_with_map_item: None,
        use_with_position: None,
    })
}

fn target(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    key: u64,
    expected_revision: u64,
) -> TestResult<WorldObjectTarget> {
    let map = owner.bundle_map().ok_or("bundle map")?;
    Ok(WorldObjectTarget {
        placement: map
            .overlay
            .base()
            .digest()
            .into_iter()
            .chain(key.to_be_bytes())
            .collect(),
        expected_revision,
    })
}

async fn ladder_and_door(h: &Harness) -> TestResult {
    let recovery = RecoverySource::start(h).await?;
    prepare_owned_session(h).await?;
    super::fresh_session_fixtures::publish_open_world_policy(h).await?;
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let world_id = WorldId::decode(&id(42)).map_err(debug)?;
    let (controller, pin) = super::death_ml_loss_composed_fixtures::production_generation_with_pin(
        world_id,
        "content-1",
    )?;
    let active = controller.active().ok_or("active content")?;
    let native = active.native_gameplay().ok_or("native gameplay")?;
    let start = Position {
        x: 32320,
        y: 32220,
        floor: -7,
    };
    let (world, _) = super::annihilator_route_fixtures::source_world(native, start, false)?;
    let cells = world
        .movement_cells(pin.qualified_room().movement_cells())
        .map_err(debug)?;
    let room = super::rust_lottery_fixtures::bundle_action_room(
        pin.qualified_room(),
        &world,
        world_id,
        &cells,
    )?;
    let content = ChannelContentPin::from_activation(
        world_id,
        pin.activation_sequence(),
        pin.identity().server_artifact_digest(),
        pin.identity().client_artifact_digest(),
        room.frame_binding().digest(),
        room.map_revision_digest(),
        (i32::from(start.x), i32::from(start.y), 7),
    );
    let mut deps = Dependencies::with_content(content, room.clone(), native.spell_book().clone())?;
    deps.combat_room = Some(room.clone());
    let (actor, session) = (deps.actor, deps.admitted.game_session_id);
    deps.runtime
        .lock()
        .await
        .initialize_first_entry_position(actor)
        .map_err(debug)?;
    let mut owner = deps.owner(h, &authority);
    owner.active_generation = Some(active);
    owner.movement_cells = (&cells).into();
    owner.evidence = &recovery.evidence;
    let fence = owner
        .current_quest_fence(session)
        .await
        .map_err(|_| "fence")?
        .ok_or("current fence")?
        .item_fence();
    deps.bind_lease(fence).await?;
    owner.states.command_ingress.admit(session);
    sqlx::query("INSERT INTO game_character_pvp_state(character_id,world_id) VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid)")
        .bind(id(41).as_slice()).bind(id(42).as_slice()).execute(&h.pool).await?;
    deps.initialize(&owner).await;

    let map = owner.bundle_map().ok_or("bundle map")?;
    let spot = crate::map::overlay::TilePos {
        x: 32321,
        y: 32220,
        floor: -7,
    };
    let command = |command_id| UseCommand {
        game_session_id: session,
        command_id,
        item_fence: Some(fence),
    };
    let ladder = appearance_key(map, spot, 1948)?;
    // Without a list the use belongs to the owners that prove everything in the database.
    assert!(
        owner
            .use_map_object_from_memory(actor, command(1), &object(&owner, ladder)?, None, None)
            .await
            .is_none()
    );
    remember(&owner, command(1), actor).await?;

    let climb = object(&owner, ladder)?;
    assert_eq!(
        used(&owner, actor, command(1), &climb).await?,
        UseDisposition::Committed
    );
    let above = MovementLocalPosition {
        x: 32321,
        y: 32221,
        floor: 6,
    };
    assert_eq!(position(&owner, actor).await?, above);
    // The answer was lost and the same command comes again after a reconnect: the ladder is out
    // of reach now, and the answer is still the first one.
    assert_eq!(
        used(&owner, actor, command(1), &climb).await?,
        UseDisposition::Committed
    );
    assert_eq!(position(&owner, actor).await?, above);

    let key = {
        let mut runtime = owner.runtime.lock().await;
        stand_at_a_door(&owner, &mut runtime, &cells, (actor, session))?
    };
    // One player acts on the world once in `WORLD_ACTION_COOLDOWN`, and the ladder was just now.
    owner.clock_origin -= std::time::Duration::from_secs(1);
    let map = owner.bundle_map().ok_or("bundle map")?;
    let before = map.facts.object_revision(key);
    let turn = object(&owner, key)?;
    assert_eq!(
        used(&owner, actor, command(2), &turn).await?,
        UseDisposition::Committed
    );
    let turned = map.facts.object_revision(key);
    assert_ne!(turned, before, "the door turned");
    // The same command does not turn it back.
    assert_eq!(
        used(&owner, actor, command(2), &turn).await?,
        UseDisposition::Committed
    );
    assert_eq!(map.facts.object_revision(key), turned);
    // A new command with the old state of the door is refused.
    assert_eq!(
        used(&owner, actor, command(3), &turn).await?,
        UseDisposition::StaleState
    );
    assert_eq!(map.facts.object_revision(key), turned);
    Ok(())
}

fn appearance_key(
    map: &crate::map::boot::BundleMap,
    spot: crate::map::overlay::TilePos,
    appearance: u16,
) -> TestResult<u64> {
    let base = map
        .overlay
        .base()
        .tile(spot.x, spot.y, spot.floor)
        .ok_or("base tile")?;
    let ordinal = base
        .ids()
        .iter()
        .zip(base.depths())
        .filter(|(_, depth)| **depth == 0)
        .enumerate()
        .find_map(|(ordinal, (id, _))| {
            let ordinal = u8::try_from(ordinal).ok()?;
            let entry = map.facts.base_entry(spot, ordinal, *id)?;
            (entry.appearance_id == appearance).then_some(ordinal)
        })
        .ok_or("authored appearance")?;
    crate::map::view::placement_key(spot, ordinal).ok_or_else(|| "placement".into())
}

/// Puts the actor beside a closed door of the loaded region that has no key, no requirement,
/// no quest and no House.
fn stand_at_a_door(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    runtime: &mut crate::foundation::ChannelRuntimeV1,
    cells: &crate::content::NativeEntryMovementCells,
    (actor, session): (ExactActorRef, crate::foundation::GameSessionId),
) -> TestResult<u64> {
    let map = owner.bundle_map().ok_or("bundle map")?;
    let doors = map.facts.doors();
    let open = std::collections::BTreeSet::new();
    for key in doors.keys() {
        // The layout of `placement_key`: x, y, depth, ordinal.
        let [_, _, x1, x0, y1, y0, depth, _] = key.to_be_bytes();
        let at = crate::map::overlay::TilePos {
            x: u16::from_be_bytes([x1, x0]),
            y: u16::from_be_bytes([y1, y0]),
            floor: -i8::try_from(depth)?,
        };
        if depth != 7
            || !doors.blocks(at)
            || doors.opening_requirement(key).is_some()
            || doors.authored_closed(key) != Some(crate::map::door::AuthoredClosedDoor::Plain)
            || map.facts.pinned().house_tile(at)
            || claims_use(owner, map, at, key)
            || owner.bears_reward(map, &target(owner, key, 0)?)
        {
            continue;
        }
        for (dx, dy) in [(0, 1), (0, -1), (1, 0), (-1, 0)] {
            let beside = MovementLocalPosition {
                x: i32::from(at.x) + dx,
                y: i32::from(at.y) + dy,
                floor: 7,
            };
            let before = runtime.read_actor_position(actor).map_err(debug)?;
            if let Ok(step) = crate::map::floor::prepare_quest_callback_teleport(
                runtime, cells, actor, session, before, beside, false, &open,
            ) {
                runtime.commit_source_step(step).map_err(debug)?;
                return Ok(key);
            }
        }
    }
    Err("a plain door in the region".into())
}

async fn rope_spot(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: super::AdmittedSession,
    rope: std::num::NonZeroU32,
) -> TestResult {
    super::fresh_session_fixtures::publish_open_world_policy(h).await?;
    let session = admitted.game_session_id;
    let actor = admitted.runtime_actor.ok_or("rope actor")?;
    let fence = super::death_ml_loss_composed_fixtures::current_fence(owner, session)
        .await?
        .item_fence();
    let command = |command_id| UseCommand {
        game_session_id: session,
        command_id,
        item_fence: Some(fence),
    };
    remember(owner, command(1), actor).await?;
    // The first look into the bag.
    let journal = owner.states.journal.get().ok_or("list")?;
    let saved = crate::durability::channel_batch::SaveSession::of(&fence);
    assert!(owner.carried_copy(journal, saved, fence).await.is_some());
    let spot = oteryn_world_bundle::bundle::placement_key(-8, 10, 10, 0).ok_or("rope spot")?;
    let intent = UseIntent {
        target: UseTarget::ItemByDefinition(rope),
        use_with: None,
        use_with_map_item: Some(MapUseTarget::Object(target(owner, spot, 0)?)),
        use_with_position: None,
    };
    let below = position(owner, actor).await?;
    assert_eq!(
        used(owner, actor, command(1), &intent).await?,
        UseDisposition::Committed
    );
    let above = position(owner, actor).await?;
    assert_eq!(above.floor, below.floor - 1);
    assert_eq!(
        used(owner, actor, command(1), &intent).await?,
        UseDisposition::Committed
    );
    assert_eq!(position(owner, actor).await?, above);
    Ok(())
}

#[path = "plain_object_from_memory/ladder_cooldown.rs"]
mod ladder_cooldown;
