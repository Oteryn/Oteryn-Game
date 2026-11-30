//! W17 client replay capture: the player opens the Svargrond catalogue and status, sends an
//! out-of-state Advance (refused with `WrongState`), then asks the Tibiadrome for its status and
//! tries to enter it. The raw `CommandResult` payloads the server sent are written byte for byte
//! (`Session::gated_command`); the native arena panel consumes them through `apply_result`
//! (`crates/client-ui/src/features/0170-arena/protocol.rs`, `tests/e2e_w17.rs`).
use super::*;
use oteryn_dev_client::{
    SessionEvent,
    client_ui::arena::{self as ui, ArenaPanel, Intent},
    native_session::{Admission, Session, SessionStream, read_frame},
    native_transport::{TcpConnect, TcpTlsStream},
};
use oteryn_protocol_oteryn::{
    arena::{self as wire, ArenaAction, ArenaDisposition, DromeAction, DromeResult},
    world_spatial::ActorPosition,
};

use std::{
    io,
    pin::Pin,
    task::{Context, Poll},
};
use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};

const CHARACTER_INDEX: usize = 1;

struct RecordedTransport<'a> {
    inner: TcpTlsStream,
    server: &'a mut Vec<u8>,
    client: &'a mut Vec<u8>,
}

impl AsyncRead for RecordedTransport<'_> {
    fn poll_read(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        let offset = buf.filled().len();
        match Pin::new(&mut self.inner).poll_read(cx, buf) {
            Poll::Ready(Ok(())) => {
                self.server.extend_from_slice(&buf.filled()[offset..]);
                Poll::Ready(Ok(()))
            }
            other => other,
        }
    }
}

impl AsyncWrite for RecordedTransport<'_> {
    fn poll_write(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &[u8],
    ) -> Poll<io::Result<usize>> {
        match Pin::new(&mut self.inner).poll_write(cx, buf) {
            Poll::Ready(Ok(n)) => {
                self.client.extend_from_slice(&buf[..n]);
                Poll::Ready(Ok(n))
            }
            other => other,
        }
    }

    fn poll_flush(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.inner).poll_flush(cx)
    }

    fn poll_shutdown(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.inner).poll_shutdown(cx)
    }
}

fn admission<'a>(character: &[u8; 16], grant: &'a str) -> TestResult<Admission<'a>> {
    Ok(Admission {
        appearance_items: None,
        schema_revision: 1,
        character_id: crate::foundation::CharacterId::decode(character)?,
        admission_material: grant.as_bytes(),
        client_build_id: "oteryn-dev-client/world-qualification",
        supported_capabilities: oteryn_dev_client::CLIENT_SUPPORTED_CAPABILITIES,
        deadline: Duration::from_secs(20),
    })
}

async fn admit<'a>(
    clients: &SeamClients<'_>,
    live: Admission<'_>,
    server: &'a mut Vec<u8>,
    client: &'a mut Vec<u8>,
) -> TestResult<Session<RecordedTransport<'a>>> {
    let inner = oteryn_dev_client::native_transport::connect(TcpConnect {
        address: clients.address,
        server_name: "localhost",
        root_certificate: clients.certificate,
        deadline: live.deadline,
    })
    .await?;
    Ok(Session::admit(
        RecordedTransport {
            inner,
            server,
            client,
        },
        live,
    )
    .await?)
}

