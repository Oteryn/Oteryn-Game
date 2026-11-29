//! G32 qualifies the player bug report queue and the Leather Boots shrine quote
//! on real admitted connections, with durable readback after logout.
use super::*;
use crate::content::ReferenceImbuementFamily::IncreaseSpeed;
use oteryn_dev_client::client_runtime::inventory::MoveRequest;
use oteryn_protocol_oteryn::imbuement as imbue;
use oteryn_protocol_oteryn::item_view::{EquipmentSlot, ItemMoveDestination, ItemMoveOutcome};
use oteryn_protocol_oteryn::player_report as wire;
use oteryn_protocol_oteryn::world_map::{MapDefinition, MapOrigin};
use oteryn_protocol_oteryn::world_object::{
    self, MapUseTarget, UseIntent, UseTarget, WorldObjectTarget,
};
use serde_json::{Value, json};
use sqlx::{Connection, types::Json};
use std::num::NonZeroU32;

const COMMENT: &str = "G32 bug report: the depot chest closed by itself";
const EARLIER_COMMENT: &str = "G32 earlier bug report: the map marker disappeared";
const LEATHER_BOOTS: u32 = 3552;
const ROPE: u32 = 3003;
const SHOVEL: &str = "oteryn:item.tibia.i3457";
const SHRINE_ITEM: u16 = 25_061;
const SHRINE: TilePos = TilePos {
    x: 32369,
    y: 32241,
    floor: -6,
};

pub(super) async fn run_packet(clients: &SeamClients<'_>, world: &BundleWorld) {
    let started = std::time::Instant::now();
    let result = verdict::indexed_timeout(
        Duration::from_secs(150),
        verdict::observe(journey(clients, world)),
    )
    .await;
    let (status, detail) = match result {
        Ok(Ok(detail)) => ("PASS", token(&detail)),
        Ok(Err(error)) => ("FAIL", token(&error.to_string())),
        Err(_) => ("FAIL", "step=journey;observed=timeout".to_owned()),
    };
    evidence(&format!(
        "e2e_all scenario=G32.full status={status} seconds={:.3} evidence={detail}",
        started.elapsed().as_secs_f64()
    ));
}

fn token(value: &str) -> String {
    value.split_whitespace().collect::<Vec<_>>().join("-")
}

async fn report(
    client: &mut oteryn_dev_client::DevClientSession,
    request: &wire::PlayerReportRequest,
) -> TestResult<wire::PlayerReportReply> {
    let payload = wire::encode_player_report_request(request)
        .map_err(|error| format!("step=encode observed={error:?}"))?;
    let response = client
        .session_mut()
        .gated_command(
            wire::CAPABILITY_PLAYER_REPORT_V1,
            wire::COMMAND_TYPE_PLAYER_REPORT,
            &payload,
        )
        .await?;
    if response.status != CommandStatus::Accepted {
        return Err(format!("step=report observed=status:{:?}", response.status).into());
    }
    wire::decode_player_report_reply(&response.payload)
        .map_err(|error| format!("step=decode observed={error:?}").into())
}

type Row = (i64, Json<Value>);

async fn rows(clients: &SeamClients<'_>) -> TestResult<Vec<Row>> {
    let mut database = sqlx::PgConnection::connect(clients.url).await?;
    let rows = sqlx::query_as(
        "SELECT report_no, to_jsonb(report) FROM game_player_reports AS report ORDER BY report_no",
    )
    .fetch_all(&mut database)
    .await?;
    database.close().await?;
    Ok(rows)
}

async fn global_report_totals(clients: &SeamClients<'_>) -> TestResult<(i64, Option<i64>)> {
    let mut database = sqlx::PgConnection::connect(clients.url).await?;
    let totals = sqlx::query_as("SELECT count(*), max(report_no) FROM game_player_reports")
        .fetch_one(&mut database)
        .await?;
    database.close().await?;
    Ok(totals)
}

fn request(category: u8, map: (u16, u16, u8)) -> wire::PlayerReportRequest {
    wire::PlayerReportRequest {
        kind: wire::KIND_BUG,
        category,
        reason: 0,
        action: 0,
        target: String::new(),
        comment: COMMENT.into(),
        map_x: map.0,
        map_y: map.1,
        map_floor: map.2,
    }
}

