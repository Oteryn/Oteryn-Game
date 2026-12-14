use super::arena_match_fixtures::fixture as arena_fixture;
use super::fixture::{Harness, debug, id, run};
use super::{Dependencies, TestResult, prepare_current_session};
use crate::durability::arena_match::donor;
use crate::foundation::MovementLocalPosition;
use crate::gameplay_transport::arena_match;
use crate::gameplay_transport::capabilities::{
    BUNDLE_WORLD_OFFERED_CAPABILITIES, SelectedCapabilities,
};
use crate::gameplay_transport::connection::FirstEntryOutcome;
use crate::map::overlay::TilePos;
use crate::map::view::{EntrySource, MapFacts};
use oteryn_protocol_oteryn::arena::{self as wire, ArenaAction, ArenaDisposition};

#[test]
fn train6_arena_kick_retries_on_pinned_svargrond_layout() -> TestResult {
    if crate::bestiary_postgres_harness::configured_admin().is_none() {
        return Ok(());
    }
    std::thread::Builder::new()
        .stack_size(256 << 20)
        .spawn(|| {
            run(async |admin| {
                let harness =
                    Harness::create_with_admission_seed(admin, "train6_arena_kick", false, false)
                        .await?;
                let result = exercise(&harness).await;
                harness.cleanup().await?;
                result
            })
            .map_err(|error| error.to_string())
        })?
        .join()
        .map_err(|_| "arena kick regression thread failed")??;
    Ok(())
}