/// Committed starter custody on the W17 refusal character. The reference
/// Newhaven capacity curve uses Tibia Formulae and the accepted 600 oz base.
async fn capacity_baseline(
    conn: &mut sqlx::PgConnection,
    character: &[u8; 16],
    custody: &[serde_json::Value],
) -> TestResult<(
    oteryn_protocol_oteryn::inventory_capacity::InventoryCapacity,
    u64,
)> {
    let (vocation, level): (String, i64) = sqlx::query_as(
        "SELECT b.vocation, p.level FROM game_character_build_state b
         JOIN game_character_progression_state p USING (character_id)
         WHERE b.character_id=encode($1,'hex')::uuid",
    )
    .bind(character.as_slice())
    .fetch_one(conn)
    .await?;
    let level = u64::try_from(level)?;
    let maximum_oz = match (vocation.as_str(), level) {
        (_, 0) => return Err("W17 capacity baseline needs a positive level".into()),
        ("none", _) => 560 + 20 * level,
        ("sorcerer" | "master_sorcerer" | "druid" | "elder_druid", _) | (_, 1..=7) => {
            590 + 10 * level
        }
        ("knight" | "elite_knight" | "monk" | "exalted_monk", _) => 470 + 25 * level,
        ("paladin" | "royal_paladin", _) => 510 + 20 * level,
        _ => return Err(format!("W17 capacity baseline has no reference for {vocation}").into()),
    };
    // Committed Newhaven loadout definitions, in centi-ounces.
    let carried = custody
        .iter()
        .try_fold(0_u64, |sum, item| -> TestResult<u64> {
            let definition = item["definition"]
                .as_str()
                .ok_or("W17 capacity definition absent")?;
            let id = definition
                .strip_prefix("oteryn:item.tibia.i")
                .ok_or("W17 capacity definition namespace")?;
            let unit = match id {
                "266" | "268" => 270,
                "2854" | "3003" | "3559" => 1800,
                "3031" => 10,
                "3355" => 2200,
                "3457" => 3500,
                "3552" => 900,
                "3561" => 2400,
                "3578" => 520,
                "21348" | "21350" | "3272" => 1500,
                "3350" => 3100,
                "3412" => 4000,
                "3447" => 70,
                "35562" | "50166" => 1700,
                "21351" => 210,
                "21400" => 1400,
                "34017" => 500,
                _ => {
                    return Err(
                        format!("W17 has no committed baseline weight for {definition}").into(),
                    );
                }
            };
            let quantity = item["quantity"]
                .as_u64()
                .ok_or("W17 capacity quantity absent")?;
            Ok(sum
                .checked_add(quantity.checked_mul(unit).ok_or("W17 weight overflow")?)
                .ok_or("W17 weight total overflow")?)
        })?;
    let maximum = maximum_oz * 100;
    let committed = oteryn_protocol_oteryn::inventory_capacity::InventoryCapacity::from_carried(
        maximum, carried,
    )
    .ok_or("W17 capacity is outside the wire range")?;
    evidence(&format!(
        "W17_CAPACITY_BASELINE capacity={} free={} carried={carried}",
        committed.capacity, committed.free
    ));
    Ok((committed, carried))
}

async fn replay_session(
    server: &[u8],
    mut client: &[u8],
    live: Admission<'_>,
    actions: &[Intent],
    want: &ArenaPanel,
    baseline: (
        oteryn_protocol_oteryn::inventory_capacity::InventoryCapacity,
        u64,
    ),
) -> TestResult {
    // The bootstrap carries a live credential. Leave it in memory and out of every artifact.
    read_frame(&mut client).await?;
    let rendered = harness_support::replay_production_path(server, client, live, async |session| {
        if !session
            .selected_capabilities()
            .contains(&oteryn_protocol_oteryn::inventory_capacity::CAPABILITY_INVENTORY_CAPACITY_V1)
        {
            return Err("W17 admission did not negotiate the capacity frame".into());
        }
        let mut capacity = harness_support::CapacityAssertions::new(
            session.selected_capabilities(),
            baseline.0,
            baseline.1,
            session.last_server_sequence() + 1,
        )?;
        let position = session.world_spatial().actor_position;
        let mut panel = ArenaPanel {
            selected: session
                .selected_capabilities()
                .contains(&wire::CAPABILITY_ARENA_V1),
            ..Default::default()
        };
        for &intent in actions {
            let command = ui::request(&mut panel, intent)
                .ok_or("W17 replay command refused by native panel")?;
            let reply =
                oteryn_dev_client::client_runtime::raw_feature::send(session, &command).await?;
            if reply.status != CommandStatus::Accepted || !ui::apply_result(&mut panel, &reply) {
                return Err(
                    "W17 production Session replay did not apply the captured reply".into(),
                );
            }
        }
        harness_support::assert_replayed_logout(session).await?;
        let events = session.take_events();
        for event in &events {
            if let SessionEvent::InventoryCapacity(delta) = event {
                capacity.observe_capacity(delta.value, delta.server_sequence, &mut None)?;
            }
        }
        capacity.require_admission_capacity()?;
        assert_spatial_frames_unchanged(server, session.selected_capabilities(), position).await?;
        assert_no_custody_publications(events)?;
        Ok(panel)
    })
    .await?;
    if rendered.result != want.result
        || rendered.drome != want.drome
        || rendered.challenges != want.challenges
        || rendered.hazards != want.hazards
    {
        return Err("W17 production replay changed the rendered arena state".into());
    }
    Ok(())
}

