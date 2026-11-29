//! W24 records the original inbound session frames for client replay.
use super::*;
use oteryn_dev_client::{
    DevClientSession, SessionEvent,
    native_session::{take_qualification_frames, with_qualification_frames},
};
use oteryn_protocol_oteryn::presentation::{PresentationEvent, PresentationEventKind};

use super::full_row_w24::{
    AMBIENT_DAY_START, AMBIENT_NIGHT_START, city_replacement, clock_snapshot, zone,
};

// Tibia Fandom, Time: one Tibian minute is 2.5 real seconds.
const TIBIAN_MINUTE_MS: u64 = 2_500;

fn ambient_batch(
    client: &mut DevClientSession,
    minute: &mut u16,
) -> TestResult<Option<(PresentationEvent, u16, u64)>> {
    let position = client.world_spatial().actor_position;
    let mut batch = None;
    for event in client.take_events() {
        match event {
            SessionEvent::WorldSpatial(delta) if delta.value.actor_position != position => {
                return Err("step=ambient unexpected spatial movement".into());
            }
            SessionEvent::WorldSpatialEntities(delta) if delta.value.actor_position != position => {
                return Err("step=ambient unexpected spatial movement".into());
            }
            SessionEvent::WorldClock(delta) => *minute = delta.value.tibian_minute,
            SessionEvent::Presentation(delta) => {
                for event in delta.value {
                    if matches!(event.kind, PresentationEventKind::AmbientSound { .. })
                        && batch
                            .replace((event, *minute, delta.server_sequence))
                            .is_some()
                    {
                        return Err("step=ambient unexpected multiple cues".into());
                    }
                }
            }
            _ => {}
        }
    }
    Ok(batch)
}

async fn wait_for_ambient(
    client: &mut DevClientSession,
    minute: &mut u16,
) -> TestResult<Option<(PresentationEvent, u16, u64)>> {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(4);
    let position = client.world_spatial().actor_position;
    loop {
        if client.world_spatial().actor_position != position {
            return Err("step=ambient position moved while waiting for cue".into());
        }
        if let Some(batch) = ambient_batch(client, minute)? {
            return Ok(Some(batch));
        }
        let remaining = deadline.saturating_duration_since(tokio::time::Instant::now());
        if remaining.is_zero() {
            return Ok(None);
        }
        client
            .service_liveness(remaining.min(Duration::from_millis(25)))
            .await?;
    }
}

fn walking_landing(
    world: &BundleWorld,
    from: TilePos,
    direction: StepDirection,
) -> Option<TilePos> {
    let (dx, dy) = direction.delta();
    let at = TilePos {
        x: u16::try_from(i32::from(from.x) + dx).ok()?,
        y: u16::try_from(i32::from(from.y) + dy).ok()?,
        floor: from.floor,
    };
    (world.floors().teleport(at).is_none()
        && destination_with_teleports(world, from, direction, false) == Some(at))
    .then_some(at)
}

fn walking_route(
    world: &BundleWorld,
    from: TilePos,
    goal: impl Fn(TilePos) -> bool,
    available: impl Fn(TilePos) -> bool,
) -> TestResult<Vec<StepDirection>> {
    route_with_landings(from, goal, available, |at, direction| {
        walking_landing(world, at, direction)
    })
    .ok_or_else(|| "step=boundary no non-teleport walking route".into())
}

const CARDINAL: [StepDirection; 4] = [
    StepDirection::North,
    StepDirection::East,
    StepDirection::South,
    StepDirection::West,
];

fn direction_letter(direction: StepDirection) -> TestResult<char> {
    match direction {
        StepDirection::North => Ok('N'),
        StepDirection::East => Ok('E'),
        StepDirection::South => Ok('S'),
        StepDirection::West => Ok('W'),
        _ => Err("step=walk non-cardinal route".into()),
    }
}

