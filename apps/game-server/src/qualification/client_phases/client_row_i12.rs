//! I12: a carried pick refines one shiny stone and the native client renders the live result.
use super::full_e2ef3::RouteSteps;
use super::full_e2ef3::full_e2ef3_e2ei_d::{LUBO_SHOP, buy_from_lubo, hunt_for, load_hunt_world};
use super::harness_support::{CapacityAssertions, CapacityChange, capacity_baseline};
use super::*;
use oteryn_dev_client::native_session::{Admission, Session};
use oteryn_dev_client::{DevClientSession, SessionEvent, WireCapture, native_session::read_frame};
use oteryn_protocol_oteryn::item_view::{self, CharacterInventory, ItemEntry};
use oteryn_protocol_oteryn::world_object::{
    MapUseTarget, UseDisposition, UseIntent, UseTarget, encode_item_use_intent,
};
use sha2::{Digest, Sha256};

// D1199 fixes the level-one Global/Newhaven baseline at 600 oz.
const CAPACITY: u64 = 60_000;
const PICK: u32 = 3456;
const SHINY_STONE: u32 = 10310;
// https://tibia.fandom.com/wiki/Shiny_Stone/Refining_Statistics
const REWARDS: [u32; 4] = [3028, 3031, 3035, 3043];
const REPLAY: &str =
    "play::tests::feature_0015_item_use::pick_refining_replays_real_inventory_payload";

pub(super) async fn connect_for_capture<S: oteryn_dev_client::native_session::SessionStream>(
    clients: &SeamClients<'_>,
    tag: u8,
    index: usize,
    supported_capabilities: &[u32],
    wrap: impl FnOnce(tokio_rustls::client::TlsStream<TcpStream>) -> S,
) -> TestResult<Session<S>> {
    wait_character_released(clients, index).await?;
    let generation = platform_generation(clients.descriptor, &clients.accounts[index]).await?;
    let (nonce, attempt) = fresh_grant_material(tag)?;
    let grant = Grant {
        signing: clients.signing,
        key_id: clients.key_id,
        account_id: &clients.accounts[index],
        character_id: clients.characters[index],
        world_id: clients.world,
        channel_id: clients.channel,
        security_generation: generation,
        scope_generation: clients.scope_generation,
        nonce,
        attempt,
    };
    let token = sign_grant(&grant, now_seconds()?);
    let deadline = Duration::from_secs(20);
    let connector = connector(clients.certificate, &EXACT)?;
    let server_name = ServerName::try_from("localhost")?;
    let stream = tokio::time::timeout(deadline, async {
        let tcp = TcpStream::connect(clients.address).await?;
        connector.connect(server_name, tcp).await
    })
    .await??;
    if stream.get_ref().1.alpn_protocol() != EXACT.alpn {
        return Err("capture admission ALPN mismatch".into());
    }
    let session = Session::admit(
        wrap(stream),
        Admission {
            appearance_items: None,
            schema_revision: 1,
            character_id: CharacterId::decode(&clients.characters[index])?,
            admission_material: token.as_bytes(),
            client_build_id: "oteryn-dev-client/replay-qualification",
            supported_capabilities,
            deadline,
        },
    )
    .await?;
    verdict::Harness::global().progress("admission");
    Ok(session)
}

pub(super) async fn run_packet(clients: &SeamClients<'_>) {
    let started = std::time::Instant::now();
    let result =
        verdict::indexed_timeout(Duration::from_secs(360), verdict::observe(journey(clients)))
            .await;
    let (status, detail) = match result {
        Ok(Ok(())) => ("PASS", "committed-inventory-delta-replayed".to_owned()),
        Ok(Err(error)) => ("FAIL", error.to_string().replace([' ', '\n', '\r'], "_")),
        Err(_) => ("FAIL", "timeout".to_owned()),
    };
    for row in ["I12.full", "I12.client"] {
        evidence(&format!(
            "SEAM_EVIDENCE e2e_all scenario={row} status={status} seconds={:.3} evidence={} detail={detail}",
            started.elapsed().as_secs_f64(),
            if status == "PASS" {
                "replay:pick_refining_replays_real_inventory_payload"
            } else {
                "i12-journey-failed"
            }
        ));
    }
}