async fn logout(client: &mut oteryn_dev_client::DevClientSession) -> TestResult<String> {
    let session = uuid_text(client.join_snapshot().game_session_id.as_bytes());
    let trace = uuid_text(
        &client
            .session_mut()
            .connection_trace()
            .ok_or("step=logout missing-wire-trace")?,
    );
    // One wire command. Server-side fence recovery must complete within this command.
    let outcome =
        client.session_mut().logout().await.map_err(|error| {
            format!("step=logout trace={trace} cause=transport observed={error}")
        })?;
    evidence(&format!(
        "g32_logout_wire trace={trace} session={session} outcome={outcome:?}"
    ));
    let log = std::fs::read_to_string(required("NODE_BOOT_STEP_CLOCK_LOG")?)?;
    let command = outcome.command_id.to_string();
    let records: Vec<_> = log
        .lines()
        .filter(|line| {
            log_field(line, "trace") == Some(trace.as_str())
                && log_field(line, "command_id") == Some(command.as_str())
                && matches!(
                    log_field(line, "event"),
                    Some(
                        "qualification_logout_release"
                            | "logout_fence_recovered"
                            | "logout_fence_exhausted"
                            | "holder_checkout_retry"
                    )
                )
        })
        .collect();
    for line in &records {
        evidence(&format!("g32_logout_server {line}"));
    }
    reject_logged_logout_busy(&log, &trace)?;
    if outcome.status != CommandStatus::Accepted || outcome.result != Some(LogoutResult::Accepted) {
        for line in log.lines().filter(|line| {
            log_field(line, "trace") == Some(trace.as_str())
                && matches!(
                    log_field(line, "event"),
                    Some("logout_unknown" | "command_guard_deferred")
                )
        }) {
            evidence(&format!("g32_logout_server {line}"));
        }
        let code = match outcome.result {
            Some(LogoutResult::Busy) => 3,
            Some(LogoutResult::InFight { .. }) => 2,
            _ => 0,
        };
        return Err(verdict::HarnessError::boxed(
            verdict::Cause::ServerRefused { code },
            format!("step=logout trace={trace} session={session} observed={outcome:?}"),
        ));
    }
    // Read and verify the emitted witness before returning to the caller. The witness's
    // server-clock sample precedes the wire result, and the next connect_world can only
    // start after this check. Neither wall-clock sync nor the admission wait proves release.
    verify_logout_release(&records, &session, outcome.result_server_sequence).map_err(|error| {
        format!(
            "step=logout cause=release-witness trace={trace} command_id={} {error}",
            outcome.command_id
        )
    })?;
    Ok(trace)
}

fn log_field<'a>(line: &'a str, name: &str) -> Option<&'a str> {
    line.split_ascii_whitespace()
        .filter_map(|token| token.split_once('='))
        .find_map(|(key, value)| (key == name).then_some(value))
}

fn reject_logged_logout_busy(log: &str, trace: &str) -> TestResult {
    // The terminal Busy diagnostic is trace-scoped and can omit a command ID.
    let mut busy = log
        .lines()
        .filter(|line| {
            log_field(line, "trace") == Some(trace)
                && log_field(line, "event") == Some("logout_busy")
        })
        .peekable();
    if busy.peek().is_none() {
        return Ok(());
    }
    for line in busy {
        evidence(&format!("g32_logout_server {line}"));
    }
    Err(verdict::HarnessError::boxed(
        verdict::Cause::ServerRefused { code: 3 },
        format!("step=logout trace={trace} server-logged-logout-busy"),
    ))
}

fn verify_logout_release(records: &[&str], session: &str, expected_sequence: u64) -> TestResult {
    let mut confirmed = false;
    let mut checkout_pending = false;
    for line in records {
        let record = oteryn_error_codes::parse_line(line)
            .map_err(|error| format!("invalid-server-record={error:?}"))?;
        let field = |name| {
            record
                .fields
                .iter()
                .find(|(key, _)| key == name)
                .map(|(_, value)| value.as_str())
        };
        if record.module != "gameplay_transport" || confirmed {
            return Err("duplicate or out-of-order logout record".into());
        }
        match record.event.as_str() {
            "holder_checkout_retry" => checkout_pending = true,
            "logout_fence_recovered"
                if field("attempts")
                    .and_then(|value| value.parse::<u64>().ok())
                    .is_some_and(|attempts| attempts > 1) =>
            {
                checkout_pending = false
            }
            "qualification_logout_release" => {
                if checkout_pending {
                    return Err("logout holder retry has no recovery witness".into());
                }
                if field("session") != Some(session)
                    || field("result_server_sequence").and_then(|value| value.parse().ok())
                        != Some(expected_sequence)
                {
                    return Err(
                        "logout witness does not match the accepted session and sequence".into(),
                    );
                }
                let release = field("release_committed_ns")
                    .ok_or("missing release clock")?
                    .parse::<i128>()?;
                let sampled = field("result_sampled_ns")
                    .ok_or("missing result clock")?
                    .parse::<i128>()?;
                if release > sampled {
                    return Err("durable release follows result sample".into());
                }
                confirmed = true;
            }
            _ => return Err(format!("unexpected logout fence record {}", record.event).into()),
        }
    }
    if confirmed {
        Ok(())
    } else {
        Err("missing qualification_logout_release".into())
    }
}

