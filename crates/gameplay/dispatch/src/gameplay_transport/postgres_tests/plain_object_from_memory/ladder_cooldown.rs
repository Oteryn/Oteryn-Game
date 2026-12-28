//! Two uses of one ladder in quick succession.
use super::*;

#[test]
fn a_second_ladder_use_within_the_cooldown_is_exhausted_and_moves_nobody_postgres() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::super::kill_reward_e2e_fixtures::scenario_thread::run_async(async move |admin| {
        let h = Harness::create_with_admission_seed(admin, "ladder_cooldown", true, false).await?;
        let result = climb_twice(&h).await;
        let cleanup = h.cleanup().await;
        result.and(cleanup)
    })
}

async fn climb_twice(h: &Harness) -> TestResult {
    let recovery = RecoverySource::start(h).await?;
    prepare_owned_session(h).await?;
    super::super::fresh_session_fixtures::publish_open_world_policy(h).await?;
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let world_id = WorldId::decode(&id(42)).map_err(debug)?;
    let (controller, pin) =
        super::super::death_ml_loss_composed_fixtures::production_generation_with_pin(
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
    let (world, _) = super::super::annihilator_route_fixtures::source_world(native, start, false)?;
    let cells = world
        .movement_cells(pin.qualified_room().movement_cells())
        .map_err(debug)?;
    let room = super::super::rust_lottery_fixtures::bundle_action_room(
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
    remember(&owner, command(1), actor).await?;

    let below = position(&owner, actor).await?;
    let climb = object(&owner, ladder)?;
    assert_eq!(
        used(&owner, actor, command(1), &climb).await?,
        UseDisposition::Committed
    );
    let above = position(&owner, actor).await?;
    assert_eq!(above.floor, 6);
    // Back at the foot of the ladder, in its reach, the cooldown alone refuses.
    {
        let mut runtime = owner.runtime.lock().await;
        let at = runtime.read_actor_position(actor).map_err(debug)?;
        runtime
            .relocate_arena_player(actor, session, at, below)
            .map_err(debug)?;
    }
    assert_eq!(
        used(&owner, actor, command(2), &climb).await?,
        UseDisposition::Exhausted
    );
    assert_eq!(position(&owner, actor).await?, below);
    // After the cooldown the ladder itself answers again.
    owner.clock_origin -= std::time::Duration::from_secs(1);
    assert_eq!(
        used(&owner, actor, command(3), &climb).await?,
        UseDisposition::Committed
    );
    assert_eq!(position(&owner, actor).await?, above);
    Ok(())
}