async fn walk(
    client: &mut DevClientSession,
    world: &BundleWorld,
    minute: &mut u16,
    path: Vec<StepDirection>,
    crossing: bool,
) -> TestResult<(String, Option<u64>)> {
    let length = path.len();
    let mut route = String::new();
    let mut crossing_sequence = None;
    for (index, direction) in path.into_iter().enumerate() {
        let before = tile(client.world_spatial().actor_position)?;
        let expected = walking_landing(world, before, direction)
            .ok_or("step=walk missing ordinary landing")?;
        let sequence = harness_support::route_step(client, direction, expected).await?;
        route.push(direction_letter(direction)?);
        if crossing && index + 1 == length {
            crossing_sequence = Some(sequence);
        } else if ambient_batch(client, minute)?.is_some() {
            return Err("step=boundary unexpected ambient before crossing".into());
        }
    }
    Ok((route, crossing_sequence))
}

async fn walk_boundary(
    client: &mut DevClientSession,
    world: &BundleWorld,
    minute: &mut u16,
    path: Vec<StepDirection>,
) -> TestResult<(String, (PresentationEvent, u16, u64))> {
    let (route, crossing_sequence) = walk(client, world, minute, path, true).await?;
    let crossing_sequence = crossing_sequence.ok_or("step=boundary missing crossing")?;
    let cue = wait_for_ambient(client, minute)
        .await?
        .ok_or("step=boundary missing replacement cue")?;
    if cue.2 <= crossing_sequence {
        return Err("step=boundary replacement preceded the crossing spatial delta".into());
    }
    Ok((route, cue))
}

async fn capture_logout(
    clients: &SeamClients<'_>,
    client: &mut DevClientSession,
    minute: &mut u16,
    root: &Path,
    name: &str,
    capture: ((u32, u64), &str),
) -> TestResult {
    let position = client.world_spatial().actor_position;
    let session = client.join_snapshot().game_session_id;
    harness_support::asserted_logout(client, clients.url).await?;
    if client.world_spatial().actor_position != position || ambient_batch(client, minute)?.is_some()
    {
        return Err(format!("step={name} unexpected state during logout").into());
    }
    assert_saved_position(clients, name, position).await?;
    let ((cue, sequence), actions) = capture;
    let frames = take_qualification_frames();
    assert_no_collateral_publications(&frames)?;
    std::fs::write(root.join(format!("{name}.bin")), frames)?;
    std::fs::write(
        root.join(format!("{name}.txt")),
        format!("{session:?}\n{cue} {sequence}\n{actions}"),
    )?;
    Ok(())
}

async fn assert_saved_position(
    clients: &SeamClients<'_>,
    phase: &str,
    position: oteryn_protocol_oteryn::world_spatial::ActorPosition,
) -> TestResult {
    let mut database = sqlx::PgConnection::connect(clients.url).await?;
    let stored: (i32, i32, i16) = sqlx::query_as(
        "SELECT tile_x,tile_y,tile_floor FROM game_character_last_positions
         WHERE character_id=encode($1,'hex')::uuid AND world_id=encode($2,'hex')::uuid",
    )
    .bind(clients.characters[1].as_slice())
    .bind(clients.world.as_slice())
    .fetch_one(&mut database)
    .await?;
    if stored != (position.x, position.y, position.floor) {
        return Err(
            format!("step={phase} saved position {stored:?} differs from {position:?}").into(),
        );
    }
    Ok(())
}