async fn append_report(
    clients: &SeamClients<'_>,
    client: &mut oteryn_dev_client::DevClientSession,
    before: &[Row],
    request: &wire::PlayerReportRequest,
) -> TestResult<Vec<Row>> {
    wire::validate_player_report(request)
        .map_err(|code| format!("step=build observed={code:?}"))?;
    let at = client.world_spatial().actor_position;
    let reply = report(client, request).await?;
    if reply.code != wire::PlayerReportCode::Accepted || reply.report == 0 {
        return Err(
            format!("step=report observed={reply:?};needed=accepted-with-report-number").into(),
        );
    }
    let stored = rows(clients).await?;
    let number = i64::try_from(reply.report)?;
    if before.iter().any(|row| row.0 == number) || stored.len() != before.len() + 1 {
        return Err("step=durable expected=one-new-report-number".into());
    }
    let index = stored
        .binary_search_by_key(&number, |row| row.0)
        .map_err(|_| "step=durable accepted-report-number-not-found")?;
    let (preceding, new_and_following) = stored.split_at(index);
    let ((_, Json(row)), following) = new_and_following
        .split_first()
        .ok_or("step=durable accepted-report-row-not-found")?;
    if preceding.iter().chain(following).ne(before) {
        return Err("step=durable earlier-reports-changed".into());
    }
    let fields = [
        (
            "reporter_character_id",
            json!(uuid_text(&clients.characters[1])),
        ),
        ("world_id", json!(uuid_text(&clients.world))),
        ("kind", json!(request.kind)),
        ("category", json!(request.category)),
        ("reason", json!(request.reason)),
        ("action", json!(request.action)),
        ("comment", json!(request.comment)),
        ("map_x", json!(request.map_x)),
        ("map_y", json!(request.map_y)),
        ("map_floor", json!(request.map_floor)),
        ("reporter_x", json!(at.x)),
        ("reporter_y", json!(at.y)),
        ("reporter_floor", json!(at.floor)),
    ];
    for (name, expected) in fields {
        if row.get(name) != Some(&expected) {
            return Err(format!(
                "step=durable report={number} field={name} expected={expected} observed={:?}",
                row.get(name)
            )
            .into());
        }
    }
    Ok(stored)
}

async fn bug_leg(clients: &SeamClients<'_>) -> TestResult<[String; 2]> {
    let mut client = connect_world(clients, 0xdc).await?;
    if !client
        .selected_capabilities()
        .contains(&wire::CAPABILITY_PLAYER_REPORT_V1)
    {
        return Err("step=admit observed=capability-76-not-selected".into());
    }
    let global_baseline = global_report_totals(clients).await?;
    let before = rows(clients).await?;
    // Put a genuine report with a different comment in the predecessor snapshot.
    let earlier = wire::PlayerReportRequest {
        comment: EARLIER_COMMENT.into(),
        ..request(wire::MAX_BUG_CATEGORY, (0, 0, 0))
    };
    let before = append_report(clients, &mut client, &before, &earlier).await?;
    let at = client.world_spatial().actor_position;
    let map = (SHRINE.x, SHRINE.y, u8::try_from(-SHRINE.floor)?);
    if map
        == (
            u16::try_from(at.x)?,
            u16::try_from(at.y)?,
            u8::try_from(at.floor)?,
        )
    {
        return Err("step=map-report reported-location-equals-reporter-position".into());
    }
    let stored = append_report(
        clients,
        &mut client,
        &before,
        &request(wire::BUG_CATEGORY_MAP, map),
    )
    .await?;
    // The bounded wire codec can send an unknown category. The server's report owner
    // must decode the request and produce the semantic refusal.
    let global_before = global_report_totals(clients).await?;
    if global_before.0 != global_baseline.0 + 2 {
        return Err(format!("step=valid-reports expected=two-global-additions baseline={global_baseline:?} observed={global_before:?}").into());
    }
    let refused = report(&mut client, &request(wire::MAX_BUG_CATEGORY + 1, (0, 0, 0))).await?;
    let global_after = global_report_totals(clients).await?;
    if refused
        != (wire::PlayerReportReply {
            code: wire::PlayerReportCode::Invalid,
            report: 0,
            wait_seconds: 0,
        })
    {
        return Err(format!("step=invalid observed={refused:?}").into());
    }
    if global_after != global_before {
        return Err(format!("step=invalid global-report-count-or-max-changed before={global_before:?} after={global_after:?}").into());
    }
    if rows(clients).await? != stored {
        return Err("step=invalid observed=queue-changed".into());
    }
    let previous = client.join_snapshot().game_session_id;
    let report_logout = logout(&mut client).await?;
    drop(client);
    let mut fresh = connect_world(clients, 0xdd).await?;
    if fresh.join_snapshot().game_session_id == previous
        || rows(clients).await? != stored
        || global_report_totals(clients).await? != global_before
    {
        return Err("step=fresh expected=new-admission-with-unchanged-queue".into());
    }
    Ok([report_logout, logout(&mut fresh).await?])
}