async fn journey(clients: &SeamClients<'_>) -> TestResult {
    use sqlx::Connection;

    let root = std::env::var_os("E2E_ALL_CAPTURE_DIR").ok_or("missing I12 capture directory")?;
    let root = Path::new(&root);
    if std::fs::read_dir(root)?.next().is_some() {
        return Err("I12 capture directory is not empty".into());
    }
    let replay =
        std::env::var_os("OTERYN_I12_REPLAY_BIN").ok_or("missing I12 replay executable")?;
    let url = required("NODE_BOOT_DATABASE_URL")?;
    let mut db = sqlx::PgConnection::connect(&url).await?;
    let identity = character_prep::dedicated_character(clients, "NODE_BOOT_Q_I12_ACCOUNT").await?;
    let clients = &identity.clients(clients);
    let character = uuid_text(&clients.characters[0]);
    let decision_root = crate::content::qualify_selected_native_gameplay_room(
        WorldId::decode(&clients.world)?,
        native_input()?,
    )?
    .compiled()
    .server_digest();
    check_petrologist(&mut db, &character, None).await?;
    let achievements_before = acquire_inputs(clients, &mut db, &url, &character).await?;

    let capture = WireCapture::default();
    let mut client =
        connect_released_character_recording(clients, 0xc3, 0, Some(capture.clone())).await?;
    let session = uuid_text(client.join_snapshot().game_session_id.as_bytes());
    let admission_wire = capture.inspect(|wire, _, _| wire.to_vec())?;
    let first = read_frame(&mut admission_wire.as_slice()).await?;
    let accepted = oteryn_protocol_oteryn::decode_wire_envelope(&first)?;
    let trace = oteryn_protocol_oteryn::decode_server_accepted(accepted.payload())?
        .connection_trace
        .map_or_else(|| "unavailable".to_owned(), |trace| uuid_text(&trace));
    evidence(&format!("I12_WIRE session={session} trace={trace}"));
    let index = provisioning::item_index()?;
    let [pick_ref, stone_ref] =
        [PICK, SHINY_STONE].map(|id| provisioning::item_reference(&index, id));
    let (pick_ref, stone_ref) = (pick_ref?, stone_ref?);
    let rewards = REWARDS
        .into_iter()
        .map(|id| provisioning::item_reference(&index, id))
        .collect::<Result<Vec<_>, _>>()?;
    let before = client.inventory().ok_or("no admitted inventory")?.clone();
    let exact = |reference| -> TestResult<ItemEntry> {
        let mut entries = before
            .entries
            .iter()
            .filter(|entry| entry.item_definition_ref == reference);
        let item = *entries.next().ok_or("missing carried refining input")?;
        if item.count.get() != 1 || entries.next().is_some() {
            return Err("refining input is not unique".into());
        }
        Ok(item)
    };
    let pick = exact(pick_ref)?;
    let stone = exact(stone_ref)?;
    let durable_before = carried(&mut db, &character).await?;
    let carried_before = global_carried_weight(&durable_before)?;
    let stone_key = format!("oteryn:item.tibia.i{SHINY_STONE}");
    let stones = durable_before
        .iter()
        .filter(|(_, key, _, _)| *key == stone_key)
        .collect::<Vec<_>>();
    let [(instance, _, 1, _)] = stones.as_slice() else {
        return Err("expected exactly one durable input stone before USE".into());
    };
    let stone_id = crate::durability::character_authority::uuid_text(instance)
        .map_err(|_| "invalid durable input stone UUID")?;
    let expected_draw = refining_decision(decision_root, stone_id);

    let (level, vocation): (i64, String) = sqlx::query_as(
        "SELECT p.level, b.vocation FROM game_character_progression_state p
         JOIN game_character_build_state b USING (character_id) WHERE p.character_id=$1::uuid",
    )
    .bind(&character)
    .fetch_one(&mut db)
    .await?;
    if (level, vocation.as_str()) != (1, "sorcerer") {
        return Err("I12 requires the fresh level-one Sorcerer fixture".into());
    }
    let admitted_sequence = client.session_mut().last_server_sequence();
    wait_capacity(&mut client, carried_before, admitted_sequence + 1).await?;
    let open_before = client.session_mut().open_container().cloned();
    let payload = encode_item_use_intent(&UseIntent {
        target: UseTarget::Item(pick.handle),
        use_with: None,
        use_with_map_item: Some(MapUseTarget::Item(stone.handle)),
        use_with_position: None,
    })
    .map_err(|error| format!("pick intent: {error:?}"))?;
    let command = client.session_mut().next_command_id();
    evidence(&format!(
        "I12_STEP phase=refine_use session={session} command_id={command} pick={} stone={}",
        pick.handle, stone.handle
    ));
    let reply = client.session_mut().world_context_use(&payload).await?;
    evidence(&format!(
        "I12_USE_RESULT session={session} command_id={} status={:?} payload={:02x?} server_sequence={}",
        reply.command_id, reply.status, reply.payload, reply.server_sequence
    ));
    let disposition = oteryn_protocol_oteryn::world_object::decode_use_result(&reply.payload)
        .map_err(|error| format!("pick reply: {error:?}"))?;
    if reply.command_id != command
        || reply.status != CommandStatus::Accepted
        || disposition != UseDisposition::Committed
    {
        return Err(format!("pick refine returned {:?}/{disposition:?}", reply.status).into());
    }
    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    let mut inventory = None;
    let mut capacity_seen = false;
    while inventory.is_none() || !capacity_seen {
        let events = client
            .wait_for_events(deadline.saturating_duration_since(tokio::time::Instant::now()))
            .await
            .inspect_err(|_| {
                evidence(&format!(
                    "I12_PUBLICATION_WAIT trace={trace} command_id={command} inventory_seen={} capacity_seen={capacity_seen}",
                    inventory.is_some(),
                ));
            })?;
        for event in events {
            match event {
                SessionEvent::Inventory(delta) => {
                    evidence(&format!(
                        "I12_INVENTORY_RECEIVED trace={trace} command_id={command} server_sequence={}",
                        delta.server_sequence
                    ));
                    if inventory.replace(delta).is_some() {
                        return Err("duplicate inventory publication after refining".into());
                    }
                }
                SessionEvent::InventoryCapacity(delta) => {
                    evidence(&format!(
                        "I12_CAPACITY_RECEIVED trace={trace} command_id={command} server_sequence={} value={:?}",
                        delta.server_sequence, delta.value
                    ));
                    capacity_seen = true;
                }
                _ => {}
            }
        }
    }
    let delta = inventory.ok_or("missing inventory publication")?;
    if delta.server_sequence != reply.server_sequence + 1 {
        return Err("inventory publication did not immediately follow the USE result".into());
    }
    let after = delta.value;
    let reward = check_inventory(&before, &after, pick, stone, &rewards)?;
    if client.inventory() != Some(&after)
        || client.session_mut().open_container() != open_before.as_ref()
    {
        return Err("unexpected live state after refining".into());
    }
    let reward_id = REWARDS[rewards
        .iter()
        .position(|item| *item == reward)
        .ok_or("unknown reward")?];
    let weight_delta =
        i64::from(global_weight(reward_id)?) - i64::from(global_weight(SHINY_STONE)?);
    let carried_after = carried_before
        .checked_add_signed(weight_delta)
        .ok_or("invalid refining weight change")?;
    let initial_capacity =
        oteryn_protocol_oteryn::inventory_capacity::InventoryCapacity::from_carried(
            CAPACITY,
            carried_before,
        )
        .ok_or("invalid initial capacity")?;
    let final_capacity =
        oteryn_protocol_oteryn::inventory_capacity::InventoryCapacity::from_carried(
            CAPACITY,
            carried_after,
        )
        .ok_or("invalid final capacity")?;
    harness_support::asserted_logout(&mut client, &url).await?;
    if trace == "unavailable" {
        return Err("I12 requires the connection trace for inventory publication".into());
    }
    let original_draw = require_direct_publication(&trace, command, reply.server_sequence)?;
    require_draw_provenance(expected_draw, original_draw)?;
    let (wire, sent, reads) = capture.inspect(|incoming, outgoing, reads| {
        (incoming.to_vec(), outgoing.to_vec(), reads.to_vec())
    })?;
    let mut commands = sent.as_slice();
    read_frame(&mut commands).await?; // Never write ClientBootstrap's signed grant to disk.
    let selected = client.session_mut().selected_capabilities();
    let mut capacity =
        capacity_baseline(selected, CAPACITY, carried_before, admitted_sequence + 1)?;
    check_frames(
        &wire,
        admitted_sequence,
        Some((reply.server_sequence, command, weight_delta)),
        &mut capacity,
    )
    .await?;

    check_petrologist(&mut db, &character, Some(1)).await?;
    let rejoin_capture = WireCapture::default();
    let mut rejoined =
        connect_released_character_recording(clients, 0xc4, 0, Some(rejoin_capture.clone()))
            .await?;
    if uuid_text(rejoined.join_snapshot().game_session_id.as_bytes()) == session {
        return Err("refining relog reused its original GameSession".into());
    }
    if without_handles(rejoined.inventory().ok_or("missing relog inventory")?)
        != without_handles(&after)
    {
        return Err("fresh admission inventory differs from committed refining state".into());
    }
    check_petrologist(&mut db, &character, Some(1)).await?;
    evidence(&format!(
        "I12_PETROLOGIST character={character} progress=1 phase=fresh_relog"
    ));
    let durable_after = carried(&mut db, &character).await?;
    check_durable(
        &mut db,
        &character,
        &session,
        command,
        &durable_before,
        &durable_after,
        reward_id,
        original_draw,
        &Sha256::digest(&payload),
    )
    .await?;
    let relog_sequence = rejoined.session_mut().last_server_sequence();
    wait_capacity(&mut rejoined, carried_after, relog_sequence + 1).await?;
    if achievement_page(&mut rejoined).await? != achievements_before {
        return Err("fresh admission achievement page changed after one refinement".into());
    }
    harness_support::asserted_logout(&mut rejoined, &url).await?;
    let rejoin_wire = rejoin_capture.inspect(|wire, _, _| wire.to_vec())?;
    let mut rejoin_capacity = capacity_baseline(
        rejoined.session_mut().selected_capabilities(),
        CAPACITY,
        carried_after,
        relog_sequence + 1,
    )?;
    check_frames(&rejoin_wire, relog_sequence, None, &mut rejoin_capacity).await?;
    check_petrologist(&mut db, &character, Some(1)).await?;
    if carried(&mut db, &character).await? != durable_after {
        return Err("refining inventory changed during the final logout".into());
    }

    let bootstrap = sent.len() - commands.len();
    let mut boundaries = String::new();
    for (server, client) in reads {
        use std::fmt::Write as _;
        writeln!(
            boundaries,
            "{server} {}",
            client
                .checked_sub(bootstrap)
                .ok_or("server read before ClientBootstrap")?
        )?;
    }
    let identity = format!(
        "{character} {session} {} {} {reward} {} {}",
        pick.handle, stone.handle, initial_capacity.free, final_capacity.free,
    );
    let mut seals = Vec::new();
    for (name, bytes) in [
        ("i12-server.bin", wire.as_slice()),
        ("i12-command.bin", commands),
        ("i12-boundaries.txt", boundaries.as_bytes()),
        ("i12-identity.txt", identity.as_bytes()),
    ] {
        write_capture(root, name, bytes)?;
        seals.push(
            Sha256::digest(bytes)
                .iter()
                .map(|byte| format!("{byte:02x}"))
                .collect::<String>(),
        );
    }
    let seals = seals.join(" ");
    evidence(&format!(
        "I12_CAPTURE session={session} directory={}",
        root.display()
    ));

    let report = tokio::task::spawn_blocking(move || {
        std::process::Command::new(replay)
            .args(["--ignored", "--exact", REPLAY, "--nocapture"])
            .env("OTERYN_I12_SESSION", session)
            .env("OTERYN_I12_CAPTURE_DIGESTS", seals)
            .output()
    })
    .await??;
    let mut log = report.stdout;
    log.extend(report.stderr);
    write_capture(root, "i12-replay.log", &log)?;
    let log = String::from_utf8_lossy(&log);
    evidence(log.trim());
    if !report.status.success()
        || !log
            .lines()
            .any(|line| line == format!("test {REPLAY} ... ok"))
        || !log.lines().any(|line| {
            line.starts_with("test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured;")
        })
    {
        return Err(format!("I12 named replay failed: {}", report.status).into());
    }
    Ok(())
}