fn assert_no_collateral_publications(mut frames: &[u8]) -> TestResult {
    use oteryn_protocol_oteryn::{
        MessageType,
        container_tree::STATE_DOMAIN_CONTAINER_VIEWS,
        cyclopedia_tracker::STATE_DOMAIN_CYCLOPEDIA_TRACKER,
        decode_command_result, decode_framed_envelope, decode_state_delta,
        item_view::{STATE_DOMAIN_CHARACTER_INVENTORY, STATE_DOMAIN_OPEN_CONTAINER},
        quest_log::STATE_DOMAIN_QUEST_LOG,
    };
    let mut commands = std::collections::BTreeSet::new();
    while !frames.is_empty() {
        let prefix: [u8; 4] = frames
            .get(..4)
            .ok_or("truncated frame prefix")?
            .try_into()?;
        let (frame, remaining) = frames
            .split_at_checked(u32::from_be_bytes(prefix) as usize + prefix.len())
            .ok_or("truncated frame")?;
        frames = remaining;
        let envelope = decode_framed_envelope(frame)?;
        match envelope.message_type() {
            MessageType::CommandResult => {
                let reply = decode_command_result(envelope.payload())?;
                if !commands.insert(reply.command_id) {
                    return Err(format!(
                        "duplicate command reply {} at {}",
                        reply.command_id,
                        envelope.server_sequence()
                    )
                    .into());
                }
            }
            MessageType::StateDelta => {
                let delta = decode_state_delta(envelope.payload())?;
                if matches!(
                    delta.domain_id,
                    STATE_DOMAIN_CHARACTER_INVENTORY
                        | STATE_DOMAIN_OPEN_CONTAINER
                        | STATE_DOMAIN_CONTAINER_VIEWS
                        | STATE_DOMAIN_CYCLOPEDIA_TRACKER
                        | STATE_DOMAIN_QUEST_LOG
                ) {
                    return Err(format!(
                        "collateral domain {} at {}",
                        delta.domain_id,
                        envelope.server_sequence()
                    )
                    .into());
                }
            }
            _ => {}
        }
    }
    Ok(())
}

fn city_cue(city: &str, event: PresentationEvent, minute: u16) -> TestResult<u32> {
    if let PresentationEventKind::AmbientSound { cue_id } = event.kind
        && city_replacement(city, &[(cue_id, minute)])
    {
        return Ok(cue_id);
    }
    Err(format!(
        "step=city-cue city={city} minute={minute} observed={:?}",
        event.kind
    )
    .into())
}