fn carried_boots(
    client: &oteryn_dev_client::DevClientSession,
    boots: NonZeroU32,
) -> TestResult<oteryn_dev_client::ItemHandle> {
    let inventory = client
        .inventory()
        .ok_or("step=boot-custody inventory-missing")?;
    let mut carried = inventory
        .entries
        .iter()
        .filter(|entry| entry.item_definition_ref == boots);
    let item = carried
        .next()
        .ok_or("step=boot-custody carried-leather-boots-missing")?;
    if item.count.get() != 1
        || carried.next().is_some()
        || inventory
            .equipment
            .iter()
            .any(|entry| entry.item.item_definition_ref == boots)
    {
        return Err("step=boot-custody expected=one-unequipped-pair".into());
    }
    Ok(item.handle)
}

async fn stow_boots(
    client: &mut oteryn_dev_client::DevClientSession,
    boots: NonZeroU32,
) -> TestResult<()> {
    let item = client
        .inventory()
        .and_then(|inventory| {
            inventory.equipment.iter().find(|entry| {
                entry.slot == EquipmentSlot::Feet
                    && entry.item.item_definition_ref == boots
                    && entry.item.count.get() == 1
            })
        })
        .ok_or("step=boot-custody equipped-starter-leather-boots-missing")?;
    let handle = item.item.handle;
    let moved = client
        .session_mut()
        .move_item_counted(MoveRequest {
            source: handle,
            destination: ItemMoveDestination::MainBackpack,
            count: None,
        })
        .await?;
    if moved.outcome != ItemMoveOutcome::Moved {
        return Err(format!("step=stow-boots observed={moved:?}").into());
    }
    tokio::time::timeout(Duration::from_secs(5), async {
        loop {
            let inventory = client
                .inventory()
                .ok_or("step=stow-boots inventory-missing")?;
            if inventory
                .entries
                .iter()
                .any(|item| item.item_definition_ref == boots)
            {
                carried_boots(client, boots)?;
                return Ok(());
            }
            client
                .session_mut()
                .wait_for_events(Duration::from_secs(5))
                .await?;
        }
    })
    .await
    .map_err(|_| "step=stow-boots inventory-delta-timeout")?
}

fn expected_offers() -> Vec<imbue::ImbuementOffer> {
    // The expanded catalogue uses family 26 for Vibrancy. Fees are the current Tibia tiers.
    [IncreaseSpeed.wire(), 26]
        .into_iter()
        .flat_map(|family| {
            [(1, 7_500), (2, 60_000), (3, 250_000)].map(|(tier, gold)| imbue::ImbuementOffer {
                family,
                tier,
                gold,
                requires_premium: tier != 1,
            })
        })
        .collect()
}

async fn boots_instance(clients: &SeamClients<'_>, equipped: bool) -> TestResult<String> {
    let mut database = sqlx::PgConnection::connect(clients.url).await?;
    let ids: Vec<String> = sqlx::query_scalar(
        "SELECT i.item_instance_id::text
         FROM game_item_instances i
         JOIN (
           SELECT item_instance_id, world_id FROM game_character_equipment_slots
           WHERE $3::boolean AND character_id = $1::uuid AND slot = $4
           UNION ALL
           SELECT item_instance_id, world_id FROM game_item_container_entries
           WHERE NOT $3::boolean AND character_id = $1::uuid
         ) custody USING (item_instance_id, world_id)
         WHERE i.world_id = $2::uuid AND i.lifecycle = 1 AND i.quantity = 1
           AND i.definition_production_key = $5",
    )
    .bind(uuid_text(&clients.characters[1]))
    .bind(uuid_text(&clients.world))
    .bind(equipped)
    // The durable equipment owner uses 4 for Feet. The wire enum uses 7.
    .bind(4_i16)
    .bind(format!("oteryn:item.tibia.i{LEATHER_BOOTS}"))
    .fetch_all(&mut database)
    .await?;
    database.close().await?;
    let [id] = ids.as_slice() else {
        return Err(format!(
            "step=boot-instance expected=one-pair observed={ids:?} equipped={equipped}"
        )
        .into());
    };
    Ok(id.clone())
}

async fn require_boot_instance(clients: &SeamClients<'_>, expected: &str) -> TestResult<()> {
    let actual = boots_instance(clients, false).await?;
    if actual != expected {
        return Err(format!("step=boot-instance expected={expected} observed={actual}").into());
    }
    Ok(())
}

type BackpackStack = (String, String, String, String, i64, String);

