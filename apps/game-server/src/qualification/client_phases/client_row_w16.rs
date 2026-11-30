//! W16 client replay capture: the player walks to the Summer 2026 NPC Wayland Smythers
//! (`TARGET_WALK`) and says `hi`, `danger`, `name`, `bye`. The driver asserts each server
//! disposition and catalogue reply, then replays the original server envelopes.
use super::*;
use oteryn_dev_client::{EntityKind, EntityRef, SessionEvent};
use oteryn_protocol_oteryn::npc_service as wire;
use sha2::{Digest, Sha256};

const NAME: &str = "Wayland Smythers";
// TibiaWiki's Venore placement, independent of the compiled bundle.
pub(super) const VENORE: ActorPosition = ActorPosition {
    x: 32960,
    y: 32075,
    floor: 6,
};
const APPROACH: ActorPosition = ActorPosition {
    x: 32959,
    y: 32076,
    floor: 6,
};
const LANDING: ActorPosition = ActorPosition {
    x: 32959,
    y: 32075,
    floor: 6,
};

// The first two exchanges appear in the Global Make Believe Quest transcript:
// https://tibia.fandom.com/wiki/Make_Believe_Quest/Spoiler
// The roleplay name and farewell are absent there; Crystal 201189f8 has both:
// https://github.com/zimbadev/crystalserver/blob/201189f8/data-global/npc/wayland_smythers.lua
pub(super) const STEPS: [(&str, &str); 4] = [
    (
        "hi",
        "Ah, a visitor. Allow me to introduce myself. Wayland Smythers, in service of science. I am here in search of esteemed heroes, such as yourself, to avert a grave {danger}.",
    ),
    (
        "danger",
        "I am but a humble messenger, sent by a scientist in desperate need. Please, {hear} me out. I have no intention to deceive you.",
    ),
    ("name", "Wayland Smythers, in service of science."),
    ("bye", "Farewell, and do be careful."),
];

fn validate_reply(
    npc: EntityRef,
    step: (&str, &str),
    conversation: &wire::NpcConversation,
) -> TestResult {
    let (text, line) = step;
    if conversation.lines.as_slice() != [line] {
        return Err(format!(
            "step={text} expected={line:?} observed={:?}",
            conversation.lines
        )
        .into());
    }
    let expected = (text != "bye").then_some((npc, wire::NpcConversationState::Open));
    if conversation.open != expected {
        return Err(format!(
            "step={text} expected={expected:?} observed={:?}",
            conversation.open
        )
        .into());
    }
    Ok(())
}

fn expect_position(step: &str, actual: ActorPosition, expected: ActorPosition) -> TestResult {
    if actual != expected {
        return Err(format!("step={step} expected={expected:?} observed={actual:?}").into());
    }
    Ok(())
}

fn is_wayland(kind: EntityKind, name: Option<&str>, position: ActorPosition) -> bool {
    kind == EntityKind::Npc && name == Some(NAME) && position == VENORE
}

type Session<S> = oteryn_dev_client::native_session::Session<S>;

fn position(cell: TilePos) -> ActorPosition {
    ActorPosition {
        x: i32::from(cell.x),
        y: i32::from(cell.y),
        floor: -i16::from(cell.floor),
    }
}

pub(super) fn require_town_admission(start: ActorPosition) -> TestResult {
    expect_position("ordinary admission", start, position(TOWN))
}

fn approach_route(
    start: ActorPosition,
    next: impl Fn(TilePos, StepDirection) -> Option<TilePos>,
) -> TestResult<Vec<StepDirection>> {
    require_town_admission(start)?;
    let goal = tile(APPROACH)?;
    find_route(TOWN, |cell| cell == goal, next)
        .map_err(|visited| format!("W16 no route from town to Venore ({visited} visited)").into())
}