async fn journey(clients: &SeamClients<'_>, world: &BundleWorld, full: bool) -> TestResult<String> {
    let root = std::env::var_os("E2E_ALL_W24_CAPTURE_DIR")
        .or_else(|| std::env::var_os("E2E_ALL_CAPTURE_DIR"))
        .ok_or("step=replay capture directory missing")?;
    let root = Path::new(&root).join(if full { "full" } else { "client" });
    std::fs::create_dir(&root)?;
    let root = root.as_path();
    let mut client = connect_character(clients, 0x9d, 1).await?;
    if !client
        .selected_capabilities()
        .contains(&oteryn_protocol_oteryn::presentation::CAPABILITY_AMBIENT_SOUND_V1)
    {
        return Err("step=admission ambient capability 288 not selected".into());
    }
    let mut minute = clock_snapshot(&mut client)?;
    let from = tile(client.world_spatial().actor_position)?;
    let intended_city = "thais";
    if zone(world, from) != Some(intended_city) {
        return Err(format!("step=starting-city expected Thais at {from:?}").into());
    }
    evidence(&format!(
        "FIXTURE_PLACEMENT W24 character={} start={from:?} city=thais",
        super::uuid_text(&clients.characters[1])
    ));
    let boundary = {
        let city = intended_city;
        let (event, observed_minute, initial_sequence) = wait_for_ambient(&mut client, &mut minute)
            .await?
            .ok_or("step=starting-city missing admission ambience")?;
        let initial_cue = city_cue(city, event, observed_minute)?;
        let path = walking_route(
            world,
            from,
            |at| zone(world, at).is_none(),
            |at| zone(world, at).is_none_or(|city| city == intended_city),
        )?;
        let inside = path
            .iter()
            .take(path.len().saturating_sub(1))
            .try_fold(from, |at, direction| walking_landing(world, at, *direction))
            .ok_or("invalid exit route")?;
        let (route, (event, _, exit_sequence)) =
            walk_boundary(&mut client, world, &mut minute, path).await?;

        require_silence(event)?;
        let outside = client.world_spatial().actor_position;
        let session = client.join_snapshot().game_session_id;
        capture_logout(
            clients,
            &mut client,
            &mut minute,
            root,
            "w24-exit",
            (
                (initial_cue, initial_sequence),
                &format!("{route} 0 {exit_sequence}"),
            ),
        )
        .await?;
        drop(client);
        client = super::connect_released_character(clients, 0x9d, 1).await?;
        minute = clock_snapshot(&mut client)?;
        if client.join_snapshot().game_session_id == session
            || client.world_spatial().actor_position != outside
        {
            return Err("step=outside fresh admission did not restore the saved position".into());
        }
        assert_saved_position(clients, "outside-relog", outside).await?;
        inside
    };
    let (outside, _, outside_sequence) = wait_for_ambient(&mut client, &mut minute)
        .await?
        .ok_or("step=outside missing admission ambience")?;
    require_silence(outside)?;
    let outside_tile = tile(client.world_spatial().actor_position)?;
    let entry_path = walking_route(
        world,
        outside_tile,
        |at| at == boundary,
        |at| zone(world, at).is_none() || at == boundary,
    )?;
    let (route, (entry, observed_minute, city_sequence)) =
        walk_boundary(&mut client, world, &mut minute, entry_path).await?;
    let mut actions = route;
    let entered = tile(client.world_spatial().actor_position)?;
    if entered != boundary || zone(world, entered) != Some(intended_city) {
        return Err("step=city-entry wrong city".into());
    }
    let replacement = city_cue(intended_city, entry, observed_minute)?;
    actions.push_str(&format!(" {replacement} {city_sequence}"));
    verify_city_ambience(
        &mut client,
        world,
        &mut minute,
        intended_city,
        entered,
        outside_tile,
        &mut actions,
    )
    .await?;
    let expected_position = client.world_spatial().actor_position;
    let session = client.join_snapshot().game_session_id;
    capture_logout(
        clients,
        &mut client,
        &mut minute,
        root,
        "w24-entry",
        ((0, outside_sequence), &actions),
    )
    .await?;
    drop(client);

    let mut fresh = super::connect_released_character(clients, 0x9d, 1).await?;
    if fresh.join_snapshot().game_session_id == session
        || fresh.world_spatial().actor_position != expected_position
    {
        return Err("step=city-relog saved position differs from city entry".into());
    }
    assert_saved_position(clients, "city-relog", expected_position).await?;
    let mut minute = clock_snapshot(&mut fresh)?;
    let (event, observed_minute, sequence) = wait_for_ambient(&mut fresh, &mut minute)
        .await?
        .ok_or("step=city-relog missing admission ambience")?;
    let relog_cue = city_cue(intended_city, event, observed_minute)?;
    capture_logout(
        clients,
        &mut fresh,
        &mut minute,
        root,
        "w24-relog",
        ((relog_cue, sequence), ""),
    )
    .await?;
    Ok(format!(
        "outside=0 city={replacement} relog={relog_cue} exited=true"
    ))
}

fn boundary_collision(
    blocked: Option<StepDirection>,
    walkable_outside: impl FnMut(StepDirection) -> bool,
) -> Option<StepDirection> {
    blocked.filter(|_| CARDINAL.into_iter().any(walkable_outside))
}