async fn backpack(clients: &SeamClients<'_>) -> TestResult<Vec<BackpackStack>> {
    let mut database = sqlx::PgConnection::connect(clients.url).await?;
    // The empty path names the bag itself. Negative ordinals preserve the owner's
    // newest-first order in each container, including every nested stack.
    let stacks = sqlx::query_as(
        "WITH RECURSIVE backpack(item_instance_id, world_id, path) AS (
           SELECT item_instance_id, world_id, ARRAY[]::numeric[]
           FROM game_item_container_slots WHERE character_id = $1::uuid AND world_id = $2::uuid
           UNION ALL
           SELECT child.item_instance_id, child.world_id,
                  array_append(parent.path, -child.placement_ordinal)
           FROM backpack parent
           JOIN (
             SELECT item_instance_id, world_id, parent_item_instance_id, placement_ordinal
             FROM game_item_container_entries WHERE character_id = $1::uuid AND world_id = $2::uuid
             UNION ALL
             SELECT item_instance_id, world_id, parent_item_instance_id, placement_ordinal
             FROM game_item_nested_entries WHERE world_id = $2::uuid
           ) child ON child.parent_item_instance_id = parent.item_instance_id
                  AND child.world_id = parent.world_id
         )
         SELECT i.item_instance_id::text, i.definition_family, i.definition_production_key,
                i.definition_revision_ref, i.quantity, b.path::text
         FROM backpack b JOIN game_item_instances i USING (item_instance_id, world_id)
         ORDER BY b.path",
    )
    .bind(uuid_text(&clients.characters[1]))
    .bind(uuid_text(&clients.world))
    .fetch_all(&mut database)
    .await?;
    database.close().await?;
    if stacks.is_empty() {
        return Err("step=backpack missing-durable-main-backpack".into());
    }
    Ok(stacks)
}

async fn durable_inventory(clients: &SeamClients<'_>) -> TestResult<Json<Value>> {
    let mut database = sqlx::PgConnection::connect(clients.url).await?;
    let snapshot = sqlx::query_scalar(
        "WITH RECURSIVE custody(item_instance_id, world_id, kind, placement) AS (
           SELECT item_instance_id, world_id, 'backpack', to_jsonb(s)
           FROM game_item_container_slots s WHERE character_id = $1::uuid AND world_id = $2::uuid
           UNION ALL
           SELECT item_instance_id, world_id, 'backpack_entry', to_jsonb(e)
           FROM game_item_container_entries e WHERE character_id = $1::uuid AND world_id = $2::uuid
           UNION ALL
           SELECT item_instance_id, world_id, 'equipment', to_jsonb(e)
           FROM game_character_equipment_slots e WHERE character_id = $1::uuid AND world_id = $2::uuid
           UNION ALL
           SELECT item_instance_id, world_id, 'inbox', to_jsonb(e)
           FROM game_item_character_inbox_locations e WHERE character_id = $1::uuid AND world_id = $2::uuid
           UNION ALL
           SELECT item_instance_id, world_id, 'depot', to_jsonb(e)
           FROM game_item_character_depot_locations e WHERE character_id = $1::uuid AND world_id = $2::uuid
           UNION ALL
           SELECT n.item_instance_id, n.world_id, 'nested', to_jsonb(n)
           FROM custody c JOIN game_item_nested_entries n
             ON n.parent_item_instance_id = c.item_instance_id AND n.world_id = c.world_id
         )
         SELECT jsonb_build_object(
           'items', COALESCE((
             SELECT jsonb_agg(jsonb_build_array(c.kind, c.placement, to_jsonb(i),
               COALESCE((SELECT jsonb_agg(to_jsonb(m) ORDER BY m.slot)
                         FROM game_item_imbuements m WHERE m.item_instance_id = i.item_instance_id), '[]'))
               ORDER BY i.item_instance_id, c.kind)
             FROM custody c JOIN game_item_instances i USING (item_instance_id, world_id)), '[]'),
           'stash', COALESCE((SELECT jsonb_agg(to_jsonb(s) ORDER BY definition_key, definition_revision)
             FROM game_character_stash_balances s WHERE character_id = $1::uuid AND world_id = $2::uuid), '[]'))",
    )
    .bind(uuid_text(&clients.characters[1]))
    .bind(uuid_text(&clients.world))
    .fetch_one(&mut database)
    .await?;
    database.close().await?;
    Ok(snapshot)
}

fn near_shrine(at: TilePos) -> bool {
    at.floor == SHRINE.floor && at.x.abs_diff(SHRINE.x).max(at.y.abs_diff(SHRINE.y)) == 1
}

