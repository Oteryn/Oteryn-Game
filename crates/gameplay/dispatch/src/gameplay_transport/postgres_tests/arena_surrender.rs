//! Crystal svargrond_arena/movements_arena_pit.lua:1-25: the portal in the south wall of a pit
//! ends the match, sends the player to the kick position and marks him as a coward.
use super::arena_match_fixtures::fixture as arena_fixture;
use super::fixture::{Harness, debug, id, run};
use super::{Dependencies, TestResult, prepare_current_session};
use crate::durability::arena_match::donor;
use crate::foundation::MovementLocalPosition;
use crate::gameplay_transport::capabilities::{
    BUNDLE_WORLD_OFFERED_CAPABILITIES, SelectedCapabilities,
};
use crate::gameplay_transport::connection::FirstEntryOutcome;
use crate::map::overlay::TilePos;
use oteryn_protocol_oteryn::arena::{self as wire, ArenaAction, ArenaDisposition};

#[test]
fn the_portal_of_a_pit_ends_the_match_of_the_coward() -> TestResult {
    if crate::bestiary_postgres_harness::configured_admin().is_none() {
        return Ok(());
    }
    std::thread::Builder::new()
        .stack_size(256 << 20)
        .spawn(|| {
            run(async |admin| {
                let harness =
                    Harness::create_with_admission_seed(admin, "arena_surrender", false, false)
                        .await?;
                let result = exercise(&harness).await;
                harness.cleanup().await?;
                result
            })
            .map_err(|error| error.to_string())
        })?
        .join()
        .map_err(|_| "arena surrender thread failed")??;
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
    {
        // The build committed below is a Knight's.
        let runtime = deps.runtime.lock().await;
        owner
            .states
            .spell_states
            .lock()
            .await
            .initialize(
                &runtime,
                deps.actor,
                deps.admitted.game_session_id,
                crate::spell::cast::CharacterCastFacts {
                    vocation: crate::spell::Vocation::Knight,
                    magic_level: 0,
                    ..crate::gameplay_transport::actor_spell::tests::FACTS
                },
                (0, 0),
                owner.owner_now(),
            )
            .ok_or("player spell initialization")?;
    }

    let session = deps.admitted.game_session_id;
    let current =
        crate::durability::fresh_admission::FreshAdmissionStore::from_root(harness.root.clone())
            .current_session_at(session)
            .await?
            .0;
    let mut admitted = deps.admitted;
    admitted.item_fence = crate::gameplay_transport::item_fence_of(current);
    admitted.first_entry = FirstEntryOutcome::Positioned;
    deps.bind_lease(admitted.item_fence.ok_or("arena session fence")?)
        .await?;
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
    arena_fixture::train_character(&owner, session).await?;
    let build = harness
        .root
        .read_character_build_state(
            &authority,
            admitted.item_fence.ok_or("item fence")?.character_id,
        )
        .await?;
    {
        let runtime = deps.runtime.lock().await;
        let mut states = owner.states.spell_states.lock().await;
        assert!(states.load_owned_build(&runtime, deps.actor, session, &build));
    }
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
        "entry requires the pinned kick landing to be walkable"
    );

    // The south portal of the first pit, with the player on the tile before it.
    let before_portal = MovementLocalPosition {
        x: 32209,
        y: 31103,
        floor: 7,
    };
    let portal = MovementLocalPosition {
        y: 31104,
        ..before_portal
    };
    let place = async |at| -> TestResult<_> {
        let mut runtime = deps.runtime.lock().await;
        let from = runtime.read_actor_position(deps.actor).map_err(debug)?;
        runtime
            .relocate_arena_player(deps.actor, session, from, at)
            .map_err(debug)?;
        runtime.read_actor_position(deps.actor).map_err(debug)
    };
    let step = async |from, to| -> TestResult<_> {
        let permit = owner
            .optional_spell_lane_permit()
            .await
            .ok_or("spell lane")?;
        Ok(owner
            .step_quest_callback(&permit, deps.actor, session, from, to)
            .await)
    };
    let origin = place(MovementLocalPosition {
        y: 31102,
        ..before_portal
    })
    .await?;
    let near = place(before_portal).await?;
    assert_eq!(
        step(origin, near).await?.position(),
        before_portal,
        "the tile before the portal changes nothing"
    );
    assert_eq!(rank(harness).await?, 1);

    let entered = place(portal).await?;
    let arrived = step(near, entered).await?;
    assert_eq!(arrived.position(), kick);
    assert_eq!(rank(harness).await?, 0, "the match is over for good");
    let look = {
        let runtime = deps.runtime.lock().await;
        let states = owner.states.spell_states.lock().await;
        states
            .get(&runtime, deps.actor, session)
            .ok_or("spell state")?
            .owned_conditions()
            .outfit_at(owner.owner_now().get())
    };
    assert_eq!(look, Some(111));
    let map = owner.bundle_map().ok_or("arena bundle map")?;
    let said: Vec<_> = map
        .facts
        .movement_speech_since(0)
        .into_iter()
        .filter(|(_, speech)| speech.text == "Coward!")
        .map(|(_, speech)| (speech.speaker, speech.position))
        .collect();
    assert_eq!(said, [(deps.actor, tile)]);

    let again = step(entered, arrived).await?;
    assert_eq!(again, arrived, "no match is left to give up");
    eprintln!("POSTGRES_CASE_COMPLETED the_portal_of_a_pit_ends_the_match_of_the_coward");
    Ok(())
}

async fn rank(harness: &Harness) -> TestResult<i32> {
    Ok(sqlx::query_scalar(
        "SELECT (body->>'rank')::int FROM game_character_arena_matches \
         WHERE character_id=encode($1,'hex')::uuid",
    )
    .bind(id(41).as_slice())
    .fetch_one(&harness.pool)
    .await?)
}