async fn acquire_inputs(
    clients: &SeamClients<'_>,
    db: &mut sqlx::PgConnection,
    url: &str,
    character: &str,
) -> TestResult<oteryn_protocol_oteryn::account_achievements::AccountAchievementsResult> {
    const GOLD: u32 = 3031;
    const FIXTURE_GOLD: u32 = 100;
    // Lubo's Global pick offer costs 50 gold (TibiaWiki, Lubo).
    const PICK_PRICE: u32 = 50;
    let (metadata, world) = load_hunt_world(clients)?;
    let shop = LUBO_SHOP;
    let placement = [
        StepDirection::South,
        StepDirection::West,
        StepDirection::East,
        StepDirection::North,
    ]
    .into_iter()
    .filter_map(|direction| destination(&world.bundle, shop, direction))
    .find(|at| at.floor == shop.floor)
    .ok_or("I12 Lubo has no authored adjacent placement tile")?;
    let mut setup = connect_character(clients, 0xc2, 0).await?;
    evidence(&format!(
        "FIXTURE row=I12 character={character} item={GOLD} count={FIXTURE_GOLD}"
    ));
    character_prep::grant_item(&setup, GOLD, FIXTURE_GOLD).await?;
    harness_support::asserted_logout(&mut setup, url).await?;
    evidence(&format!(
        "FIXTURE_PLACEMENT row=I12 character={character} tile={placement:?}"
    ));
    let placed = sqlx::query(
        "UPDATE game_character_last_positions
         SET tile_x=$2, tile_y=$3, tile_floor=$4, write_sequence=write_sequence+1
         WHERE character_id=$1::uuid",
    )
    .bind(character)
    .bind(i32::from(placement.x))
    .bind(i32::from(placement.y))
    .bind(-i16::from(placement.floor))
    .execute(db)
    .await?;
    if placed.rows_affected() != 1 {
        return Err("I12 placement must update exactly one released character".into());
    }

    let mut live = connect_character(clients, 0xc5, 0).await?;
    if tile(live.world_spatial().actor_position)? != placement {
        return Err("I12 admission did not use the planned Lubo fixture tile".into());
    }
    let index = provisioning::item_index()?;
    let pick = provisioning::item_reference(&index, PICK)?;
    let gold = provisioning::item_reference(&index, GOLD)?;
    let stone = provisioning::item_reference(&index, SHINY_STONE)?;
    let has = |client: &DevClientSession, item| {
        client.inventory().is_some_and(|inventory| {
            inventory
                .entries
                .iter()
                .any(|entry| entry.item_definition_ref == item)
        })
    };
    if has(&live, pick) || has(&live, stone) {
        return Err("I12 inputs must be acquired on the live session".into());
    }
    let carried_gold = |client: &DevClientSession| -> TestResult<u32> {
        Ok(client
            .inventory()
            .ok_or("I12 acquisition admission is missing its inventory")?
            .entries
            .iter()
            .filter(|entry| entry.item_definition_ref == gold)
            .map(|entry| u32::from(entry.count.get()))
            .sum())
    };
    if carried_gold(&live)? != FIXTURE_GOLD {
        return Err("I12 fixture did not publish exactly 100 gold".into());
    }
    evidence("I12_STEP phase=buy_pick");
    buy_from_lubo(
        &mut live,
        &world.bundle,
        pick,
        gold,
        1,
        u64::from(PICK_PRICE),
        RouteSteps::Once,
    )
    .await?;
    if carried_gold(&live)? != FIXTURE_GOLD - PICK_PRICE {
        return Err("I12 pick purchase did not debit exactly 50 gold".into());
    }
    evidence("I12_STEP phase=hunt_shiny_stone");
    hunt_for(
        &mut live,
        world,
        &metadata.spawns,
        SHINY_STONE,
        RouteSteps::Once,
        |client| has(client, stone),
    )
    .await?;

    let deadline = tokio::time::Instant::now() + Duration::from_secs(150);
    verdict::Harness::global().bounded_wait(deadline, "I12-natural-fight-expiry");
    while !live
        .session_mut()
        .combat_state()
        .is_some_and(|state| !state.in_fight)
    {
        if tokio::time::Instant::now() >= deadline {
            return Err("I12 combat lock did not expire before the asserted logout".into());
        }
        live.service_liveness(Duration::from_secs(1)).await?;
    }
    let achievements = achievement_page(&mut live).await?;
    harness_support::asserted_logout(&mut live, url).await?;
    Ok(achievements)
}