fn capture_digest(root: &std::path::Path) -> Result<String, Box<dyn std::error::Error>> {
    use sha2::{Digest, Sha256};
    let mut digest = Sha256::new();
    for name in [
        "w17-advance.bin",
        "w17-catalogue.bin",
        "w17-drome-after-refusal.bin",
        "w17-drome-clock.bin",
        "w17-drome-enter.bin",
        "w17-drome-status.bin",
        "w17-relog-drome.bin",
        "w17-relog-status.bin",
        "w17-status.bin",
        "w17-status-after-refusal.bin",
    ] {
        let bytes = std::fs::read(root.join(name))?;
        digest.update((bytes.len() as u64).to_be_bytes());
        digest.update(bytes);
    }
    Ok(digest
        .finalize()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect())
}

fn capture(name: &str, bytes: &[u8]) -> TestResult {
    use std::io::Write;
    let root = required("E2E_ALL_CAPTURE_DIR")?;
    std::fs::File::create_new(Path::new(&root).join(name))?.write_all(bytes)?;
    Ok(())
}

async fn request(
    client: &mut Session<impl SessionStream>,
    panel: &mut ArenaPanel,
    intent: Intent,
    step: &str,
) -> TestResult<Vec<u8>> {
    let command =
        ui::request(panel, intent).ok_or("W17 native arena control did not issue a command")?;
    let (reply, command_frame, result_frame) = client
        .gated_command_with_frames(command.capability, command.kind, &command.payload)
        .await?;
    if reply.status != CommandStatus::Accepted {
        return Err(format!(
            "step={step} command_id={} server_sequence={} status={:?} payload={:?}",
            reply.command_id, reply.server_sequence, reply.status, reply.payload
        )
        .into());
    }
    if !ui::apply_result(panel, &reply) {
        return Err(format!("step={step} native arena rejected the reply").into());
    }
    if matches!(step, "advance" | "drome-enter") {
        evidence(&format!(
            "W17_REFUSAL step={step} command_id={} server_sequence={} payload={:?}",
            reply.command_id, reply.server_sequence, reply.payload
        ));
    }
    let mut bytes = Vec::new();
    bytes.extend_from_slice(client.join_snapshot().game_session_id.as_bytes());
    bytes.extend_from_slice(&u32::try_from(command_frame.len())?.to_be_bytes());
    bytes.extend_from_slice(&command_frame);
    bytes.extend_from_slice(&result_frame);
    capture(&format!("w17-{step}.bin"), &bytes)?;
    Ok(reply.payload)
}

async fn action(
    client: &mut Session<impl SessionStream>,
    panel: &mut ArenaPanel,
    action: ArenaAction,
    step: &str,
) -> TestResult<Vec<u8>> {
    request(client, panel, Intent::Action(action), step).await
}

