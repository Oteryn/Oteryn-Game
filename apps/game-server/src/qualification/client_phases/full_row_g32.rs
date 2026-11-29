//! G32 qualifies the player bug report queue and the Leather Boots shrine quote
//! on real admitted connections, with durable readback after logout.
use super::*;
use crate::content::ReferenceImbuementFamily::IncreaseSpeed;
use oteryn_dev_client::client_runtime::imbue::{ImbueCommand, ImbueResponse, send};
use oteryn_dev_client::client_runtime::inventory::MoveRequest;
use oteryn_protocol_oteryn::imbuement as imbue;
use oteryn_protocol_oteryn::item_view::{EquipmentSlot, ItemMoveDestination, ItemMoveOutcome};
use oteryn_protocol_oteryn::player_report as wire;
use serde_json::{Value, json};
use sqlx::{Connection, types::Json};
use std::num::NonZeroU32;

const COMMENT: &str = "G32 bug report: the depot chest closed by itself";
const EARLIER_COMMENT: &str = "G32 earlier bug report: the map marker disappeared";
const LEATHER_BOOTS: u32 = 3552;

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
    let map = (
        u16::try_from(at.x)?,
        u16::try_from(at.y)?,
        u8::try_from(at.floor)?,
    );
    let stored = append_report(
        clients,
        &mut client,
        &before,
        &request(wire::BUG_CATEGORY_MAP, map),
    )
    .await?;
    // The bounded wire codec can send an unknown category. The server's report owner
    // must decode the request and produce the semantic refusal.
    let refused = report(&mut client, &request(wire::MAX_BUG_CATEGORY + 1, (0, 0, 0))).await?;
    if refused
        != (wire::PlayerReportReply {
            code: wire::PlayerReportCode::Invalid,
            report: 0,
            wait_seconds: 0,
        })
    {
        return Err(format!("step=invalid observed={refused:?}").into());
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

async fn quote(
    client: &mut oteryn_dev_client::DevClientSession,
    boots: NonZeroU32,
) -> TestResult<ImbueResponse> {
    verdict::Harness::global().progress("shrine-quote");
    if !client
        .selected_capabilities()
        .contains(&imbue::CAPABILITY_IMBUEMENT_SCROLL_CATALOGUE_V1)
    {
        return Err("step=shrine-quote expanded-imbuement-catalogue-not-selected".into());
    }
    let item = carried_boots(client, boots)?;
    let before = client.inventory().cloned();
    let success_selected = client
        .selected_capabilities()
        .contains(&imbue::CAPABILITY_IMBUEMENT_SUCCESS_CHANCE_V1);
    let response = send(
        client.session_mut(),
        &ImbueCommand(imbue::ImbuementRequest {
            item,
            action: imbue::ImbuementAction::Query,
        }),
    )
    .await?;
    let expected = imbue::ImbuementReply {
        result: imbue::ImbuementResult::Ok,
        window: Some(imbue::ImbuementWindow {
            slot_count: 1,
            applied: Vec::new(),
            offers: expected_offers(),
            clear_gold: 15_000,
        }),
    };
    let expected_success: &[u8] = if success_selected { &[100; 6] } else { &[] };
    if response.status != CommandStatus::Accepted
        || response.reply.as_ref() != Some(&expected)
        || response.success != expected_success
        || client.inventory() != before.as_ref()
    {
        return Err(
            format!("step=shrine-quote observed={response:?} expected={expected:?}").into(),
        );
    }
    Ok(response)
}

async fn walk_to_shrine(
    client: &mut oteryn_dev_client::DevClientSession,
    world: &BundleWorld,
) -> TestResult<TilePos> {
    let positions = full_e2ef7::shrine_positions()?;
    let near = |at: TilePos| {
        positions.iter().copied().find(|shrine| {
            at.floor == shrine.floor && at.x.abs_diff(shrine.x).max(at.y.abs_diff(shrine.y)) <= 1
        })
    };
    let start = tile(client.world_spatial().actor_position)?;
    let path = route(world, start, |at| near(at).is_some())
        .ok_or("step=shrine-route no-reachable-imbuing-shrine")?;
    for direction in path {
        let from = tile(client.world_spatial().actor_position)?;
        let expected =
            destination(world, from, direction).ok_or("step=shrine-route missing-landing")?;
        let result = client.step_retrying(direction).await?;
        if result.disposition != StepDisposition::Moved
            || result.world_spatial_delta.is_none()
            || tile(client.world_spatial().actor_position)? != expected
        {
            return Err(format!(
                "step=shrine-route from={from:?} expected={expected:?} observed={result:?}"
            )
            .into());
        }
        verdict::Harness::global().progress("walk");
        client.take_events();
    }
    near(tile(client.world_spatial().actor_position)?)
        .ok_or("step=shrine-route not-within-shrine-reach".into())
}

async fn journey(clients: &SeamClients<'_>, world: &BundleWorld) -> TestResult<String> {
    bug_leg(clients).await?;
    let mut client = connect_world(clients, 0xde).await?;
    let boots = provisioning::item_reference(&provisioning::item_index()?, LEATHER_BOOTS)?;
    stow_boots(&mut client, boots).await?;
    let shrine = walk_to_shrine(&mut client, world).await?;
    let at = tile(client.world_spatial().actor_position)?;
    let first = quote(&mut client, boots).await?;
    let previous = client.join_snapshot().game_session_id;
    logout(&mut client).await?;
    drop(client);

    let mut fresh = connect_world(clients, 0xdf).await?;
    if fresh.join_snapshot().game_session_id == previous
        || tile(fresh.world_spatial().actor_position)? != at
    {
        return Err("step=shrine-relog expected=fresh-admission-at-shrine-approach".into());
    }
    if quote(&mut fresh, boots).await? != first {
        return Err("step=shrine-relog quote-changed".into());
    }
    logout(&mut fresh).await?;
    Ok(format!(
        "bug-report=durable invalid=Invalid shrine={},{},{} item=Leather-Boots offers=Swiftness,Vibrancy fees=7500,60000,250000 quotes=2 relog=verified",
        shrine.x, shrine.y, shrine.floor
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