async fn verify_city_ambience(
    client: &mut DevClientSession,
    world: &BundleWorld,
    minute: &mut u16,
    city: &str,
    entered: TilePos,
    outside_edge: TilePos,
    actions: &mut String,
) -> TestResult {
    let blocked_direction = |at: TilePos| {
        CARDINAL.into_iter().find(|direction| {
            let (dx, dy) = direction.delta();
            let (Ok(x), Ok(y)) = (
                u16::try_from(i32::from(at.x) + dx),
                u16::try_from(i32::from(at.y) + dy),
            ) else {
                return false;
            };
            world.base().tile(x, y, at.floor).is_some_and(|tile| {
                !tile.walkable()
                    || !world.enterable(TilePos {
                        x,
                        y,
                        floor: at.floor,
                    })
            })
        })
    };
    let same_city = |at| zone(world, at) == Some(city);
    let at_boundary = |at| {
        boundary_collision(blocked_direction(at), |direction| {
            walking_landing(world, at, direction)
                .is_some_and(|neighbor| zone(world, neighbor).is_none())
        })
    };
    let path = walking_route(world, entered, |at| at_boundary(at).is_some(), same_city)
        .map_err(|error| format!("step=collision-approach {error}"))?;
    let planned = path
        .iter()
        .try_fold(entered, |at, direction| {
            walking_landing(world, at, *direction)
        })
        .ok_or("invalid collision approach")?;
    let direction =
        at_boundary(planned).ok_or("step=blocked-refusal no compiled boundary collision")?;
    let (approach, _) = walk(client, world, minute, path, false).await?;
    if !approach.is_empty() {
        actions.push_str(&format!("\nW {approach}"));
    }
    let before = client.world_spatial().actor_position;
    if tile(before)? != planned {
        return Err("step=blocked-refusal wrong approach tile".into());
    }
    let reply = client.step(direction).await?;
    evidence(&format!("W24_BLOCKED reply={reply:?} planned={planned:?}"));
    if reply.status != CommandStatus::Accepted
        || reply.disposition != StepDisposition::Blocked
        || reply.world_spatial_delta.is_some()
        || client.world_spatial().actor_position != before
        || ambient_batch(client, minute)?.is_some()
    {
        return Err(format!("step=blocked-refusal unexpected reply {reply:?}").into());
    }
    if wait_for_ambient(client, minute).await?.is_some()
        || client.world_spatial().actor_position != before
    {
        return Err("step=blocked-refusal delayed ambient or movement".into());
    }
    actions.push_str(&format!("\nB {}", direction_letter(direction)?));

    let mut path = walking_route(world, planned, |at| at == entered, same_city)?;
    let exit_step = CARDINAL
        .into_iter()
        .find(|direction| walking_landing(world, entered, *direction) == Some(outside_edge))
        .ok_or("step=city-exit entry boundary is not reversible")?;
    path.push(exit_step);
    let (route, (event, _, sequence)) = walk_boundary(client, world, minute, path).await?;
    require_silence(event)?;
    let outside = tile(client.world_spatial().actor_position)?;
    if outside != outside_edge || zone(world, outside).is_some() {
        return Err("step=city-exit actual landing remains inside".into());
    }
    actions.push_str(&format!("\n{route} 0 {sequence}"));
    let path = walking_route(
        world,
        outside,
        |at| at == entered,
        |at| at == entered || zone(world, at).is_none(),
    )?;
    let (route, (event, observed_minute, sequence)) =
        walk_boundary(client, world, minute, path).await?;
    if tile(client.world_spatial().actor_position)? != entered || zone(world, entered) != Some(city)
    {
        return Err("step=city-reentry wrong boundary or city".into());
    }
    let cue = city_cue(city, event, observed_minute)?;
    actions.push_str(&format!("\n{route} {cue} {sequence}"));
    let mut previous = (cue, sequence);
    for _ in 0..2 {
        previous = observe_city_period_change(client, minute, city, previous).await?;
        let (replacement, sequence) = previous;
        actions.push_str(&format!("\nT {replacement} {sequence} {minute}"));
    }
    Ok(())
}

fn period_advance(minute: u16) -> Duration {
    use oteryn_protocol_oteryn::world_clock::TIBIAN_MINUTES_PER_DAY;
    let minute = u32::from(minute);
    let next = if (AMBIENT_DAY_START..AMBIENT_NIGHT_START).contains(&minute) {
        AMBIENT_NIGHT_START
    } else if minute < AMBIENT_DAY_START {
        AMBIENT_DAY_START
    } else {
        TIBIAN_MINUTES_PER_DAY + AMBIENT_DAY_START
    };
    Duration::from_millis(u64::from(next - minute + 8) * TIBIAN_MINUTE_MS)
}