pub(super) fn occupied_cells(
    npcs: &oteryn_world_bundle::npc::Table,
    spawns: &oteryn_world_bundle::spawn::Table,
) -> std::collections::BTreeSet<TilePos> {
    let npcs = npcs
        .npcs
        .iter()
        .flat_map(|npc| &npc.placements)
        .map(|placement| TilePos {
            x: placement.x,
            y: placement.y,
            floor: placement.floor,
        });
    // The separately imported runtime NPC catalogue places Pyro Peter at
    // (32949, 32095, 6), with a two-tile wander radius on that floor.
    let pyro_peter_wander =
        (32947..=32951).flat_map(|x| (32093..=32097).map(move |y| TilePos { x, y, floor: 6 }));
    let spawns = spawns.sources.iter().flat_map(|source| {
        source.points.iter().map(|point| TilePos {
            x: point.x,
            y: point.y,
            floor: source.floor,
        })
    });
    npcs.chain(spawns).chain(pyro_peter_wander).collect()
}

pub(super) fn approach_landing(
    world: &BundleWorld,
    occupied: &std::collections::BTreeSet<TilePos>,
    cell: TilePos,
    direction: StepDirection,
) -> Option<TilePos> {
    destination(world, cell, direction).filter(|landing| !occupied.contains(landing))
}

async fn next_publication<S: oteryn_dev_client::native_session::SessionStream>(
    session: &mut Session<S>,
    timeout: Duration,
) -> TestResult<Vec<SessionEvent>> {
    let until = tokio::time::Instant::now() + timeout;
    loop {
        let events = session.take_events();
        if !events.is_empty() {
            return Ok(events);
        }
        let remaining = until.saturating_duration_since(tokio::time::Instant::now());
        if remaining.is_zero() {
            return Err("W16 timed out waiting for a publication".into());
        }
        session.service_next_frame(remaining).await?;
    }
}

pub(super) fn check_route_frames<S: oteryn_dev_client::native_session::SessionStream>(
    session: &mut Session<S>,
    outcome: &oteryn_dev_client::StepOutcome,
    at: TilePos,
    landing: TilePos,
) -> TestResult {
    for event in session.take_events() {
        check_collateral(&event)?;
        if let Some((sequence, observed)) = spatial_position(&event) {
            let expected = if sequence <= outcome.result_server_sequence {
                at
            } else {
                landing
            };
            expect_position("W16 route publication", observed, position(expected))?;
        }
    }
    Ok(())
}

async fn drive<S: oteryn_dev_client::native_session::SessionStream>(
    session: &mut Session<S>,
    world: &BundleWorld,
    occupied: &std::collections::BTreeSet<TilePos>,
    live: bool,
) -> TestResult {
    // Plan once from the admitted town. Every landing must then be earned by STEP.
    let next = |cell, direction| approach_landing(world, occupied, cell, direction);
    let route = approach_route(session.world_spatial().actor_position, next)?;
    let mut at = TOWN;
    for direction in route {
        let landing = next(at, direction).ok_or("W16 planned edge disappeared")?;
        let outcome = session.step(direction).await?;
        if outcome.disposition == StepDisposition::Blocked {
            let occupants = session
                .world_entities()
                .into_iter()
                .flat_map(|roster| roster.iter())
                .filter(|entity| entity.position == position(landing))
                .map(|entity| entity.entity);
            let occupant = harness_support::route_occupant(
                session.world_spatial().actor_position == position(at),
                occupants,
            )
            .map_err(|error| format!("W16 blocked: {outcome:?}: {error}"))?;
            return Err(format!(
                "W16 blocked from {at:?} to {landing:?} by {occupant:?}: {outcome:?}"
            )
            .into());
        }
        harness_support::assert_route_step(&outcome, position(landing))?;
        check_route_frames(session, &outcome, at, landing)?;
        at = landing;
        if live {
            verdict::Harness::global().progress("W16 approach step");
            tokio::time::sleep(Duration::from_millis(u64::from(outcome.step_wait_ms))).await;
        }
    }
    expect_position(
        "Wayland approach",
        session.world_spatial().actor_position,
        APPROACH,
    )?;
    let mut actors = session
        .world_entities()
        .ok_or("W16 entity snapshot absent")?
        .iter()
        .filter(|entry| {
            is_wayland(
                entry.kind,
                entry
                    .display_name
                    .as_ref()
                    .and_then(|name| name.as_str().ok()),
                entry.position,
            )
        });
    let actor = actors.next().ok_or("W16 Wayland absent")?.entity;
    if actors.next().is_some() {
        return Err("W16 ambiguous Wayland identity".into());
    }
    drop(actors);
    walk_exact(session, APPROACH, LANDING).await?;
    drive_dialogue(session, actor, NAME, VENORE, LANDING, &STEPS).await?;
    wait_combat_clear(session, LANDING).await
}

