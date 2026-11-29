//! S09 live protection-zone logout, persisted position, release and original reply replay.
use super::harness_support;
use super::*;
use oteryn_dev_client::native_session::SessionEvent;
use oteryn_protocol_oteryn::{attack::AttackIntentDisposition, logout::LogoutResult};
use std::io::Write;

const LOGOUT_TILE: TilePos = TilePos {
    x: 32369,
    y: 32231,
    floor: -7,
};

type SavedPosition = (i32, i32, i16, String, String);

async fn saved_position(
    clients: &SeamClients<'_>,
    db: &mut sqlx::PgConnection,
) -> TestResult<Option<SavedPosition>> {
    Ok(sqlx::query_as(
        "SELECT tile_x,tile_y,tile_floor,character_lease_generation::text,write_sequence::text \
         FROM game_character_last_positions WHERE character_id=encode($1,'hex')::uuid \
         AND world_id=encode($2,'hex')::uuid",
    )
    .bind(clients.characters[0].as_slice())
    .bind(clients.world.as_slice())
    .fetch_optional(db)
    .await?)
}

async fn terminal_lease(
    clients: &SeamClients<'_>,
    db: &mut sqlx::PgConnection,
    session: &[u8; 16],
) -> TestResult<String> {
    let released: Option<(bool, String)> = sqlx::query_as(
        "SELECT session_state=3 AND current_transport_ref IS NULL AND control_loss_epoch IS NULL, \
         character_lease_generation::text FROM game_durability_reconnect_sessions \
         WHERE game_session_id=encode($1,'hex')::uuid AND character_id=encode($2,'hex')::uuid",
    )
    .bind(session.as_slice())
    .bind(clients.characters[0].as_slice())
    .fetch_optional(db)
    .await?;
    require_terminal_lease(released)
}

fn require_terminal_lease(released: Option<(bool, String)>) -> TestResult<String> {
    match released {
        Some((true, lease)) => Ok(lease),
        _ => Err(format!("step=logout-release exact session observed={released:?}").into()),
    }
}

fn require_logout_save(
    expected: (i32, i32, i16),
    lease: &str,
    before: &Option<SavedPosition>,
    saved: &Option<SavedPosition>,
) -> TestResult {
    if !saved
        .as_ref()
        .is_some_and(|row| (row.0, row.1, row.2) == expected && row.3 == lease)
        || saved == before
    {
        return Err(format!("step=logout-save expected={expected:?} lease={lease} before={before:?} observed={saved:?}").into());
    }
    Ok(())
}

fn bound_frame<'a>(contents: &'a [u8], binding: &[u8], original: &[u8]) -> TestResult<&'a [u8]> {
    contents
        .strip_prefix(binding)
        .filter(|frame| *frame == original)
        .ok_or_else(|| "S09 replay capture binding or frame mismatch".into())
}

async fn walk_s09(
    client: &mut oteryn_dev_client::DevClientSession,
    world: &BundleWorld,
    path: &[StepDirection],
) -> TestResult {
    for &direction in path {
        let before = tile(client.world_spatial().actor_position)?;
        let expected =
            destination(world, before, direction).ok_or("S09 planned step has no landing")?;
        let step = client.step(direction).await?;
        let landed = step
            .world_spatial_delta
            .as_ref()
            .map(|delta| tile(delta.value.actor_position))
            .transpose()?;
        harness_support::route_step(&step, landed, &expected)?;
        if step.step_wait_ms != 0 {
            client
                .service_liveness(Duration::from_millis(u64::from(step.step_wait_ms)))
                .await?;
        }
    }
    Ok(())
}