async fn shrine_target(
    client: &mut oteryn_dev_client::DevClientSession,
    world: &BundleWorld,
    definition: NonZeroU32,
) -> TestResult<WorldObjectTarget> {
    let actor = client.world_spatial().actor_position;
    if !near_shrine(tile(actor)?) {
        return Err("step=shrine-target not-at-exact-shrine".into());
    }
    let position = spatial_basis::current(client)?.position(SHRINE);
    let map = tokio::time::timeout(Duration::from_secs(5), async {
        loop {
            let map = client
                .session_mut()
                .world_map_snapshot()
                .ok_or("step=shrine-target no-live-map")?;
            if map.header.origin == actor {
                return TestResult::Ok(map);
            }
            client
                .session_mut()
                .wait_for_events(Duration::from_secs(5))
                .await?;
        }
    })
    .await
    .map_err(|_| "step=shrine-target missing-map-for-arrived-position")??;
    if map.header.bundle_digest != world.base().digest() {
        return Err("step=shrine-target unexpected-live-bundle".into());
    }
    let tile = map
        .tiles
        .iter()
        .find(|tile| tile.position == position)
        .ok_or("step=shrine-target exact-position-not-in-live-map")?;
    let mut shrines = tile.items.iter().filter(|item| {
        item.definition == MapDefinition::Item(definition) && item.appearance_id == SHRINE_ITEM
    });
    let Some(MapOrigin::BaseOrdinal {
        ordinal,
        object_revision,
    }) = shrines.next().map(|item| item.origin)
    else {
        return Err(format!(
            "step=shrine-target missing-exact-item id={SHRINE_ITEM} position={position:?}"
        )
        .into());
    };
    if shrines.next().is_some() {
        return Err("step=shrine-target ambiguous-shrine-item".into());
    }
    let key = crate::map::view::placement_key(SHRINE, ordinal)
        .ok_or("step=shrine-target invalid-ordinal")?;
    let mut placement = map.header.bundle_digest.to_vec();
    placement.extend_from_slice(&key.to_be_bytes());
    Ok(WorldObjectTarget {
        placement,
        expected_revision: object_revision,
    })
}

async fn use_shrine(
    client: &mut oteryn_dev_client::DevClientSession,
    world: &BundleWorld,
    shrine: NonZeroU32,
    boots: NonZeroU32,
    rope: NonZeroU32,
) -> TestResult<imbue::ImbuementWindow> {
    verdict::Harness::global().progress("shrine-use");
    let caps = client.selected_capabilities();
    if ![
        imbue::CAPABILITY_IMBUE_V1,
        imbue::CAPABILITY_IMBUEMENT_SCROLL_CATALOGUE_V1,
        imbue::CAPABILITY_IMBUEMENT_SUCCESS_CHANCE_V1,
    ]
    .iter()
    .all(|cap| caps.contains(cap))
    {
        return Err("step=shrine-use missing-imbuement-catalogue-or-success-capability".into());
    }
    let before = client.inventory().cloned();
    let shrine = shrine_target(client, world, shrine).await?;
    let use_payload = world_object::encode_use_intent(&shrine)
        .map_err(|error| format!("step=shrine-open encode={error:?}"))?;
    let opened = client.session_mut().world_context_use(&use_payload).await?;
    let (open_reply, open_success) = imbue::decode_imbuement_reply_with_success(&opened.payload)
        .map_err(|error| format!("step=shrine-open result={opened:?} decode={error:?}"))?;
    let empty = imbue::ImbuementWindow {
        slot_count: 0,
        applied: Vec::new(),
        offers: Vec::new(),
        clear_gold: 15_000,
    };
    if opened.status != CommandStatus::Accepted
        || open_reply.result != imbue::ImbuementResult::Ok
        || open_reply.window != Some(empty)
        || !open_success.is_empty()
        || client.inventory() != before.as_ref()
    {
        return Err(format!("step=shrine-open observed={open_reply:?} result={opened:?}").into());
    }

    // The production starter rope (3003) has no imbuement slot in the donor item profile.
    let ineligible = client
        .inventory()
        .and_then(|inventory| {
            inventory
                .entries
                .iter()
                .find(|item| item.item_definition_ref == rope)
        })
        .ok_or("step=shrine-ineligible starter-rope-not-carried")?
        .handle;
    let (status, reply, success) = item_on_shrine(client, &shrine, ineligible).await?;
    if status != CommandStatus::Accepted
        || reply.result != imbue::ImbuementResult::NotAllowed
        || reply.window.is_some()
        || !success.is_empty()
        || client.inventory() != before.as_ref()
    {
        return Err(format!(
            "step=shrine-ineligible expected=NotAllowed observed={status:?}/{reply:?}/{success:?}"
        )
        .into());
    }

    let item = carried_boots(client, boots)?;
    let (status, reply, success) = item_on_shrine(client, &shrine, item).await?;
    let expected = imbue::ImbuementWindow {
        slot_count: 1,
        applied: Vec::new(),
        offers: expected_offers(),
        clear_gold: 15_000,
    };
    if status != CommandStatus::Accepted
        || reply.result != imbue::ImbuementResult::Ok
        || reply.window.as_ref() != Some(&expected)
        || success != [100; 6]
        || client.inventory() != before.as_ref()
    {
        return Err(format!(
            "step=shrine-quote observed={reply:?} success={success:?} expected={expected:?}"
        )
        .into());
    }
    reply
        .window
        .ok_or("step=shrine-quote missing-window".into())
}