pub(super) async fn walk_exact<S: oteryn_dev_client::native_session::SessionStream>(
    session: &mut Session<S>,
    approach: ActorPosition,
    landing: ActorPosition,
) -> TestResult {
    use oteryn_dev_client::{client_runtime, client_ui::target_move};
    expect_position(
        "walk-approach",
        session.world_spatial().actor_position,
        approach,
    )?;
    if approach.floor != landing.floor
        || approach.x.abs_diff(landing.x) + approach.y.abs_diff(landing.y) != 1
    {
        return Err("W16 target walk must be exactly one cardinal step".into());
    }
    let mut walk = target_move::WalkState {
        selected: session
            .selected_capabilities()
            .contains(&oteryn_protocol_oteryn::target_move::CAPABILITY_TARGET_MOVE_V1),
        ..Default::default()
    };
    let goal = target_move::request(&mut walk, landing).ok_or("W16 walk control unavailable")?;
    let command = session.next_command_id();
    let reply = client_runtime::target_move::send(session, goal).await?;
    target_move::apply(&mut walk, reply);
    let sequence = session.last_server_sequence();
    if reply.status != CommandStatus::Accepted
        || reply.disposition != Some(target_move::WalkDisposition::Accepted)
    {
        return Err(format!(
            "W16 walk command_id={command} server_sequence={sequence} reply={reply:?}"
        )
        .into());
    }
    tokio::time::timeout(Duration::from_secs(30), async {
        let mut moved = false;
        while !moved {
            for event in next_publication(session, Duration::from_secs(5)).await? {
                check_collateral(&event)?;
                if let Some((published, position)) = spatial_position(&event) {
                    if published <= sequence {
                        expect_position("before-walk-reply", position, approach)?;
                    } else {
                        expect_position("walk-route", position, landing)?;
                        target_move::progress(
                            &mut walk,
                            position,
                            Duration::ZERO,
                            std::time::Instant::now(),
                        );
                        moved = true;
                    }
                }
            }
        }
        Ok::<_, Box<dyn std::error::Error>>(())
    })
    .await??;
    if walk.pending || walk.goal.is_some() || walk.response != Some(reply) {
        return Err(format!("W16 rendered walk state did not terminate: {walk:?}").into());
    }
    expect_position(
        "target-walk-landing",
        session.world_spatial().actor_position,
        landing,
    )
}

pub(super) async fn drive_dialogue<S: oteryn_dev_client::native_session::SessionStream>(
    session: &mut Session<S>,
    actor: EntityRef,
    name: &str,
    target: ActorPosition,
    landing: ActorPosition,
    steps: &[(&str, &str)],
) -> TestResult {
    use oteryn_dev_client::{client_runtime::npc_dialogue, client_ui::npc_dialogue as ui};
    let mut panel = ui::DialoguePanel {
        selected: session
            .selected_capabilities()
            .contains(&wire::CAPABILITY_NPC_SERVICE_V1),
        ..Default::default()
    };
    for &step in steps {
        tokio::time::sleep(Duration::from_millis(260)).await;
        let roster = session.world_entities().ok_or("W16 lost NPC roster")?;
        let entry = harness_support::exact_visible_actor(roster.iter(), actor, name)?;
        if entry.kind != EntityKind::Npc || entry.position != target {
            return Err(format!("W16 actor {actor:?} moved or changed kind: {entry:?}").into());
        }
        let command = session.next_command_id();
        let intent =
            ui::request(&mut panel, actor, step.0).ok_or("W16 talk control unavailable")?;
        let disposition = npc_dialogue::send_talk(session, &intent).await?;
        panel.result(disposition);
        let sequence = session.last_server_sequence();
        if disposition != wire::NpcIntentDisposition::Ok {
            return Err(format!(
                "W16 talk command_id={command} server_sequence={sequence} result={disposition:?}"
            )
            .into());
        }
        let conversation = tokio::time::timeout(Duration::from_secs(5), async {
            loop {
                let mut answer = None;
                for event in next_publication(session, Duration::from_secs(5)).await? {
                    match event {
                        SessionEvent::NpcConversation(delta) => {
                            if sequence.checked_add(1) != Some(delta.server_sequence)
                                || answer.replace(delta.value).is_some()
                            {
                                return Err("W16 late or duplicate dialogue publication".into());
                            }
                        }
                        other => {
                            check_collateral(&other)?;
                            if let Some((_, position)) = spatial_position(&other) {
                                expect_position("during-dialogue", position, landing)?;
                            }
                        }
                    }
                }
                if let Some(answer) = answer {
                    return Ok::<_, Box<dyn std::error::Error>>(answer);
                }
            }
        })
        .await??;
        validate_reply(actor, step, &conversation)?;
        panel.apply(conversation);
        if !panel.visible()
            || ui::panel_text(&panel) != step.1
            || panel.pending
            || panel.target != (step.0 != "bye").then_some(actor)
            || panel.open != (step.0 != "bye")
        {
            return Err(format!("W16 rendered dialogue mismatch: {panel:?}").into());
        }
        expect_position(step.0, session.world_spatial().actor_position, landing)?;
    }
    Ok(())
}