/// Stored carried items and their placement, including descendants of carried bags.
pub(super) async fn durable_custody(
    conn: &mut sqlx::PgConnection,
    character: &[u8; 16],
) -> TestResult<Vec<serde_json::Value>> {
    Ok(sqlx::query_scalar(
        "WITH RECURSIVE custody(id, parent, slot, ordinal) AS (
           SELECT item_instance_id, NULL::uuid, 9::smallint, NULL::numeric
             FROM game_item_container_slots WHERE character_id=encode($1,'hex')::uuid
           UNION ALL
           SELECT item_instance_id, NULL::uuid, slot, NULL::numeric
             FROM game_character_equipment_slots WHERE character_id=encode($1,'hex')::uuid
           UNION ALL
           SELECT item_instance_id, parent_item_instance_id, NULL::smallint, placement_ordinal
             FROM game_item_container_entries WHERE character_id=encode($1,'hex')::uuid
           UNION ALL
           SELECT child.item_instance_id, child.parent_item_instance_id, NULL::smallint,
                  child.placement_ordinal
             FROM game_item_nested_entries child JOIN custody ON custody.id=child.parent_item_instance_id
         )
         SELECT jsonb_build_object('id', id, 'parent', parent, 'slot', slot, 'ordinal', ordinal,
           'definition', definition_production_key, 'quantity', quantity, 'lifecycle', lifecycle)
         FROM custody JOIN game_item_instances ON item_instance_id=id ORDER BY id",
    )
    .bind(character.as_slice())
    .fetch_all(conn)
    .await?)
}

async fn durable_state(
    conn: &mut sqlx::PgConnection,
    character: &[u8; 16],
) -> TestResult<(Option<serde_json::Value>, Option<serde_json::Value>, i64)> {
    Ok(sqlx::query_as(
        "SELECT
           (SELECT body FROM game_character_arena_matches WHERE character_id = character.id),
           (SELECT body FROM game_character_tibiadrome WHERE character_id = character.id),
           (SELECT count(*) FROM game_arena_entry_receipts WHERE character_id = character.id)
         FROM (SELECT encode($1,'hex')::uuid AS id) character",
    )
    .bind(character.as_slice())
    .fetch_one(conn)
    .await?)
}

/// A re-admitted client assigns fresh handles to the same inventory. Preserve every other field.
pub(super) fn session_independent_inventory(
    inventory: &oteryn_protocol_oteryn::item_view::CharacterInventory,
) -> oteryn_protocol_oteryn::item_view::CharacterInventory {
    let mut inventory = inventory.clone();
    for item in inventory
        .main_backpack
        .iter_mut()
        .chain(inventory.entries.iter_mut())
        .chain(inventory.equipment.iter_mut().map(|slot| &mut slot.item))
    {
        item.handle = std::num::NonZeroU64::MIN;
    }
    inventory
}

pub(super) fn assert_no_custody_publications(events: Vec<SessionEvent>) -> TestResult {
    for event in events {
        if matches!(
            event,
            SessionEvent::Inventory(_)
                | SessionEvent::ContainerViews(_)
                | SessionEvent::OpenContainer(_)
        ) {
            return Err(format!(
                "W17 read or refused action published a custody change: {event:?}"
            )
            .into());
        }
    }
    Ok(())
}