async fn achievement_page(
    client: &mut DevClientSession,
) -> TestResult<oteryn_protocol_oteryn::account_achievements::AccountAchievementsResult> {
    use oteryn_dev_client::client_runtime::account_achievements::Response;
    let Response::Page(page) = client.session_mut().account_achievements(0).await? else {
        return Err("I12 account achievement page was refused".into());
    };
    if page != Default::default() {
        return Err(
            format!("I12 dedicated account must have zero earned achievements: {page:?}").into(),
        );
    }
    Ok(page)
}

fn require_direct_publication(trace: &str, command: u64, sequence: u64) -> TestResult<u64> {
    use std::io::BufRead as _;
    let path = required("NODE_BOOT_ASSERTED_LOGOUT_LOG")?;
    let log = std::io::BufReader::new(std::fs::File::open(path)?);
    check_use_evidence(log.lines(), trace, command, sequence)
}

fn check_use_evidence(
    lines: impl IntoIterator<Item = std::io::Result<String>>,
    trace: &str,
    command: u64,
    sequence: u64,
) -> TestResult<u64> {
    let trace = format!("trace={trace}");
    let command = format!("command_id={command}");
    let expected = [
        format!("result_sequence={sequence}"),
        format!("inventory_sequence={}", sequence + 1),
        format!("server_sequence={}", sequence + 2),
    ];
    let mut published = false;
    let mut draw = None;
    for line in lines {
        let line = line?;
        let fields: Vec<_> = line.split_ascii_whitespace().collect();
        if !fields.contains(&trace.as_str()) || !fields.contains(&command.as_str()) {
            continue;
        }
        if fields.contains(&"event=use_inventory_publication_deferred") {
            evidence(&line);
            return Err("I12 committed USE deferred its first inventory publication".into());
        }
        if fields.contains(&"event=pick_refine_draw") {
            let decision = fields
                .iter()
                .find_map(|field| field.strip_prefix("decision="))
                .ok_or("missing original refining decision")?
                .parse()?;
            if draw.replace(decision).is_some() {
                return Err("duplicate original refining decision".into());
            }
        }
        if fields.contains(&"event=use_inventory_published") {
            if published
                || draw.is_none()
                || !expected
                    .iter()
                    .all(|field| fields.contains(&field.as_str()))
            {
                return Err("invalid direct refining publication evidence".into());
            }
            evidence(&line);
            published = true;
        }
    }
    if !published {
        return Err("missing direct refining publication evidence".into());
    }
    draw.ok_or("missing original refining decision".into())
}