fn spatial_position(event: &SessionEvent) -> Option<(u64, ActorPosition)> {
    match event {
        SessionEvent::WorldSpatial(delta) => {
            Some((delta.server_sequence, delta.value.actor_position))
        }
        SessionEvent::WorldSpatialEntities(delta) => {
            Some((delta.server_sequence, delta.value.actor_position))
        }
        _ => None,
    }
}

fn check_collateral(event: &SessionEvent) -> TestResult {
    if matches!(
        event,
        SessionEvent::Inventory(_)
            | SessionEvent::ContainerViews(_)
            | SessionEvent::OpenContainer(_)
            | SessionEvent::PlayerTrade(_)
            | SessionEvent::NpcTradeWindow(_)
            | SessionEvent::NpcConversation(_)
            | SessionEvent::QuestLog(_)
            | SessionEvent::AchievementEarned(_)
    ) {
        return Err(format!("W16 unexpected publication: {event:?}").into());
    }
    Ok(())
}

pub(super) async fn wait_combat_clear<S: oteryn_dev_client::native_session::SessionStream>(
    session: &mut Session<S>,
    landing: ActorPosition,
) -> TestResult {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(65);
    loop {
        let combat = session.combat_state().ok_or("W16 combat state absent")?;
        if !combat.in_fight {
            return Ok(());
        }
        let remaining = deadline
            .checked_duration_since(tokio::time::Instant::now())
            .ok_or("W16 combat lock still active before logout")?;
        for event in next_publication(session, remaining).await? {
            check_collateral(&event)?;
            if let Some((_, position)) = spatial_position(&event) {
                expect_position("combat-clear", position, landing)?;
            }
        }
    }
}

pub(super) fn check_logout_tail<S: oteryn_dev_client::native_session::SessionStream>(
    session: &mut Session<S>,
    landing: ActorPosition,
) -> TestResult {
    for event in session.take_events() {
        check_collateral(&event)?;
        if let Some((_, position)) = spatial_position(&event) {
            expect_position("through-logout", position, landing)?;
        }
    }
    Ok(())
}