// Inspect raw spatial deltas too: a sidecar can take the place of the spatial
// SessionEvent while its position is still applied to the production session.
async fn assert_spatial_frames_unchanged(
    mut frames: &[u8],
    capabilities: &[u32],
    position: ActorPosition,
) -> TestResult {
    use oteryn_protocol_oteryn::{
        MessageType, decode_state_delta, decode_wire_envelope,
        world_spatial::{STATE_DOMAIN_WORLD_SPATIAL_VISIBILITY, decode_world_spatial},
        world_spatial_entities::{
            DELTA_TYPE_WORLD_SPATIAL_ENTITIES_V2, EntityFields,
            decode_world_spatial_entities_delta_with_sidecar,
        },
    };
    let fields = EntityFields::selected(capabilities);
    while !frames.is_empty() {
        let bytes = read_frame(&mut frames).await?;
        let frame = decode_wire_envelope(&bytes)?;
        if frame.message_type() != MessageType::StateDelta {
            continue;
        }
        let delta = decode_state_delta(frame.payload())?;
        if delta.domain_id != STATE_DOMAIN_WORLD_SPATIAL_VISIBILITY {
            continue;
        }
        let observed = if delta.delta_type == DELTA_TYPE_WORLD_SPATIAL_ENTITIES_V2 {
            decode_world_spatial_entities_delta_with_sidecar(delta.payload, fields)
                .map_err(|error| format!("W17 spatial entity delta: {error:?}"))?
                .0
                .actor_position
        } else {
            decode_world_spatial(delta.payload)
                .map_err(|error| format!("W17 spatial delta: {error:?}"))?
                .actor_position
        };
        if observed != position {
            return Err(format!(
                "W17 refusal moved the actor: server_sequence={} expected={position:?} observed={observed:?}",
                frame.server_sequence()
            ).into());
        }
    }
    Ok(())
}

pub(super) async fn database_unix_seconds(conn: &mut sqlx::PgConnection) -> TestResult<i64> {
    Ok(
        sqlx::query_scalar("SELECT floor(extract(epoch FROM clock_timestamp()))::bigint")
            .fetch_one(conn)
            .await?,
    )
}

async fn assert_saved_position(
    conn: &mut sqlx::PgConnection,
    character: &[u8; 16],
    position: ActorPosition,
) -> TestResult {
    let saved: (i32, i32, i16) = sqlx::query_as(
        "SELECT tile_x, tile_y, tile_floor FROM game_character_last_positions
         WHERE character_id=encode($1,'hex')::uuid",
    )
    .bind(character.as_slice())
    .fetch_one(conn)
    .await?;
    if saved != (position.x, position.y, position.floor) {
        return Err(format!(
            "W17 refusal changed durable position: expected={position:?} saved={saved:?}"
        )
        .into());
    }
    Ok(())
}