fn check_inventory(
    before: &CharacterInventory,
    after: &CharacterInventory,
    pick: ItemEntry,
    stone: ItemEntry,
    rewards: &[std::num::NonZeroU32],
) -> TestResult<std::num::NonZeroU32> {
    let mut retained = before.clone();
    retained
        .entries
        .retain(|entry| entry.handle != stone.handle);
    let mut remaining = after.clone();
    if !remaining.entries.contains(&pick)
        || remaining
            .entries
            .iter()
            .any(|entry| entry.handle == stone.handle)
    {
        return Err("refining did not retain the exact pick and consume the exact stone".into());
    }
    for (position, item) in after.entries.iter().enumerate() {
        if !rewards.contains(&item.item_definition_ref) {
            continue;
        }
        remaining.entries.clone_from(&after.entries);
        match retained
            .entries
            .iter()
            .find(|entry| entry.handle == item.handle)
        {
            None if item.count.get() == 1 => {
                remaining.entries.remove(position);
            }
            Some(old) if old.count.get().checked_add(1) == Some(item.count.get()) => {
                remaining.entries[position].count = old.count;
            }
            _ => continue,
        }
        if remaining == retained {
            return Ok(item.item_definition_ref);
        }
    }
    Err("expected exactly one refining reward and no collateral inventory change".into())
}

fn without_handles(inventory: &CharacterInventory) -> CharacterInventory {
    let mut inventory = inventory.clone();
    for entry in inventory
        .main_backpack
        .iter_mut()
        .chain(&mut inventory.entries)
        .chain(inventory.equipment.iter_mut().map(|slot| &mut slot.item))
    {
        entry.handle = std::num::NonZeroU64::MIN;
    }
    inventory
}

async fn check_frames(
    mut wire: &[u8],
    admission: u64,
    conversion: Option<(u64, u64, i64)>,
    capacity: &mut CapacityAssertions,
) -> TestResult {
    use oteryn_protocol_oteryn::container_tree::STATE_DOMAIN_CONTAINER_VIEWS;
    use oteryn_protocol_oteryn::{MessageType, decode_state_delta, decode_wire_envelope};
    let mut publications = 0;
    let mut admitted = false;
    let mut change = None;
    while !wire.is_empty() {
        let frame = read_frame(&mut wire).await?;
        let message = decode_wire_envelope(&frame)?;
        if message.message_type() == MessageType::SnapshotBegin && admitted {
            return Err("replacement snapshot during refining".into());
        }
        if message.message_type() == MessageType::SnapshotCommit {
            admitted = true;
        }
        if let Some((refine_reply, command, weight_delta)) = conversion
            && message.message_type() == MessageType::CommandResult
            && message.server_sequence() == refine_reply
        {
            capacity.require_publication()?;
            change = Some(CapacityChange::from_command(&frame, command, weight_delta)?);
        }
        if message.message_type() != MessageType::StateDelta
            || message.server_sequence() <= admission
        {
            continue;
        }
        let delta = decode_state_delta(message.payload())?;
        let pending = change.is_some();
        capacity.observe_delta(delta, message.server_sequence(), &mut change)?;
        if let Some((reply, _, _)) = conversion
            && pending
            && change.is_none()
            && message.server_sequence() != reply + 2
        {
            return Err(format!(
                "refining capacity published at {}, expected {}",
                message.server_sequence(),
                reply + 2,
            )
            .into());
        }
        match delta.domain_id {
            item_view::STATE_DOMAIN_CHARACTER_INVENTORY
                if conversion
                    .is_some_and(|(reply, _, _)| message.server_sequence() == reply + 1) =>
            {
                publications += 1
            }
            item_view::STATE_DOMAIN_CHARACTER_INVENTORY
            | item_view::STATE_DOMAIN_OPEN_CONTAINER
            | STATE_DOMAIN_CONTAINER_VIEWS => {
                return Err(format!(
                    "unexpected item publication domain={} sequence={}",
                    delta.domain_id,
                    message.server_sequence()
                )
                .into());
            }
            _ => {}
        }
    }
    capacity.require_publication()?;
    if publications != usize::from(conversion.is_some()) || change.is_some() {
        return Err("missing original refining inventory or capacity publication".into());
    }
    Ok(())
}

async fn wait_capacity(
    client: &mut oteryn_dev_client::DevClientSession,
    carried: u64,
    sequence: u64,
) -> TestResult {
    use oteryn_protocol_oteryn::inventory_capacity::InventoryCapacity;
    let expected =
        InventoryCapacity::from_carried(CAPACITY, carried).ok_or("invalid fixture capacity")?;
    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    loop {
        for event in client
            .wait_for_events(deadline.saturating_duration_since(tokio::time::Instant::now()))
            .await?
        {
            if let SessionEvent::InventoryCapacity(delta) = event {
                if delta.value != expected || delta.server_sequence != sequence {
                    return Err(format!(
                        "I12 capacity expected {expected:?} at {sequence:?}, got {delta:?}"
                    )
                    .into());
                }
                return Ok(());
            }
        }
    }
}