async fn journey(
    clients: &SeamClients<'_>,
    world: &BundleWorld,
    occupied: &std::collections::BTreeSet<TilePos>,
) -> TestResult<String> {
    let fixture = character_prep::dedicated_character(clients, "NODE_BOOT_W16_ACCOUNT").await?;
    let fixture_clients = fixture.clients(clients);
    let initial = &fixture_clients;
    let capture = oteryn_dev_client::WireCapture::default();
    let mut client = connect_character_recording(initial, 0x8b, 0, Some(capture.clone())).await?;
    let session = client.join_snapshot().game_session_id;
    let inventory = client.inventory().cloned();
    let containers = client.session_mut().container_views().cloned();
    let stored_inventory = durable_inventory(initial).await?;
    drive(client.session_mut(), world, occupied, true).await?;
    harness_support::asserted_logout(&mut client, initial.url).await?;
    check_logout_tail(client.session_mut(), LANDING)?;
    if client.inventory() != inventory.as_ref()
        || client.session_mut().container_views() != containers.as_ref()
    {
        return Err("W16 inventory changed during the live journey".into());
    }
    drop(client);
    let (server, commands) = capture.finish().await?;
    require_committed_position(initial, LANDING).await?;
    if durable_inventory(initial).await? != stored_inventory {
        return Err("W16 committed inventory or nested placement changed".into());
    }
    let mut fresh = connect_character(initial, 0x8a, 0).await?;
    if fresh.join_snapshot().game_session_id == session {
        return Err("W16 relog reused the original session".into());
    }
    expect_position(
        "relog-walk-landing",
        fresh.world_spatial().actor_position,
        LANDING,
    )?;
    require_committed_position(initial, LANDING).await?;
    if let Some(snapshot) = fresh
        .session_mut()
        .gated_snapshot(wire::STATE_DOMAIN_NPC_CONVERSATION)
    {
        let conversation = wire::decode_npc_conversation(&snapshot.payload)
            .map_err(|error| format!("W16 invalid relog conversation snapshot: {error:?}"))?;
        require_closed_relog_conversation(&conversation)?;
    }
    if fresh.inventory() != inventory.as_ref()
        || fresh.session_mut().container_views() != containers.as_ref()
        || durable_inventory(initial).await? != stored_inventory
    {
        return Err("W16 relog inventory mismatch".into());
    }
    wait_combat_clear(fresh.session_mut(), LANDING).await?;
    harness_support::asserted_logout(&mut fresh, initial.url).await?;
    check_logout_tail(fresh.session_mut(), LANDING)?;
    let directory = Path::new(&required("E2E_ALL_CAPTURE_DIR")?).join("w16");
    std::fs::create_dir(&directory)?;
    for (name, bytes) in [
        ("server", server.as_slice()),
        ("commands", commands.as_slice()),
        ("character", initial.characters[0].as_slice()),
    ] {
        use std::io::Write;
        std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(directory.join(name))?
            .write_all(bytes)?;
    }
    let proof = capture_proof(&server, &commands, &initial.characters[0]);
    let session = uuid_text(session.as_bytes());
    Ok(format!(
        "live-capture={} session={session} sha256={proof}",
        directory.display()
    ))
}

fn require_closed_relog_conversation(conversation: &wire::NpcConversation) -> TestResult {
    if conversation.open.is_some() || !conversation.lines.is_empty() {
        return Err("W16 fresh admission restored a conversation".into());
    }
    Ok(())
}

pub(super) async fn durable_inventory(
    clients: &SeamClients<'_>,
) -> TestResult<Vec<serde_json::Value>> {
    let mut database = sqlx::PgConnection::connect(clients.url).await?;
    Ok(sqlx::query_scalar(
        "WITH RECURSIVE placements AS (
            SELECT item_instance_id, to_jsonb(s) AS placement FROM game_character_equipment_slots s
             WHERE character_id=encode($1,'hex')::uuid
            UNION ALL
            SELECT item_instance_id, to_jsonb(s) FROM game_item_container_slots s
             WHERE character_id=encode($1,'hex')::uuid
            UNION ALL
            SELECT item_instance_id, to_jsonb(s) FROM game_item_character_inbox_locations s
             WHERE character_id=encode($1,'hex')::uuid AND world_id=encode($2,'hex')::uuid
        ), edges AS (
            SELECT item_instance_id, parent_item_instance_id, to_jsonb(e) AS placement
             FROM game_item_container_entries e
             WHERE character_id=encode($1,'hex')::uuid
            UNION ALL
            SELECT item_instance_id, parent_item_instance_id, to_jsonb(e)
             FROM game_item_nested_entries e WHERE world_id=encode($2,'hex')::uuid
        ), held AS (
            SELECT item_instance_id, placement FROM placements
            UNION
            SELECT e.item_instance_id, e.placement FROM edges e
             JOIN held h ON h.item_instance_id=e.parent_item_instance_id
        )
        SELECT jsonb_build_object('item', to_jsonb(i), 'placement', h.placement)
         FROM held h JOIN game_item_instances i USING (item_instance_id)
         ORDER BY i.item_instance_id, h.placement",
    )
    .bind(clients.characters[0].as_slice())
    .bind(clients.world.as_slice())
    .fetch_all(&mut database)
    .await?)
}

