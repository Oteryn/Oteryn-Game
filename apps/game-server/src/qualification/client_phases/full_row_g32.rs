//! G32 qualifies the player bug report queue and the Leather Boots shrine quote
//! on real admitted connections, with durable readback after logout.
use super::*;
use crate::content::ReferenceImbuementFamily::IncreaseSpeed;
use oteryn_dev_client::client_runtime::inventory::MoveRequest;
use oteryn_protocol_oteryn::imbuement as imbue;
use oteryn_protocol_oteryn::item_view::{EquipmentSlot, ItemMoveDestination, ItemMoveOutcome};
use oteryn_protocol_oteryn::player_report as wire;
use oteryn_protocol_oteryn::world_map::{MapDefinition, MapOrigin};
use oteryn_protocol_oteryn::world_object::{self, WorldObjectTarget};
use serde_json::{Value, json};
use sqlx::{Connection, types::Json};
use std::num::NonZeroU32;

const COMMENT: &str = "G32 bug report: the depot chest closed by itself";
const EARLIER_COMMENT: &str = "G32 earlier bug report: the map marker disappeared";
const LEATHER_BOOTS: u32 = 3552;
const ROPE: u32 = 3003;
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
        "SELECT report_no, to_jsonb(report) FROM game_player_reports AS report WHERE reporter_character_id = encode($1, 'hex')::uuid ORDER BY report_no",
    )
    .bind(clients.characters[1].as_slice())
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

async fn logout(client: &mut oteryn_dev_client::DevClientSession) -> TestResult {
    let (result, observed, _, _) = logout_once(client).await?;
    if result != Some(LogoutResult::Accepted) {
        return Err(format!("step=logout observed={observed}").into());
    }
    Ok(())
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

async fn bug_leg(clients: &SeamClients<'_>) -> TestResult<()> {
    character_prep::declare_seeded(
        "G32",
        "forgotten-knowledge-tomes",
        "shrine use needs the quest tomes",
    );
    character_prep::seed_quest_track(
        clients,
        1,
        "oteryn:quest.forgotten_knowledge_quest",
        "oteryn:quest-progress/quest/u11_02/forgotten_knowledge/tomes",
        1,
    )
    .await?;
    let mut client = connect_world(clients, 0xdc).await?;
    if !client
        .selected_capabilities()
        .contains(&wire::CAPABILITY_PLAYER_REPORT_V1)
    {
        return Err("step=admit observed=capability-76-not-selected".into());
    }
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
    logout(&mut client).await?;
    drop(client);
    let mut fresh = connect_world(clients, 0xdd).await?;
    if fresh.join_snapshot().game_session_id == previous || rows(clients).await? != stored {
        return Err("step=fresh expected=new-admission-with-unchanged-queue".into());
    }
    logout(&mut fresh).await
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
    let (status, reply, success) = query_item_at_shrine(client, ineligible).await?;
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
    let (status, reply, success) = query_item_at_shrine(client, item).await?;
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

/// The shrine's zero-slot picker names no item: the player then picks one and the client
/// sends the imbuement command for it, as the shipped imbue panel does.
async fn query_item_at_shrine(
    client: &mut oteryn_dev_client::DevClientSession,
    item: oteryn_dev_client::ItemHandle,
) -> TestResult<(CommandStatus, imbue::ImbuementReply, Vec<u8>)> {
    let response = oteryn_dev_client::client_runtime::imbue::send(
        client.session_mut(),
        &oteryn_dev_client::client_runtime::imbue::ImbueCommand(imbue::ImbuementRequest {
            item,
            action: imbue::ImbuementAction::Query,
        }),
    )
    .await?;
    let reply = response
        .reply
        .ok_or_else(|| format!("step=shrine-quote status={:?} no-reply", response.status))?;
    Ok((response.status, reply, response.success))
}

async fn walk_to_shrine(
    client: &mut oteryn_dev_client::DevClientSession,
    world: &BundleWorld,
) -> TestResult<()> {
    use oteryn_dev_client::native_session::STEP_RETRY_ATTEMPTS;

    let start = tile(client.world_spatial().actor_position)?;
    let path =
        route(world, start, near_shrine).ok_or("step=shrine-route no-route-to-exact-shrine")?;
    let mut last_step = None;
    for direction in path {
        let from = tile(client.world_spatial().actor_position)?;
        let expected =
            destination(world, from, direction).ok_or("step=shrine-route missing-landing")?;
        for attempt in 1..=STEP_RETRY_ATTEMPTS {
            let before = harness_support::StepState {
                position: client.world_spatial().actor_position,
                sequence: client.last_server_sequence(),
            };
            let outcome = client.session_mut().step_observed(direction, |command_id, server_sequence, status, payload| {
                evidence(&format!("g32_step_frame attempt={attempt} command_id={command_id} server_sequence={server_sequence} status={status:?} payload={payload:02x?}"));
            }).await?;
            let landed = tile(client.world_spatial().actor_position)?;
            match (outcome.status, outcome.disposition) {
                (CommandStatus::Accepted, StepDisposition::Moved)
                    if landed == expected && outcome.world_spatial_delta.is_some() =>
                {
                    last_step = Some(outcome.command_id);
                    break;
                }
                (CommandStatus::Rejected, StepDisposition::TooEarly)
                    if attempt < STEP_RETRY_ATTEMPTS =>
                {
                    let after = harness_support::StepState {
                        position: client.world_spatial().actor_position,
                        sequence: client.last_server_sequence(),
                    };
                    // The step clock log is optional: without it the refusal is retried after
                    // its advertised wait, unverified.
                    if let Some(log) = std::env::var_os("NODE_BOOT_STEP_CLOCK_LOG") {
                        let session = uuid_text(client.join_snapshot().game_session_id.as_bytes());
                        let clock = harness_support::RefusedStepClock::read(
                            Path::new(&log),
                            &session,
                            last_step.ok_or("TooEarly arrived before a committed step")?,
                            outcome.command_id,
                        )?;
                        harness_support::verify_too_early(
                            before,
                            after,
                            outcome.result_server_sequence,
                            clock,
                        )?;
                    }
                    tokio::time::sleep(Duration::from_millis(u64::from(outcome.step_wait_ms)))
                        .await;
                }
                _ => {
                    return Err(format!(
                        "step=shrine-route from={from:?} expected={expected:?} observed={outcome:?}"
                    )
                    .into());
                }
            }
        }
        verdict::Harness::global().progress("walk");
        client.take_events();
    }
    Ok(())
}

async fn journey(clients: &SeamClients<'_>, world: &BundleWorld) -> TestResult<String> {
    bug_leg(clients).await?;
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
    logout(&mut client).await?;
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
    if use_shrine(&mut fresh, world, shrine, boots, rope).await? != first {
        return Err("step=shrine-relog quote-changed".into());
    }
    require_boot_instance(clients, &instance).await?;
    logout(&mut fresh).await?;
    Ok(format!(
        "bug-report=durable-invalid=Invalid-global-count-and-max=unchanged-map=32369,32241,6 shrine=32369,32241,-6 shrine-id={SHRINE_ITEM} uses=2 rope=NotAllowed boots-instance={instance} backpack-stacks={} offers=Swiftness,Vibrancy fees=7500,60000,250000 success=100,100,100,100,100,100 quotes=2 relog=verified",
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
}