async fn journey(clients: &SeamClients<'_>) -> TestResult<String> {
    let character = &clients.characters[CHARACTER_INDEX];
    wait_character_released(clients, CHARACTER_INDEX).await?;
    let grant = released_character_grant(clients, 0x8d, CHARACTER_INDEX).await?;
    let original = admission(character, &grant)?;
    let (mut server_wire, mut client_wire) = (Vec::new(), Vec::new());
    let mut client = admit(clients, original, &mut server_wire, &mut client_wire).await?;
    if !client
        .selected_capabilities()
        .contains(&wire::CAPABILITY_ARENA_V1)
    {
        return Err("step=capability arena-v1 not selected".into());
    }
    let position = client.world_spatial().actor_position;
    let mut panel = ArenaPanel {
        selected: true,
        ..Default::default()
    };
    let catalogue = request(&mut client, &mut panel, Intent::Catalogue, "catalogue").await?;
    let challenges = wire::decode_catalogue(&catalogue)
        .map_err(|error| format!("step=catalogue decode: {error:?}"))?;
    // https://tibia.fandom.com/wiki/Svargrond_Arena specifies six minutes per pit.
    if challenges
        .iter()
        .map(|c| (c.rank, c.fee, c.rooms, c.room_seconds))
        .ne([
            (wire::ArenaRank::Greenhorn, 1000, 10, 360),
            (wire::ArenaRank::Scrapper, 5000, 10, 360),
            (wire::ArenaRank::Warlord, 10_000, 10, 360),
        ])
    {
        return Err(format!("step=catalogue observed={challenges:?}").into());
    }
    use sqlx::Connection;
    let mut conn = sqlx::PgConnection::connect(clients.url).await?;
    let custody_before = durable_custody(&mut conn, character).await?;
    let capacity = capacity_baseline(&mut conn, character, &custody_before).await?;
    let inventory_before = client.inventory().ok_or("W17 missing inventory")?.clone();
    let status = action(&mut client, &mut panel, ArenaAction::Status, "status").await?;
    let initial = wire::decode_match_result(&status)
        .map_err(|error| format!("step=status decode: {error:?}"))?;
    if initial.disposition != ArenaDisposition::Applied
        || initial.state != wire::ArenaState::default()
    {
        return Err(format!("step=status observed={initial:?}").into());
    }
    let (arena_before, initial_drome, fees_before) = durable_state(&mut conn, character).await?;
    let empty_id = [0_u8; 16];
    let idle_row = serde_json::json!({
        "completed": 0, "entry_revision": 0, "rank": 0, "pit": 0, "phase": 0,
        "deadline_ms": 0, "session": empty_id, "scope_generation": 0, "run": empty_id,
    });
    if arena_before.as_ref() != Some(&idle_row) || fees_before != 0 {
        return Err(format!(
            "W17 PostgreSQL idle state mismatch: {arena_before:?}, fees={fees_before}"
        )
        .into());
    }
    let advance = action(&mut client, &mut panel, ArenaAction::Advance, "advance").await?;
    let refused = wire::decode_match_result(&advance)
        .map_err(|error| format!("step=advance decode: {error:?}"))?;
    if refused.disposition != ArenaDisposition::WrongState || refused.state != initial.state {
        return Err(format!("step=advance observed={refused:?} before={initial:?}").into());
    }
    if durable_state(&mut conn, character).await? != (arena_before.clone(), initial_drome, 0)
        || durable_custody(&mut conn, character).await? != custody_before
    {
        return Err("W17 Advance refusal changed durable state".into());
    }
    let status_after = action(
        &mut client,
        &mut panel,
        ArenaAction::Status,
        "status-after-refusal",
    )
    .await?;
    if status_after != status {
        return Err(format!(
            "step=status-after-refusal expected={status:?} observed={status_after:?}"
        )
        .into());
    }
    let clock_before = database_unix_seconds(&mut conn).await?;
    let drome_status = action(
        &mut client,
        &mut panel,
        ArenaAction::Drome(DromeAction::Status),
        "drome-status",
    )
    .await?;
    let clock_after = database_unix_seconds(&mut conn).await?;
    let mut clock = [0; 16];
    clock[..8].copy_from_slice(&clock_before.to_be_bytes());
    clock[8..].copy_from_slice(&clock_after.to_be_bytes());
    capture("w17-drome-clock.bin", &clock)?;
    let before = DromeResult::decode(&drome_status)
        .map_err(|error| format!("step=drome-status decode: {error:?}"))?;
    let (_, drome_before, _) = durable_state(&mut conn, character).await?;
    if drome_before.is_none() {
        return Err("W17 Drome Status did not persist the current rotation baseline".into());
    }
    let drome_enter = action(
        &mut client,
        &mut panel,
        ArenaAction::Drome(DromeAction::Enter),
        "drome-enter",
    )
    .await?;
    let entered = DromeResult::decode(&drome_enter)
        .map_err(|error| format!("step=drome-enter decode: {error:?}"))?;
    let hazards = wire::decode_drome_hazards(&drome_status)
        .map_err(|error| format!("step=drome-status hazards: {error:?}"))?;
    if before.disposition != 1
        || (
            before.level,
            before.start,
            before.points,
            before.rank,
            before.potions,
        ) != (0, 0, 0, 0, 0)
        || before.phase != 0
        || before.wave != 0
        || before.remaining != 0
        || before.cooldown != 0
        || hazards.selected != [0, 0]
        || !hazards.entries.is_empty()
        || wire::decode_drome_hazards(&drome_enter).ok().as_ref() != Some(&hazards)
        || entered
            != (DromeResult {
                disposition: 3,
                ..before
            })
    {
        return Err(format!("step=drome-enter before={before:?} observed={entered:?}").into());
    }
    if durable_state(&mut conn, character).await? != (arena_before.clone(), drome_before.clone(), 0)
        || durable_custody(&mut conn, character).await? != custody_before
    {
        return Err("W17 Drome eligibility refusal changed durable state".into());
    }
    let drome_after = action(
        &mut client,
        &mut panel,
        ArenaAction::Drome(DromeAction::Status),
        "drome-after-refusal",
    )
    .await?;
    let after = DromeResult::decode(&drome_after)
        .map_err(|error| format!("step=drome-after-refusal decode: {error:?}"))?;
    if after != before || drome_after != drome_status {
        return Err(
            format!("step=drome-after-refusal before={before:?} observed={after:?}").into(),
        );
    }
    let session = client.join_snapshot().game_session_id;
    harness_support::asserted_logout_session(&mut client, clients.url).await?;
    assert_no_custody_publications(client.take_events())?;
    assert_saved_position(&mut conn, character, position).await?;
    drop(client);
    replay_session(
        &server_wire,
        &client_wire,
        original,
        &[
            Intent::Catalogue,
            Intent::Action(ArenaAction::Status),
            Intent::Action(ArenaAction::Advance),
            Intent::Action(ArenaAction::Status),
            Intent::Action(ArenaAction::Drome(DromeAction::Status)),
            Intent::Action(ArenaAction::Drome(DromeAction::Enter)),
            Intent::Action(ArenaAction::Drome(DromeAction::Status)),
        ],
        &panel,
        capacity,
    )
    .await?;
    server_wire.clear();
    client_wire.clear();
    let fresh_grant = released_character_grant(clients, 0x8e, CHARACTER_INDEX).await?;
    let relog = admission(character, &fresh_grant)?;
    let mut fresh = admit(clients, relog, &mut server_wire, &mut client_wire).await?;
    let relog_session = fresh.join_snapshot().game_session_id;
    if fresh.world_spatial().actor_position != position {
        return Err(format!(
            "W17 refusal changed relog position: expected={position:?} observed={:?}",
            fresh.world_spatial().actor_position
        )
        .into());
    }
    if relog_session == session {
        return Err("step=relog reused original session".into());
    }
    let mut fresh_panel = ArenaPanel {
        selected: true,
        ..Default::default()
    };
    let relog_status = action(
        &mut fresh,
        &mut fresh_panel,
        ArenaAction::Status,
        "relog-status",
    )
    .await?;
    let relog_drome = action(
        &mut fresh,
        &mut fresh_panel,
        ArenaAction::Drome(DromeAction::Status),
        "relog-drome",
    )
    .await?;
    if relog_status != status || relog_drome != drome_status {
        return Err(format!(
            "step=relog refusal changed state arena={relog_status:?} drome={relog_drome:?}"
        )
        .into());
    }
    if durable_state(&mut conn, character).await? != (arena_before, drome_before, fees_before)
        || durable_custody(&mut conn, character).await? != custody_before
    {
        return Err("W17 refusal changed durable arena or Drome state".into());
    }
    if session_independent_inventory(fresh.inventory().ok_or("W17 missing relog inventory")?)
        != session_independent_inventory(&inventory_before)
    {
        return Err("W17 refusal changed carried inventory".into());
    }
    harness_support::asserted_logout_session(&mut fresh, clients.url).await?;
    assert_no_custody_publications(fresh.take_events())?;
    assert_saved_position(&mut conn, character, position).await?;
    drop(fresh);
    replay_session(
        &server_wire,
        &client_wire,
        relog,
        &[
            Intent::Action(ArenaAction::Status),
            Intent::Action(ArenaAction::Drome(DromeAction::Status)),
        ],
        &fresh_panel,
        capacity,
    )
    .await?;
    evidence("W17_PRODUCTION_SESSION_REPLAY admission=live relog=live command_bytes=exact");
    evidence(&format!(
        "W17_CLIENT_RELOG session={} arena=idle drome=unchanged",
        uuid_text(relog_session.as_bytes())
    ));
    let digest = capture_digest(Path::new(&required("E2E_ALL_CAPTURE_DIR")?))?;
    Ok(format!(
        "session={} digest={digest} advance={:?} drome_enter={}",
        uuid_text(session.as_bytes()),
        refused.disposition,
        entered.disposition
    ))
}