async fn establish_combat(
    client: &mut oteryn_dev_client::DevClientSession,
    world: &BundleWorld,
) -> TestResult {
    let outside = route(world, tile(client.world_spatial().actor_position)?, |at| {
        world
            .base()
            .tile(at.x, at.y, at.floor)
            .is_some_and(|tile| !tile.protection_zone())
    })
    .ok_or("S09 has no route outside protection")?;
    walk_s09(client, world, &outside).await?;
    audit_frames(client, Some(false))?;
    if client
        .session_mut()
        .combat_state()
        .is_none_or(|state| state.in_fight || state.target.is_some())
    {
        return Err("S09 requires a published clear combat state before placing the Rat".into());
    }
    let session = uuid_text(client.join_snapshot().game_session_id.as_bytes());
    let rat = parse_spawned_entity(&request_spawn(session, "oteryn:creature.rat".into()).await?)?;
    evidence(&format!(
        "FIXTURE_PLACEMENT scenario=S09.client session={:?} creature=oteryn:creature.rat entity={rat:?}",
        client.join_snapshot().game_session_id
    ));
    let visible_by = tokio::time::Instant::now() + Duration::from_secs(5);
    let position = loop {
        if let Some(entity) = client.world_entities().and_then(|view| view.get(&rat)) {
            if entity.kind != oteryn_dev_client::EntityKind::Creature {
                return Err("S09 spawned Rat was not a creature".into());
            }
            break tile(entity.position)?;
        }
        if tokio::time::Instant::now() >= visible_by {
            return Err("S09 spawned Rat never entered the entity view".into());
        }
        client.service_liveness(Duration::from_millis(25)).await?;
    };
    evidence(&format!(
        "S09_PLACEMENT_OBSERVED creature=oteryn:creature.rat entity={rat:?} tile={position:?}"
    ));
    let approach = route_avoiding(
        world,
        tile(client.world_spatial().actor_position)?,
        |at| {
            at.floor == position.floor
                && u32::from(at.x.abs_diff(position.x)) + u32::from(at.y.abs_diff(position.y)) == 1
                && world
                    .base()
                    .tile(at.x, at.y, at.floor)
                    .is_some_and(|tile| !tile.protection_zone())
        },
        |at| at != position,
    )
    .ok_or("S09 has no unprotected approach to the Rat")?;
    walk_s09(client, world, &approach).await?;
    let attack = client.session_mut().attack_target(Some(&rat)).await?;
    if attack.disposition != AttackIntentDisposition::Ok {
        return Err(format!("step=attack observed={attack:?}").into());
    }
    let deadline = tokio::time::Instant::now() + Duration::from_secs(20);
    while !client
        .session_mut()
        .combat_state()
        .is_some_and(|state| state.in_fight && state.target == Some(rat))
    {
        if tokio::time::Instant::now() >= deadline {
            return Err("S09 Rat fight did not establish a combat lock".into());
        }
        client.service_liveness(Duration::from_millis(50)).await?;
    }
    // Check publications from the attack separately from the subsequent logout sequence.
    audit_frames(client, None)?;
    let clear = client.session_mut().attack_target(None).await?;
    if clear.disposition != AttackIntentDisposition::Ok {
        return Err(format!("step=clear-rat observed={clear:?}").into());
    }
    Ok(())
}

fn audit_frames(
    client: &mut oteryn_dev_client::DevClientSession,
    expected_lock: Option<bool>,
) -> TestResult {
    let session = client.session_mut();
    let duplicates = session.take_duplicate_outcomes();
    if !duplicates.is_empty() {
        return Err(format!("S09 unexpected duplicate outcomes: {duplicates:?}").into());
    }
    for event in session.take_events() {
        match event {
            SessionEvent::ActorCombatState(delta)
                if expected_lock.is_some_and(|expected| delta.value.in_fight != expected) =>
            {
                return Err(format!(
                    "S09 combat lock expected={expected_lock:?} observed={} server_sequence={}",
                    delta.value.in_fight, delta.server_sequence
                )
                .into());
            }
            SessionEvent::Inventory(_)
            | SessionEvent::OpenContainer(_)
            | SessionEvent::ContainerViews(_)
            | SessionEvent::AchievementEarned(_) => {
                return Err(format!("S09 unexpected collateral event: {event:?}").into());
            }
            _ => {}
        }
    }
    Ok(())
}

fn require_combat_lock(in_fight: bool) -> TestResult {
    if !in_fight {
        return Err("S09 protection-zone logout requires an active combat lock".into());
    }
    Ok(())
}