fn global_carried_weight(inventory: &Carried) -> TestResult<u64> {
    inventory
        .iter()
        .try_fold(0_u64, |total, (_, key, quantity, _)| {
            let id = key
                .strip_prefix("oteryn:item.tibia.i")
                .ok_or("non-Tibia carried item")?
                .parse()?;
            Ok(total + u64::from(global_weight(id)?) * u64::try_from(*quantity)?)
        })
}

fn global_weight(id: u32) -> TestResult<u32> {
    // Centi-ounces from the corresponding TibiaWiki/Fandom item pages.
    // Scorcher has no Global article, so use Crystal 201189f8 data/items/items.xml.
    Ok(match id {
        266 | 268 => 270,
        2854 | 3003 | 3559 => 1800,
        3028 | 3035 | 3043 => 10,
        3031 => 1,
        3355 => 2200,
        3456 => 4500,
        3457 => 3500,
        3552 => 900,
        3561 => 2400,
        3578 => 520,
        10310 => 156,
        21348 => 1500,
        21351 => 210,
        21400 => 1400,
        34017 => 500,
        _ => return Err(format!("missing Global weight for carried item {id}").into()),
    })
}

type Carried = Vec<(String, String, i64, String)>;

async fn carried(db: &mut sqlx::PgConnection, character: &str) -> TestResult<Carried> {
    Ok(sqlx::query_as(
        "WITH RECURSIVE carried(id, position) AS (
           SELECT item_instance_id, 'backpack'::text FROM game_item_container_slots WHERE character_id=$1::uuid
           UNION ALL
           SELECT item_instance_id, 'entry:' || placement_ordinal FROM game_item_container_entries WHERE character_id=$1::uuid
           UNION ALL
           SELECT item_instance_id, 'equipment:' || slot FROM game_character_equipment_slots WHERE character_id=$1::uuid
           UNION ALL
           SELECT n.item_instance_id, n.parent_item_instance_id::text || ':' || n.placement_ordinal
             FROM game_item_nested_entries n JOIN carried c ON c.id=n.parent_item_instance_id
         )
         SELECT i.item_instance_id::text, i.definition_production_key, i.quantity,
                c.position || ':' || i.definition_revision_ref
         FROM carried c JOIN game_item_instances i ON i.item_instance_id=c.id ORDER BY i.item_instance_id",
    ).bind(character).fetch_all(db).await?)
}

async fn check_petrologist(
    db: &mut sqlx::PgConnection,
    character: &str,
    expected: Option<i64>,
) -> TestResult {
    let (progress, awarded, grant_requested) = sqlx::query_as(
        "SELECT
           (SELECT progress FROM game_character_achievement_progress p
            WHERE p.character_id = c.character_id AND p.achievement_key = $2),
           EXISTS (SELECT FROM game_account_achievements a
                   WHERE a.account_id = c.account_id AND a.achievement_key = $2),
           EXISTS (SELECT FROM game_account_achievement_grant_requests g
                   WHERE g.account_id = c.account_id AND g.achievement_key = $2)
         FROM game_character_roots c WHERE c.character_id = $1::uuid",
    )
    .bind(character)
    .bind("oteryn:achievement/petrologist")
    .fetch_one(db)
    .await?;
    require_petrologist_progress(progress, expected, awarded, grant_requested)
}

fn require_petrologist_progress(
    actual: Option<i64>,
    expected: Option<i64>,
    awarded: bool,
    grant_requested: bool,
) -> TestResult {
    if actual != expected || awarded || grant_requested {
        return Err(format!("Petrologist progress {actual:?}, expected {expected:?}, awarded={awarded}, grant_requested={grant_requested}").into());
    }
    Ok(())
}

/// Independent Crystal 201189f8 reference, register_actions.lua:614-628.
/// Global statistics document the four outputs. Crystal specifies the exact draw cutoffs.
fn require_draw_reward(percentile: i16, reward: u32) -> TestResult {
    let expected = match percentile {
        1 => 3043,
        2..=6 => 3031,
        7..=51 => 3035,
        52..=100 => 3028,
        _ => return Err(format!("invalid refining percentile {percentile}").into()),
    };
    if reward != expected {
        return Err(format!(
            "refining percentile {percentile} yielded {reward}, expected {expected}"
        )
        .into());
    }
    Ok(())
}

// Independent implementation of SHA256-domain-separated decision v1 for one carried stone.
fn refining_decision(root: [u8; 32], stone: [u8; 16]) -> u64 {
    let occurrence = Sha256::new()
        .chain_update(b"oteryn.pick.refine.v1")
        .chain_update(stone)
        .chain_update(1_u32.to_be_bytes())
        .finalize();
    let purpose = b"pick.refine.draw";
    let digest = Sha256::new()
        .chain_update(b"oteryn.sim.decision.v1\0")
        .chain_update(1_u32.to_be_bytes())
        .chain_update(root)
        .chain_update(&occurrence[..16])
        .chain_update((purpose.len() as u16).to_be_bytes())
        .chain_update(purpose)
        .chain_update(0_u64.to_be_bytes())
        .finalize();
    let mut value = [0; 8];
    value.copy_from_slice(&digest[..8]);
    u64::from_be_bytes(value)
}

fn require_draw_provenance(expected: u64, logged: u64) -> TestResult {
    if expected != logged {
        return Err(
            format!("wrong original refining draw: expected {expected}, got {logged}").into(),
        );
    }
    Ok(())
}