async fn item_on_shrine(
    client: &mut oteryn_dev_client::DevClientSession,
    shrine: &WorldObjectTarget,
    item: oteryn_dev_client::ItemHandle,
) -> TestResult<(CommandStatus, imbue::ImbuementReply, Vec<u8>)> {
    let payload = world_object::encode_item_use_intent(&UseIntent {
        target: UseTarget::Item(item),
        use_with: None,
        use_with_map_item: Some(MapUseTarget::Object(shrine.clone())),
        use_with_position: None,
    })
    .map_err(|error| format!("step=shrine-quote encode={error:?}"))?;
    let result = client.session_mut().world_context_use(&payload).await?;
    let (reply, success) = imbue::decode_imbuement_reply_with_success(&result.payload)
        .map_err(|error| format!("step=shrine-quote result={result:?} decode={error:?}"))?;
    Ok((result.status, reply, success))
}

async fn walk_to_shrine(
    client: &mut oteryn_dev_client::DevClientSession,
    world: &BundleWorld,
) -> TestResult<()> {
    let trace = uuid_text(
        &client
            .session_mut()
            .connection_trace()
            .ok_or("step=walk missing-wire-trace")?,
    );
    let start = tile(client.world_spatial().actor_position)?;
    let path =
        route(world, start, near_shrine).ok_or("step=shrine-route no-route-to-exact-shrine")?;
    let mut last_step = None;
    for direction in path {
        let from = tile(client.world_spatial().actor_position)?;
        let expected =
            destination(world, from, direction).ok_or("step=shrine-route missing-landing")?;
        let before = harness_support::StepState {
            position: client.world_spatial().actor_position,
            sequence: client.last_server_sequence(),
        };
        let outcome = client.session_mut().step_observed(direction, |command_id, server_sequence, status, payload| {
            evidence(&format!("g32_step_frame trace={trace} attempt=1 command_id={command_id} server_sequence={server_sequence} status={status:?} payload={payload:02x?}"));
        }).await?;
        if outcome.disposition == StepDisposition::TooEarly {
            let observed = (|| -> TestResult {
                let log = required("NODE_BOOT_STEP_CLOCK_LOG")?;
                let session = uuid_text(client.join_snapshot().game_session_id.as_bytes());
                let clock = harness_support::RefusedStepClock::read(
                    Path::new(&log),
                    &session,
                    last_step.ok_or("TooEarly arrived before a committed step")?,
                    outcome.command_id,
                )?;
                let after = harness_support::StepState {
                    position: client.world_spatial().actor_position,
                    sequence: client.last_server_sequence(),
                };
                harness_support::verify_too_early(
                    before,
                    after,
                    outcome.result_server_sequence,
                    clock,
                )
            })();
            // The wire permits TooEarly only when another step occupies the buffer.
            // This loop awaits each result before sending the next step.
            return Err(verdict::HarnessError::boxed(
                verdict::Cause::ServerRefused {
                    code: StepDisposition::TooEarly as u32,
                },
                format!(
                    "step=shrine-route sole-step-refused trace={trace} observed={outcome:?} clock_check={observed:?}"
                ),
            ));
        }
        if outcome.status != CommandStatus::Accepted
            || outcome.disposition != StepDisposition::Moved
            || tile(client.world_spatial().actor_position)? != expected
            || outcome.world_spatial_delta.is_none()
        {
            return Err(format!("step=shrine-route trace={trace} from={from:?} expected={expected:?} observed={outcome:?}").into());
        }
        last_step = Some(outcome.command_id);
        verdict::Harness::global().progress("walk");
        client.take_events();
    }
    Ok(())
}