fn require_logout_tile(actual: TilePos, protection: bool) -> TestResult {
    if actual != LOGOUT_TILE || !protection {
        return Err(format!(
            "step=pz expected={LOGOUT_TILE:?} actual={actual:?} logout_safe={protection}"
        )
        .into());
    }
    Ok(())
}

fn require_combat_refusal(status: CommandStatus, result: Option<LogoutResult>) -> TestResult {
    if status != CommandStatus::Rejected
        || !matches!(result, Some(LogoutResult::InFight { retry_after_ms }) if retry_after_ms > 0)
    {
        return Err(
            format!("step=outside-logout expected=InFight observed={status:?}/{result:?}").into(),
        );
    }
    Ok(())
}

async fn live_transport(
    clients: &SeamClients<'_>,
    db: &mut sqlx::PgConnection,
    session: &[u8; 16],
) -> TestResult<(Vec<u8>, String)> {
    Ok(sqlx::query_as(
        "SELECT current_transport_ref,character_lease_generation::text \
         FROM game_durability_reconnect_sessions WHERE game_session_id=encode($1,'hex')::uuid \
         AND character_id=encode($2,'hex')::uuid AND session_state=2 \
         AND current_transport_ref IS NOT NULL AND control_loss_epoch IS NULL",
    )
    .bind(session.as_slice())
    .bind(clients.characters[0].as_slice())
    .fetch_one(db)
    .await?)
}

fn capture_directory(root: &Path, session: &[u8; 16]) -> TestResult<std::path::PathBuf> {
    use std::os::unix::fs::DirBuilderExt;
    let path = root.join(format!("s09-{}", uuid_text(session)));
    std::fs::DirBuilder::new().mode(0o700).create(&path)?;
    Ok(path)
}