fn require_original_draw(draw: u64, stored: i16, reward: u32) -> TestResult {
    let percentile = (draw % 100 + 1) as i16;
    if stored != percentile {
        return Err(format!(
            "refining draw was overwritten: original={percentile} stored={stored}"
        )
        .into());
    }
    require_draw_reward(percentile, reward)
}

#[allow(clippy::too_many_arguments)] // The receipt binds the exact live command and both inventory observations.
async fn check_durable(
    db: &mut sqlx::PgConnection,
    character: &str,
    session: &str,
    command: u64,
    before: &Carried,
    after: &Carried,
    reward: u32,
    original_draw: u64,
    binding: &[u8],
) -> TestResult {
    let receipts: Vec<(String, String, String, Vec<u8>, i16, String)> = sqlx::query_as(
        "SELECT p.tool_item_instance_id::text, u.source_item_instance_id::text, u.flask_item_instance_id::text, p.wire_binding, p.percentile, replace(u.event_id::text, '-', '')
         FROM game_item_use_records u JOIN game_pick_refinements p USING(transaction_id)
         WHERE u.character_id=$1::uuid AND u.game_session_id=$2::uuid AND u.command_id=$3::text::numeric",
    ).bind(character).bind(session).bind(command.to_string()).fetch_all(db).await?;
    let [(pick, stone, output, actual_binding, percentile, event_id)] = receipts.as_slice() else {
        return Err("expected exactly one durable refining receipt for the live command".into());
    };
    if actual_binding != binding {
        return Err("PostgreSQL refining receipt does not bind the captured USE payload".into());
    }
    require_original_draw(original_draw, *percentile, reward)?;
    use std::io::BufRead as _;
    let log = std::io::BufReader::new(std::fs::File::open(required(
        "NODE_BOOT_ASSERTED_LOGOUT_LOG",
    )?)?);
    require_petrologist_threshold(log.lines(), event_id)?;
    evidence(&format!(
        "I12_REFINING_RECEIPT session={session} command_id={command} percentile={percentile} reward={reward}"
    ));
    let mut expected = before.clone();
    let stone_key = format!("oteryn:item.tibia.i{SHINY_STONE}");
    let pick_key = format!("oteryn:item.tibia.i{PICK}");
    if !before
        .iter()
        .any(|(id, key, count, _)| id == pick && *key == pick_key && *count == 1)
        || !before
            .iter()
            .any(|(id, key, count, _)| id == stone && *key == stone_key && *count == 1)
    {
        return Err("durable receipt does not bind the original pick and stone".into());
    }
    expected.retain(|(id, _, _, _)| id != stone);
    let reward_key = format!("oteryn:item.tibia.i{reward}");
    if let Some(entry) = expected.iter_mut().find(|entry| &entry.0 == output) {
        if entry.1 != reward_key {
            return Err("wrong reward stack".into());
        }
        entry.2 += 1;
    } else {
        let created = after
            .iter()
            .find(|entry| {
                &entry.0 == output
                    && entry.1 == reward_key
                    && entry.2 == 1
                    && entry.3.starts_with("entry:")
            })
            .ok_or("missing exact new reward in main backpack")?;
        expected.push(created.clone());
        expected.sort_by(|left, right| left.0.cmp(&right.0));
    }
    if &expected != after {
        return Err("PostgreSQL inventory changed beyond the consuming conversion".into());
    }
    Ok(())
}

fn write_capture(root: &Path, name: &str, bytes: &[u8]) -> TestResult {
    std::io::Write::write_all(&mut std::fs::File::create_new(root.join(name))?, bytes)?;
    Ok(())
}

#[test]
fn refining_rejects_identical_replacement_pick() -> TestResult {
    use std::num::{NonZeroU32, NonZeroU64};
    let item = |handle: u64, definition: u32| -> TestResult<ItemEntry> {
        Ok(ItemEntry {
            appearance_id: 0,
            handle: NonZeroU64::try_from(handle)?,
            item_definition_ref: NonZeroU32::try_from(definition)?,
            count: NonZeroU32::MIN,
            sub_type: 0,
        })
    };
    let pick = item(1, PICK)?;
    let stone = item(2, SHINY_STONE)?;
    let reward = item(3, 3028)?;
    let rewards = [reward.item_definition_ref];
    let before = CharacterInventory {
        entries: vec![pick, stone],
        ..CharacterInventory::default()
    };
    let mut after = CharacterInventory {
        entries: vec![pick, reward],
        ..CharacterInventory::default()
    };
    assert_eq!(
        check_inventory(&before, &after, pick, stone, &rewards)?,
        rewards[0]
    );
    after.entries[0] = item(4, PICK)?;
    assert!(check_inventory(&before, &after, pick, stone, &rewards).is_err());
    Ok(())
}

#[test]
fn refining_draw_checks_all_cutoffs_and_rejects_another_valid_reward() -> TestResult {
    for (first, last, reward) in [(1, 1, 3043), (2, 6, 3031), (7, 51, 3035), (52, 100, 3028)] {
        for percentile in first..=last {
            for candidate in REWARDS {
                assert_eq!(
                    require_draw_reward(percentile, candidate).is_ok(),
                    candidate == reward
                );
            }
        }
    }
    assert!(require_draw_reward(0, 3043).is_err());
    assert!(require_draw_reward(101, 3028).is_err());
    Ok(())
}

#[test]
fn refining_progress_rejects_omitted_increment() -> TestResult {
    require_petrologist_progress(None, None, false, false)?;
    require_petrologist_progress(Some(1), Some(1), false, false)?;
    for wrong in [None, Some(0), Some(2)] {
        assert!(require_petrologist_progress(wrong, Some(1), false, false).is_err());
    }
    Ok(())
}