async fn exercise(harness: &Harness) -> TestResult {
    prepare_current_session(harness).await?;
    let seal = harness.recovery.seal_current().map_err(debug)?;
    let authority = harness
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let mut deps = Dependencies::new()?;
    let (controller, pin) = super::death_ml_loss_composed_fixtures::production_generation_with_pin(
        deps.admitted.world_id,
        "content-1",
    )?;
    let active = controller.active().ok_or("active generation")?;
    let native = active.native_gameplay().ok_or("native gameplay")?;
    let (x, y, floor) = donor::KICK;
    let kick = MovementLocalPosition { x, y, floor };
    let tile = TilePos {
        x: u16::try_from(x)?,
        y: u16::try_from(y)?,
        floor: -i8::try_from(floor)?,
    };
    let world = super::qc_pinned_world::world_near(native, &[(tile.x, tile.y)])?;
    let kick_tile = world
        .base()
        .tile(tile.x, tile.y, tile.floor)
        .ok_or("pinned kick tile")?;
    super::qc_pinned_world::ordinal(kick_tile, 6718, None)?;
    arena_fixture::runtime(&mut deps, active, &pin, &world)?;
    let cells = world
        .movement_cells(deps.room.movement_cells())
        .map_err(debug)?;
    let mut owner = deps.owner(harness, &authority);
    owner.active_generation = Some(active);
    owner.movement_cells = (&cells).into();
    deps.initialize(&owner).await;

    let session = deps.admitted.game_session_id;
    let current =
        crate::durability::fresh_admission::FreshAdmissionStore::from_root(harness.root.clone())
            .current_session_at(session)
            .await?
            .0;
    let mut admitted = deps.admitted;
    admitted.item_fence = crate::gameplay_transport::item_fence_of(current);
    admitted.first_entry = FirstEntryOutcome::Positioned;
    admitted.continuity.selected_capabilities =
        SelectedCapabilities::select(BUNDLE_WORLD_OFFERED_CAPABILITIES, &[4, 6, 17, 170])
            .ok_or("arena capability selection")?;
    sqlx::query("INSERT INTO game_character_equipment_state(character_id,revision) VALUES(encode($1,'hex')::uuid,1)")
        .bind(id(41).as_slice()).execute(&harness.pool).await?;
    sqlx::query("INSERT INTO game_control_scope_grants VALUES(session_user,encode($1,'hex')::uuid,encode($2,'hex')::uuid,4)")
        .bind(id(42).as_slice()).bind(id(43).as_slice()).execute(&harness.pool).await?;
    sqlx::query("SELECT game_content_record_activation(encode($1,'hex')::uuid,encode($2,'hex')::uuid,1,NULL,$3,$4,$5)")
        .bind(id(42).as_slice()).bind(id(43).as_slice()).bind(active.identity().server_artifact_digest().as_slice())
        .bind(active.identity().client_artifact_digest().as_slice()).bind(world.frame_binding_digest(deps.admitted.world_id).as_slice())
        .execute(&harness.pool).await?;
    super::item_look_fixtures::seed_main_backpack(harness, &[("oteryn:item.tibia.i3043", 2)])
        .await?;
    owner.admit_progression_session(&mut admitted).await;
    assert!(owner.progression_binding(session).is_some());
    owner
        .regression_arena_pit_time(5_000)
        .ok_or("fixture timer")?;
    let command = admitted.continuity.next_command_id;
    let (status, bytes) = super::guild_wire_fixtures::exchange(
        &owner,
        &mut admitted,
        command,
        wire::COMMAND_TYPE_ARENA_MATCH,
        &wire::encode_match_request(ArenaAction::Enter).map_err(debug)?,
    )
    .await?;
    assert_eq!(status, oteryn_protocol_oteryn::CommandStatus::Accepted);
    assert_eq!(
        wire::decode_match_result(&bytes)
            .map_err(debug)?
            .disposition,
        ArenaDisposition::Applied,
        "entry requires the pinned timeout landing to be walkable"
    );

    let map = owner.bundle_map().ok_or("arena bundle map")?;
    let pillar = 1841;
    assert!(world.enterable(tile), "baked kick tile is walkable");
    let policy = native
        .item_policy_for_source_id(u32::from(pillar))
        .ok_or("pillar policy")?;
    assert_eq!(policy.record().attributes.blocks_movement, Some(true));
    assert!(map.facts.create_movement_item(tile, pillar, 0, || true));
    let blocker = map
        .facts
        .movement_items(tile)
        .into_iter()
        .find_map(|entry| match entry.source {
            EntrySource::Added(id) if entry.facts.appearance_id == pillar => Some(id),
            _ => None,
        })
        .ok_or("live blocking pillar")?;

    let mut runtime = deps.runtime.lock().await;
    let before = runtime.read_actor_position(deps.actor).map_err(debug)?;
    assert_eq!(
        before.position().floor,
        7,
        "entry puts the player in the pit"
    );
    arena_match::expire_pit(&owner, session);
    arena_match::tick(&owner, &mut runtime);
    assert_eq!(
        runtime.read_actor_position(deps.actor).map_err(debug)?,
        before,
        "native expiry must wait for the solid overlay to clear"
    );
    drop(runtime);

    // Let the fenced timeout commit while the physical destination is blocked.
    sqlx::query(
        "SELECT pg_sleep(GREATEST(0, ((body->>'deadline_ms')::bigint \
         - extract(epoch FROM clock_timestamp()) * 1000) / 1000)::double precision + 0.05) \
         FROM game_character_arena_matches WHERE character_id=encode($1,'hex')::uuid",
    )
    .bind(id(41).as_slice())
    .execute(&harness.pool)
    .await?;
    owner.drain_arena_matches(owner.owner_now().get()).await;
    let rank: i32 = sqlx::query_scalar(
        "SELECT (body->>'rank')::int FROM game_character_arena_matches \
         WHERE character_id=encode($1,'hex')::uuid",
    )
    .bind(id(41).as_slice())
    .fetch_one(&harness.pool)
    .await?;
    assert_eq!(
        rank, 0,
        "the fenced timeout settles while the kick is blocked"
    );

    let mut runtime = deps.runtime.lock().await;
    assert_eq!(
        runtime.read_actor_position(deps.actor).map_err(debug)?,
        before,
        "durable timeout projection also waits for the solid overlay",
    );
    assert!(map.facts.remove_movement_item(tile, blocker.get(), pillar));

    arena_match::tick(&owner, &mut runtime);
    let kicked = runtime.read_actor_position(deps.actor).map_err(debug)?;
    assert_eq!(
        kicked.position(),
        kick,
        "the next tick retries the expired kick"
    );
    arena_match::tick(&owner, &mut runtime);
    assert_eq!(
        runtime.read_actor_position(deps.actor).map_err(debug)?,
        kicked,
        "the kick commits only once"
    );
    eprintln!("POSTGRES_CASE_COMPLETED train6_arena_kick_retries_on_pinned_svargrond_layout");
    Ok(())
}