async fn journey(clients: &SeamClients<'_>, world: &BundleWorld) -> TestResult<String> {
    let root = std::path::PathBuf::from(
        std::env::var_os("E2E_ALL_CAPTURE_DIR").ok_or("S09 capture root is required")?,
    );
    let head = std::process::Command::new("git")
        .args(["rev-parse", "HEAD"])
        .output()?;
    if !head.status.success() {
        return Err("S09 could not bind capture to the current commit".into());
    }
    let commit = std::str::from_utf8(&head.stdout)?.trim();
    let mut db = sqlx::PgConnection::connect(clients.url).await?;
    let mut client = connect_character(clients, 0x43, 0).await?;
    let session = client.join_snapshot().game_session_id;
    let capture_dir = capture_directory(&root, session.as_bytes())?;
    evidence(&format!("S09_CAPTURE_DIR path={}", capture_dir.display()));
    let start = tile(client.world_spatial().actor_position)?;
    require_logout_tile(LOGOUT_TILE, is_logout_rest_tile(world, LOGOUT_TILE))?;
    if start == LOGOUT_TILE {
        return Err("S09 started on the logout tile".into());
    }
    establish_combat(&mut client, world).await?;
    audit_frames(&mut client, Some(true))?;
    let outside = tile(client.world_spatial().actor_position)?;
    if !world
        .base()
        .tile(outside.x, outside.y, outside.floor)
        .is_some_and(|tile| !tile.protection_zone() && !tile.no_logout())
    {
        return Err(format!("step=outside-logout invalid tile {outside:?}").into());
    }
    let live = live_transport(clients, &mut db, session.as_bytes()).await?;
    let before_refusal = saved_position(clients, &mut db).await?;
    let refused_command = client.next_command_id();
    require_combat_lock(
        client
            .session_mut()
            .combat_state()
            .is_some_and(|state| state.in_fight),
    )?;
    let (refused, refused_frame) = client.session_mut().logout_with_frame().await?;
    evidence(&format!(
        "S09_LOGOUT_REFUSAL command_id={} server_sequence={} status={:?} result={:?}",
        refused.command_id, refused.result_server_sequence, refused.status, refused.result
    ));
    require_combat_refusal(refused.status, refused.result)?;
    if tile(client.world_spatial().actor_position)? != outside
        || live_transport(clients, &mut db, session.as_bytes()).await? != live
        || saved_position(clients, &mut db).await? != before_refusal
    {
        return Err("step=outside-logout refusal changed position or durable session".into());
    }
    let plan = route(world, outside, |at| at == LOGOUT_TILE)
        .ok_or("S09 has no route to the fixed logout tile")?;
    walk_s09(&mut client, world, &plan).await?;
    let target = tile(client.world_spatial().actor_position)?;
    require_logout_tile(target, is_logout_rest_tile(world, target))?;
    let expected = (
        i32::from(target.x),
        i32::from(target.y),
        -i16::from(target.floor),
    );
    let before = saved_position(clients, &mut db).await?;
    if before
        .as_ref()
        .is_some_and(|row| (row.0, row.1, row.2) == expected)
    {
        return Err(format!("step=pre-save already persisted {expected:?}").into());
    }
    let command = client.next_command_id();
    require_combat_lock(
        client
            .session_mut()
            .combat_state()
            .is_some_and(|state| state.in_fight),
    )?;
    evidence(&format!("S09_STEP step=pz_logout command_id={command}"));
    let (outcome, frame) = harness_support::asserted_logout(&mut client, clients.url).await?;
    // The command reader applies every preceding combat-state frame before returning.
    require_combat_lock(
        client
            .session_mut()
            .combat_state()
            .is_some_and(|state| state.in_fight),
    )?;
    audit_frames(&mut client, Some(true))?;
    let lease = terminal_lease(clients, &mut db, session.as_bytes()).await?;
    let saved = saved_position(clients, &mut db).await?;
    require_logout_save(expected, &lease, &before, &saved)?;
    drop(client);
    evidence("S09_STEP step=fresh_admission");
    let mut fresh = connect_character(clients, 0x46, 0).await?;
    if tile(fresh.world_spatial().actor_position)? != target
        || fresh.join_snapshot().game_session_id == session
        || saved_position(clients, &mut db).await? != saved
    {
        return Err(format!(
            "step=relog expected={target:?} actual={:?}",
            fresh.world_spatial().actor_position
        )
        .into());
    }
    let fresh_session = fresh.join_snapshot().game_session_id;
    // Tibia Fandom, Protection Zone (2021-07-07), documents that entering PZ hides
    // the icon even with a lock. Read the fresh session's populated combat state.
    let fresh_combat = fresh
        .session_mut()
        .combat_state()
        .ok_or("step=relog missing combat state")?;
    if fresh_combat.in_fight || fresh_combat.target.is_some() {
        return Err(
            format!("step=relog expected clear Logout Block observed={fresh_combat:?}").into(),
        );
    }
    evidence(&format!(
        "S09_RELOG session={fresh_session:?} tile={target:?} logout_block=clear target=none"
    ));
    evidence(&format!(
        "S09_STEP step=fresh_logout command_id={}",
        fresh.next_command_id()
    ));
    harness_support::asserted_logout(&mut fresh, clients.url).await?;
    audit_frames(&mut fresh, Some(false))?;
    terminal_lease(clients, &mut db, fresh_session.as_bytes()).await?;

    let batch = std::env::var("OTERYN_E2E_ROW_BATCH")?;
    for (name, command, outcome, frame) in [
        ("s09-refused.bin", refused_command, refused, refused_frame),
        ("s09-logout.bin", command, outcome, frame),
    ] {
        let binding = format!(
            "{commit}\t{batch}\t{}\t{command}\t{}\n",
            uuid_text(session.as_bytes()),
            outcome.result_server_sequence,
        );
        let path = capture_dir.join(name);
        let mut capture = std::fs::File::create_new(&path)?;
        capture.write_all(binding.as_bytes())?;
        capture.write_all(&frame)?;
        drop(capture);
        let contents = std::fs::read(path)?;
        let replay_frame = bound_frame(&contents, binding.as_bytes(), &frame)?;
        let decoded = oteryn_dev_client::DevClientSession::replay_logout_frame(replay_frame)?;
        if decoded != outcome || decoded.command_id != command {
            return Err(format!(
                "step=replay file={name} original={outcome:?} decoded={decoded:?}"
            )
            .into());
        }
    }
    evidence(&format!(
        "S09_LIVE outside_logout=InFight logout=Accepted combat_lock=active tls=close_notify release=terminal saved={target:?} reply_decode=verified"
    ));
    Err("S09 named native-client replay has no verified verdict".into())
}