pub(super) async fn run_packet(clients: &SeamClients<'_>) {
    match verdict::indexed_timeout(Duration::from_secs(90), verdict::observe(journey(clients)))
        .await
    {
        Ok(Ok(observed)) => evidence(&format!(
            "e2e_all scenario=W17.client status=CAPTURED evidence={observed}"
        )),
        Ok(Err(error)) => evidence(&format!(
            "e2e_all scenario=W17.client status=FAIL evidence={}",
            error.to_string().replace(' ', "_")
        )),
        Err(_) => evidence("e2e_all scenario=W17.client status=FAIL evidence=timeout"),
    }
}

#[tokio::test]
async fn refusal_movement_is_rejected_even_if_position_is_restored() -> TestResult {
    use oteryn_protocol_oteryn::{
        encode_state_delta,
        inventory_capacity::{CAPABILITY_INVENTORY_CAPACITY_V1, InventoryCapacity},
        world_spatial::{
            STATE_DOMAIN_WORLD_SPATIAL_VISIBILITY, WorldSpatialObservation, encode_world_spatial,
        },
        world_spatial_entities::{
            DELTA_TYPE_WORLD_SPATIAL_ENTITIES_V2, DeltaSidecar,
            encode_world_spatial_entities_sidecar_delta,
        },
    };

    let original = ActorPosition {
        x: 7,
        y: 5,
        floor: 0,
    };
    let moved = ActorPosition { x: 8, ..original };
    for sidecar in [false, true] {
        let frame = |sequence, actor_position| -> TestResult<Vec<u8>> {
            let (delta_type, payload) = if sidecar {
                (
                    DELTA_TYPE_WORLD_SPATIAL_ENTITIES_V2,
                    encode_world_spatial_entities_sidecar_delta(
                        [1; 32],
                        actor_position,
                        &DeltaSidecar::InventoryCapacity(InventoryCapacity {
                            capacity: 600,
                            free: 400,
                        }),
                    )
                    .map_err(|error| format!("{error:?}"))?,
                )
            } else {
                (
                    1,
                    encode_world_spatial(&WorldSpatialObservation {
                        content_generation: [1; 32],
                        actor_position,
                    }),
                )
            };
            Ok(encode_state_delta(
                1,
                sequence,
                STATE_DOMAIN_WORLD_SPATIAL_VISIBILITY,
                sequence - 1,
                sequence,
                delta_type,
                &payload,
            )?)
        };
        let capabilities = if sidecar {
            &[CAPABILITY_INVENTORY_CAPACITY_V1][..]
        } else {
            &[]
        };
        use oteryn_dev_client::native_session::write_frame;
        let mut stationary = Vec::new();
        write_frame(&mut stationary, &frame(2, original)?).await?;
        assert_spatial_frames_unchanged(&stationary, capabilities, original).await?;
        let mut transient = Vec::new();
        write_frame(&mut transient, &frame(2, moved)?).await?;
        write_frame(&mut transient, &frame(3, original)?).await?;
        let error = assert_spatial_frames_unchanged(&transient, capabilities, original)
            .await
            .err()
            .ok_or("transient refusal movement passed")?;
        assert!(
            error
                .to_string()
                .contains("W17 refusal moved the actor: server_sequence=2"),
            "{error}"
        );
    }
    Ok(())
}