async fn journey(clients: &SeamClients<'_>, world: &BundleWorld) -> TestResult<String> {
    let [report_trace, report_relog_trace] = bug_leg(clients).await?;
    let mut client = connect_world(clients, 0xde).await?;
    let definitions = provisioning::item_index()?;
    let boots = provisioning::item_reference(&definitions, LEATHER_BOOTS)?;
    let rope = provisioning::item_reference(&definitions, ROPE)?;
    let shrine = provisioning::item_reference(&definitions, u32::from(SHRINE_ITEM))?;
    let instance = boots_instance(clients, true).await?;
    stow_boots(&mut client, boots).await?;
    require_boot_instance(clients, &instance).await?;
    walk_to_shrine(&mut client, world).await?;
    let at = tile(client.world_spatial().actor_position)?;
    let first = use_shrine(&mut client, world, shrine, boots, rope).await?;
    require_boot_instance(clients, &instance).await?;
    let before = backpack(clients).await?;
    let previous = client.join_snapshot().game_session_id;
    let shrine_trace = logout(&mut client).await?;
    drop(client);

    let mut fresh = connect_world(clients, 0xdf).await?;
    if fresh.join_snapshot().game_session_id == previous
        || tile(fresh.world_spatial().actor_position)? != at
    {
        return Err("step=shrine-relog expected=fresh-admission-at-shrine-approach".into());
    }
    require_boot_instance(clients, &instance).await?;
    let restored = backpack(clients).await?;
    if restored != before {
        return Err(format!(
            "step=backpack changed-after-relog before={before:?} observed={restored:?}"
        )
        .into());
    }
    let mut shovels = restored.iter().filter(|stack| stack.2 == SHOVEL);
    if shovels.next().is_none_or(|stack| stack.4 != 1) || shovels.next().is_some() {
        return Err("step=shrine-relog missing-single-starter-shovel".into());
    }
    let pre_quote = durable_inventory(clients).await?;
    let wire_before = fresh
        .inventory()
        .cloned()
        .ok_or("step=shrine-relog missing-inventory")?;
    fresh.take_events();
    if use_shrine(&mut fresh, world, shrine, boots, rope).await? != first {
        return Err("step=shrine-relog quote-changed".into());
    }
    let post_quote = durable_inventory(clients).await?;
    require_boot_instance(clients, &instance).await?;
    let shrine_relog_trace = logout(&mut fresh).await?;
    // The quote is read-only. Observe through the terminal result so a trailing
    // inventory update cannot hide behind the quote's command result.
    let inventory_deltas = fresh
        .take_events()
        .iter()
        .filter(|event| matches!(event, oteryn_dev_client::SessionEvent::Inventory(_)))
        .count();
    if post_quote != pre_quote
        || durable_inventory(clients).await? != pre_quote
        || inventory_deltas != 0
        || fresh.inventory() != Some(&wire_before)
    {
        return Err(format!("step=shrine-relog read-only-quote-changed-inventory inventory_deltas={inventory_deltas}").into());
    }
    let log = std::fs::read_to_string(required("NODE_BOOT_STEP_CLOCK_LOG")?)?;
    for trace in [
        report_trace,
        report_relog_trace,
        shrine_trace,
        shrine_relog_trace,
    ] {
        reject_logged_logout_busy(&log, &trace)?;
    }
    Ok(format!(
        "bug-report=durable-global-valid-additions=2-invalid=Invalid-global-count-and-max=unchanged-map=32369,32241,6 shrine=32369,32241,-6 shrine-id={SHRINE_ITEM} uses=2 rope=NotAllowed boots-instance={instance} backpack-stacks={} offers=Swiftness,Vibrancy fees=7500,60000,250000 success=100,100,100,100,100,100 quotes=2 relog=verified logout-witnesses=4 post-quote-custody=unchanged inventory-deltas={inventory_deltas}",
        before.len() - 1,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn map_bug_request_is_valid_and_unknown_category_is_not() {
        assert!(
            wire::validate_player_report(&request(wire::BUG_CATEGORY_MAP, (10, 20, 7))).is_ok()
        );
        assert_eq!(
            wire::validate_player_report(&request(wire::MAX_BUG_CATEGORY + 1, (0, 0, 0))),
            Err(wire::PlayerReportCode::Invalid)
        );
        assert_eq!(token("a  b"), "a-b");
    }

    #[test]
    fn logout_requires_the_accepted_sequence_after_durable_release() -> TestResult {
        let retry = "oteryn-game-server ts=1 level=warn module=gameplay_transport event=holder_checkout_retry command_id=4 attempt=1";
        let recovered = "oteryn-game-server ts=1 level=warn module=gameplay_transport event=logout_fence_recovered command_id=4 attempts=2";
        let released = "oteryn-game-server ts=1 level=warn module=gameplay_transport event=qualification_logout_release session=session-1 command_id=4 release_committed_ns=10 result_server_sequence=7 result_sampled_ns=11";
        verify_logout_release(&[recovered, released], "session-1", 7)?;
        verify_logout_release(&[retry, recovered, released], "session-1", 7)?;
        verify_logout_release(&[released], "session-1", 7)?;
        assert!(verify_logout_release(&[retry, released], "session-1", 7).is_err());
        assert!(verify_logout_release(&[recovered], "session-1", 7).is_err());
        assert!(verify_logout_release(&[released, recovered], "session-1", 7).is_err());
        assert!(verify_logout_release(&[released, released], "session-1", 7).is_err());
        assert!(verify_logout_release(&[released], "session-2", 7).is_err());
        assert!(verify_logout_release(&[released], "session-1", 8).is_err());
        let late = released.replace("release_committed_ns=10", "release_committed_ns=12");
        assert!(verify_logout_release(&[&late], "session-1", 7).is_err());
        Ok(())
    }

    #[test]
    fn logout_busy_on_the_same_trace_is_fatal_without_a_command_id() -> TestResult {
        let log = concat!(
            "oteryn-game-server ts=1 level=warn module=gameplay_transport event=logout_busy trace=trace-2 stage=release_retry_exhausted\n",
            "oteryn-game-server ts=2 level=warn module=gameplay_transport event=logout_fence_recovered trace=trace-1 command_id=4\n",
        );
        reject_logged_logout_busy(log, "trace-1")?;
        let error = reject_logged_logout_busy(log, "trace-2")
            .err()
            .ok_or("Busy accepted")?;
        assert!(error.to_string().contains("trace=trace-2"));
        Ok(())
    }
}