#[tokio::test]
async fn refining_rejects_capacity_after_an_intervening_frame() -> TestResult {
    use oteryn_dev_client::native_session::write_frame;
    use oteryn_protocol_oteryn::{
        encode_command_result, encode_state_delta,
        inventory_capacity::{CAPABILITY_INVENTORY_CAPACITY_V1, InventoryCapacity},
        world_spatial::{ActorPosition, STATE_DOMAIN_WORLD_SPATIAL_VISIBILITY},
        world_spatial_entities::{
            DELTA_TYPE_WORLD_SPATIAL_ENTITIES_V2, DeltaSidecar,
            encode_world_spatial_entities_sidecar_delta,
        },
    };

    let capacity_frame = |sequence, free| -> TestResult<Vec<u8>> {
        let payload = encode_world_spatial_entities_sidecar_delta(
            [1; 32],
            ActorPosition {
                x: 7,
                y: 5,
                floor: 0,
            },
            &DeltaSidecar::InventoryCapacity(InventoryCapacity {
                capacity: 600,
                free,
            }),
        )
        .map_err(|error| format!("{error:?}"))?;
        Ok(encode_state_delta(
            1,
            sequence,
            STATE_DOMAIN_WORLD_SPATIAL_VISIBILITY,
            sequence - 1,
            sequence,
            DELTA_TYPE_WORLD_SPATIAL_ENTITIES_V2,
            &payload,
        )?)
    };
    for capacity_sequence in [5, 6] {
        let mut wire = Vec::new();
        for frame in [
            capacity_frame(2, 500)?,
            encode_command_result(1, 3, 1, CommandStatus::Accepted, &[])?,
            encode_state_delta(
                1,
                4,
                item_view::STATE_DOMAIN_CHARACTER_INVENTORY,
                1,
                2,
                1,
                &[],
            )?,
        ] {
            write_frame(&mut wire, &frame).await?;
        }
        if capacity_sequence == 6 {
            let intervening = encode_state_delta(1, 5, 18, 1, 2, 1, &[])?;
            write_frame(&mut wire, &intervening).await?;
        }
        write_frame(&mut wire, &capacity_frame(capacity_sequence, 490)?).await?;
        let mut capacity = capacity_baseline(&[CAPABILITY_INVENTORY_CAPACITY_V1], 600, 100, 2)?;
        let result = check_frames(&wire, 1, Some((3, 1, 10)), &mut capacity).await;
        if capacity_sequence == 5 {
            result?;
        } else {
            let error = result.err().ok_or("accepted late capacity")?;
            assert!(
                error
                    .to_string()
                    .contains("capacity published at 6, expected 5")
            );
        }
    }
    Ok(())
}

#[test]
fn refining_rejects_premature_award_with_correct_progress() -> TestResult {
    assert!(require_petrologist_progress(Some(1), Some(1), true, false).is_err());
    assert!(require_petrologist_progress(Some(1), Some(1), false, true).is_err());
    Ok(())
}

#[test]
fn refining_rejects_an_overwritten_draw_in_the_same_reward_bucket() -> TestResult {
    require_original_draw(36, 37, 3035)?;
    assert!(require_original_draw(36, 38, 3035).is_err());
    assert!(require_original_draw(0, 37, 3035).is_err());
    Ok(())
}

#[test]
fn refining_requires_positive_direct_publication_evidence() -> TestResult {
    let draw = "trace=live event=pick_refine_draw command_id=1 decision=36";
    let direct = "trace=live event=use_inventory_published command_id=1 result_sequence=3 inventory_sequence=4 server_sequence=5";
    let later = "trace=live event=visibility_refresh command_id=1 result_sequence=3 inventory_sequence=4 server_sequence=5";
    let check = |lines: &[&str]| {
        check_use_evidence(
            lines.iter().map(|line| Ok((*line).to_owned())),
            "live",
            1,
            3,
        )
    };
    assert_eq!(check(&[draw, direct])?, 36);
    assert!(check(&[draw, later]).is_err());
    assert!(check(&[draw, direct, direct]).is_err());
    Ok(())
}

fn require_petrologist_threshold(
    lines: impl IntoIterator<Item = std::io::Result<String>>,
    event_id: &str,
) -> TestResult {
    let source = format!("event_id={event_id}");
    let mut found = false;
    for line in lines {
        let line = line?;
        let fields: Vec<_> = line.split_ascii_whitespace().collect();
        if fields.contains(&"event=petrologist_progress_policy")
            && fields.contains(&source.as_str())
        {
            if found || !fields.contains(&"threshold=100") || !fields.contains(&"progress=1") {
                return Err(format!("wrong Petrologist progress policy: {line}").into());
            }
            evidence(&line);
            found = true;
        }
    }
    if !found {
        return Err("missing durable Petrologist threshold evidence".into());
    }
    Ok(())
}

#[test]
fn refining_rejects_original_decision_from_another_occurrence() -> TestResult {
    let expected = refining_decision([2; 32], [1; 16]);
    assert_eq!(expected, 7_696_619_715_672_708_847);
    let wrong = refining_decision([2; 32], [3; 16]);
    require_draw_provenance(expected, expected)?;
    assert!(require_draw_provenance(expected, wrong).is_err());
    Ok(())
}

#[test]
fn refining_rejects_wrong_threshold_even_with_correct_first_stone_progress() -> TestResult {
    let check = |threshold| {
        require_petrologist_threshold(
            [Ok(format!(
                "event=petrologist_progress_policy event_id=same threshold={threshold} progress=1"
            ))],
            "same",
        )
    };
    check(100)?;
    assert!(check(2).is_err());
    assert!(check(101).is_err());
    Ok(())
}