pub(super) async fn run_packet(clients: &SeamClients<'_>, world: &BundleWorld) {
    let started = std::time::Instant::now();
    match verdict::indexed_timeout(
        Duration::from_secs(90),
        verdict::observe(journey(clients, world)),
    )
    .await
    {
        Ok(Ok(observed)) => evidence(&format!(
            "e2e_all scenario=S09.client status=PASS seconds={:.3} evidence={observed}",
            started.elapsed().as_secs_f64()
        )),
        Ok(Err(error)) => evidence(&format!(
            "e2e_all scenario=S09.client status=FAIL evidence={}",
            error.to_string().replace(' ', "_")
        )),
        Err(_) => evidence("e2e_all scenario=S09.client status=FAIL evidence=timeout"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_wrong_logout_destination() -> TestResult {
        let other = TilePos {
            y: LOGOUT_TILE.y + 1,
            ..LOGOUT_TILE
        };
        assert!(require_logout_tile(other, true).is_err());
        assert!(require_logout_tile(LOGOUT_TILE, false).is_err());
        require_logout_tile(LOGOUT_TILE, true)
    }

    #[test]
    fn rejects_accepted_busy_and_zero_wait_outside_protection() -> TestResult {
        assert!(
            require_combat_refusal(CommandStatus::Accepted, Some(LogoutResult::Accepted)).is_err()
        );
        assert!(require_combat_refusal(CommandStatus::Rejected, Some(LogoutResult::Busy)).is_err());
        assert!(
            require_combat_refusal(
                CommandStatus::Rejected,
                Some(LogoutResult::InFight { retry_after_ms: 0 })
            )
            .is_err()
        );
        require_combat_refusal(
            CommandStatus::Rejected,
            Some(LogoutResult::InFight { retry_after_ms: 1 }),
        )
    }

    #[test]
    fn creates_new_session_capture_and_rejects_existing_directory() -> TestResult {
        let session = u128::from(std::process::id()).to_be_bytes();
        let path = capture_directory(&std::env::temp_dir(), &session)?;
        let duplicate = capture_directory(&std::env::temp_dir(), &session);
        std::fs::remove_dir(path)?;
        assert!(duplicate.is_err());
        Ok(())
    }

    #[test]
    fn rejects_logout_without_an_active_combat_lock() -> TestResult {
        assert!(require_combat_lock(false).is_err());
        require_combat_lock(true)
    }

    #[test]
    fn rejects_unsaved_default_unchanged_and_prior_lease_positions() -> TestResult {
        let expected = (32369, 32237, 7);
        let saved = Some((32369, 32237, 7, "2".into(), "42".into()));
        require_logout_save(expected, "2", &None, &saved)?;
        assert!(require_logout_save(expected, "2", &None, &None).is_err());
        let default = Some((32369, 32238, 7, "2".into(), "42".into()));
        assert!(require_logout_save(expected, "2", &None, &default).is_err());
        assert!(require_logout_save(expected, "2", &saved, &saved).is_err());
        assert!(require_logout_save(expected, "3", &None, &saved).is_err());
        Ok(())
    }

    #[test]
    fn rejects_a_missing_or_unreleased_session() -> TestResult {
        assert!(require_terminal_lease(None).is_err());
        assert!(require_terminal_lease(Some((false, "2".into()))).is_err());
        assert_eq!(require_terminal_lease(Some((true, "2".into())))?, "2");
        Ok(())
    }

    #[test]
    fn rejects_a_missing_stale_or_substituted_capture() -> TestResult {
        assert_eq!(
            bound_frame(b"this-run\nreply", b"this-run\n", b"reply")?,
            b"reply"
        );
        assert!(bound_frame(b"", b"this-run\n", b"reply").is_err());
        assert!(bound_frame(b"prior-run\nreply", b"this-run\n", b"reply").is_err());
        assert!(bound_frame(b"this-run\nreplacement", b"this-run\n", b"reply").is_err());
        Ok(())
    }
}