async fn observe_city_period_change(
    client: &mut DevClientSession,
    minute: &mut u16,
    city: &str,
    previous: (u32, u64),
) -> TestResult<(u32, u64)> {
    if std::env::var_os("OTERYN_QUALIFICATION_CLOCK_FILE").is_none() {
        return Err("step=city-period qualification clock is required".into());
    }
    let advance = period_advance(*minute);
    evidence(&format!(
        "FIXTURE W24 world_clock minute={minute} advance_ms={}",
        advance.as_millis()
    ));
    super::full_e2ef7::advance_qualification_time(advance)?;
    let position = client.world_spatial().actor_position;
    let deadline = tokio::time::Instant::now() + Duration::from_secs(4);
    let mut replacement = None;
    loop {
        if client.world_spatial().actor_position != position {
            return Err("step=city-period actor moved".into());
        }
        if let Some((event, _, sequence)) = ambient_batch(client, minute)?
            && replacement.replace((event, sequence)).is_some()
        {
            return Err("step=city-period multiple replacements".into());
        }
        if let Some((event, sequence)) = replacement
            && !city_replacement(city, &[(previous.0, *minute)])
        {
            let cue = city_cue(city, event, *minute)?;
            if cue == previous.0 || sequence <= previous.1 {
                return Err("step=city-period did not replace the previous cue".into());
            }
            evidence(&format!(
                "e2e_w24_period city={city} from_cue={} to_cue={cue} tibian_minute={} sequence={sequence} position={position:?}",
                previous.0, *minute
            ));
            return Ok((cue, sequence));
        }
        let remaining = deadline.saturating_duration_since(tokio::time::Instant::now());
        if remaining.is_zero() {
            return Err("step=city-period missing clock transition or replacement".into());
        }
        client
            .service_liveness(remaining.min(Duration::from_millis(25)))
            .await?;
    }
}

fn require_silence(event: PresentationEvent) -> TestResult {
    if !matches!(
        event.kind,
        PresentationEventKind::AmbientSound { cue_id: 0 }
    ) {
        return Err(format!("step=outside incorrect cue {:?}", event.kind).into());
    }
    Ok(())
}

pub(super) async fn run_packet(clients: &SeamClients<'_>, world: &BundleWorld) {
    run_journey(clients, world, false).await;
}

pub(super) async fn run_journey(clients: &SeamClients<'_>, world: &BundleWorld, full: bool) {
    let scenario = if full { "W24.full" } else { "W24.client" };
    match verdict::indexed_timeout(
        Duration::from_secs(240),
        verdict::observe(with_qualification_frames(journey(clients, world, full))),
    )
    .await
    {
        Ok(Ok(observed)) => evidence(&format!(
            "e2e_all scenario={scenario} status=CAPTURED evidence={observed}"
        )),
        Ok(Err(error)) => evidence(&format!(
            "e2e_all scenario={scenario} status=FAIL evidence={}",
            error.to_string().replace(' ', "_")
        )),
        Err(_) => evidence(&format!(
            "e2e_all scenario={scenario} status=FAIL evidence=timeout"
        )),
    }
}
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn w24_period_advance_targets_the_opposite_period() {
        use oteryn_protocol_oteryn::world_clock::TIBIAN_MINUTES_PER_DAY;
        for start in 0..TIBIAN_MINUTES_PER_DAY {
            let offset = period_advance(start as u16).as_millis() as u32 / TIBIAN_MINUTE_MS as u32;
            let end = (start + offset) % TIBIAN_MINUTES_PER_DAY;
            let day = AMBIENT_DAY_START..AMBIENT_NIGHT_START;
            assert_ne!(day.contains(&start), day.contains(&end));
        }
    }

    #[test]
    fn w24_rejects_collision_without_walkable_outside_neighbor() {
        assert_eq!(
            boundary_collision(Some(StepDirection::East), |_| false),
            None
        );
        assert_eq!(
            boundary_collision(Some(StepDirection::East), |direction| direction
                == StepDirection::North),
            Some(StepDirection::East),
        );
        assert_eq!(boundary_collision(None, |_| true), None);
    }
}