pub(super) async fn require_committed_position(
    clients: &SeamClients<'_>,
    landing: ActorPosition,
) -> TestResult {
    let mut database = sqlx::PgConnection::connect(clients.url).await?;
    let saved: (i32, i32, i16) = sqlx::query_as(
        "SELECT tile_x, tile_y, tile_floor FROM game_character_last_positions
         WHERE character_id=encode($1,'hex')::uuid AND world_id=encode($2,'hex')::uuid",
    )
    .bind(clients.characters[0].as_slice())
    .bind(clients.world.as_slice())
    .fetch_one(&mut database)
    .await?;
    if saved != (landing.x, landing.y, landing.floor) {
        return Err(format!("W16 committed landing expected={landing:?} actual={saved:?}").into());
    }
    Ok(())
}

fn capture_proof(server: &[u8], commands: &[u8], character: &[u8]) -> String {
    let mut digest = Sha256::new();
    for bytes in [server, commands, character] {
        digest.update(Sha256::digest(bytes));
    }
    digest
        .finalize()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

fn qualification_bundle() -> TestResult<(&'static BundleWorld, std::collections::BTreeSet<TilePos>)>
{
    let bytes = std::fs::read(required("NODE_BOOT_WORLD_BUNDLE")?)?;
    let metadata = oteryn_world_bundle::bundle::visit(&bytes, |_, _| Ok(()))?;
    let world = load_world(
        bytes,
        &serde_json::from_slice(&std::fs::read(required("NODE_BOOT_WORLD_PIN")?)?)?,
        WorldId::decode(
            &crate::node::uuid_bytes(&required("NODE_BOOT_WORLD_ID")?)
                .ok_or("invalid W16 world id")?,
        )?,
        ChannelId::decode(
            &crate::node::uuid_bytes(&required("NODE_BOOT_CHANNEL_ID")?)
                .ok_or("invalid W16 channel id")?,
        )?,
    )?;
    Ok((world, occupied_cells(&metadata.npcs, &metadata.spawns)))
}

#[test]
#[ignore = "requires this invocation's live W16 capture"]
fn w16_native_dialogue_replay() -> TestResult {
    let directory = Path::new(&required("E2E_ALL_CAPTURE_DIR")?).join("w16");
    let server = std::fs::read(directory.join("server"))?;
    let commands = std::fs::read(directory.join("commands"))?;
    let character = std::fs::read(directory.join("character"))?;
    if capture_proof(&server, &commands, &character) != required("NODE_BOOT_W16_CAPTURE_PROOF")? {
        return Err("W16 replay bytes differ from the live capture verdict".into());
    }
    let expected_session = required("NODE_BOOT_W16_CAPTURE_SESSION")?;
    let character_id = crate::foundation::CharacterId::decode(&character)?;
    let (world, occupied) = qualification_bundle()?;
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?
        .block_on(harness_support::replay_production_path(
            &server,
            &commands,
            oteryn_dev_client::native_session::Admission {
                appearance_items: None,
                schema_revision: 1,
                character_id,
                admission_material: b"offline-replay",
                client_build_id: "oteryn-dev-client/world-qualification",
                supported_capabilities: oteryn_dev_client::CLIENT_SUPPORTED_CAPABILITIES,
                deadline: Duration::from_secs(5),
            },
            async |session| {
                if uuid_text(session.join_snapshot().game_session_id.as_bytes()) != expected_session
                {
                    return Err("W16 replay admission belongs to a different session".into());
                }
                drive(session, world, &occupied, false).await?;
                harness_support::asserted_replay_logout(session).await?;
                check_logout_tail(session, LANDING)
            },
        ))
}

pub(super) async fn run_packet(
    clients: &SeamClients<'_>,
    world: &BundleWorld,
    occupied: &std::collections::BTreeSet<TilePos>,
) {
    match verdict::indexed_timeout(
        // The approach is roughly a thousand paced commands. Each command retains its own deadline.
        Duration::from_secs(3600),
        verdict::observe(journey(clients, world, occupied)),
    )
    .await
    {
        Ok(Ok(observed)) => evidence(&format!(
            "e2e_capture scenario=W16.client status=CAPTURED evidence={observed}"
        )),
        Ok(Err(error)) => evidence(&format!(
            "e2e_all scenario=W16.client status=FAIL evidence={}",
            error.to_string().replace(' ', "_")
        )),
        Err(_) => evidence("e2e_all scenario=W16.client status=FAIL evidence=timeout"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore = "requires the compiled W16 qualification bundle"]
    fn w16_compiled_town_to_wayland_route() -> TestResult {
        let (world, occupied) = qualification_bundle()?;
        assert!(
            occupied.contains(&TilePos {
                x: 32950,
                y: 32095,
                floor: 6,
            }),
            "route planner must exclude the live blocked tile beside Pyro Peter"
        );
        let previous = approach_route(position(TOWN), |cell, direction| {
            destination(world, cell, direction)
        })?;
        let mut cell = TOWN;
        let mut crossed_occupant = false;
        for (index, direction) in previous.into_iter().enumerate() {
            cell = destination(world, cell, direction).ok_or("missing legacy edge")?;
            if occupied.contains(&cell) {
                println!(
                    "W16 terrain-only route enters an authored occupant cell at STEP {}: {cell:?}",
                    index + 1
                );
                crossed_occupant = true;
            }
        }
        assert!(
            crossed_occupant,
            "qualification bundle no longer reproduces the terrain-only planning gap"
        );
        let next = |cell, direction| approach_landing(world, &occupied, cell, direction);
        let route = approach_route(position(TOWN), next)?;
        let mut at = TOWN;
        for &direction in &route {
            at = destination(world, at, direction).ok_or("missing planned edge")?;
            assert!(
                !occupied.contains(&at),
                "route enters an authored occupant cell"
            );
        }
        assert_eq!(position(at), APPROACH);
        println!("W16 town-to-Wayland STEP count={}", route.len());
        assert!(!route.is_empty());
        Ok(())
    }

    #[test]
    fn staged_admission_and_broken_approach_both_fail() {
        assert!(
            approach_route(APPROACH, |_, _| panic!(
                "staged admission reached the route planner"
            ))
            .is_err()
        );
        assert!(approach_route(position(TOWN), |_, _| None).is_err());
    }

    #[test]
    fn relog_rejects_stale_dialogue() -> TestResult {
        let mut conversation = wire::NpcConversation::default();
        require_closed_relog_conversation(&conversation)?;
        conversation.lines.push("stale greeting".to_owned());
        assert!(require_closed_relog_conversation(&conversation).is_err());
        Ok(())
    }

    #[test]
    fn wayland_requires_global_tile_npc_kind_and_exact_name() {
        assert!(is_wayland(EntityKind::Npc, Some(NAME), VENORE));
        assert!(!is_wayland(EntityKind::Npc, Some("Another NPC"), VENORE));
        assert!(!is_wayland(EntityKind::Creature, Some(NAME), VENORE));
        assert!(!is_wayland(
            EntityKind::Npc,
            Some(NAME),
            ActorPosition {
                x: 32961,
                y: 32076,
                ..VENORE
            }
        ));
    }

    #[test]
    fn dialogue_rejects_greeting_as_name_extra_lines_and_confirmation() {
        let npc = EntityRef {
            identity: [1; 16],
            generation: 1,
        };
        let mut dialogue = wire::NpcConversation {
            open: Some((npc, wire::NpcConversationState::Open)),
            lines: vec![STEPS[2].1.into()],
        };
        assert!(validate_reply(npc, STEPS[2], &dialogue).is_ok());
        dialogue.lines.push("extra".into());
        assert!(validate_reply(npc, STEPS[2], &dialogue).is_err());
        dialogue.lines = vec![STEPS[0].1.into()];
        assert!(validate_reply(npc, STEPS[2], &dialogue).is_err());
        dialogue.open = Some((npc, wire::NpcConversationState::Confirming));
        assert!(validate_reply(npc, STEPS[0], &dialogue).is_err());
        dialogue.lines = vec![STEPS[3].1.into()];
        assert!(validate_reply(npc, STEPS[3], &dialogue).is_err());
        dialogue.open = None;
        assert!(validate_reply(npc, STEPS[3], &dialogue).is_ok());
    }

    #[test]
    fn a_displaced_position_cannot_become_the_relog_baseline() {
        assert!(expect_position("after-name", LANDING, LANDING).is_ok());
        assert!(expect_position("after-name", APPROACH, LANDING).is_err());
        assert!(expect_position("relog", APPROACH, LANDING).is_err());
    }
}
