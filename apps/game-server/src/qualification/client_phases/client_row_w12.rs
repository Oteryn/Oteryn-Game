//! Live Cyclopedia map replies for the production client reducer replay.
use super::*;
use oteryn_dev_client::client_runtime::cyclopedia_map as wire;
use oteryn_dev_client::{DevClientSession, SessionEvent};
use oteryn_protocol_oteryn::inventory_capacity::{
    CAPABILITY_INVENTORY_CAPACITY_V1, InventoryCapacity,
};
use oteryn_protocol_oteryn::item_view::CharacterInventory;
use sqlx::Connection;
use std::collections::BTreeSet;

fn capture(root: &Path, name: &str, bytes: &[u8]) -> TestResult {
    use std::io::Write;
    std::fs::File::create_new(root.join(name))?.write_all(bytes)?;
    Ok(())
}

const FULL_STAGE: TilePos = TilePos {
    x: 33713,
    y: 31185,
    floor: -7,
};
const CLIENT_STAGE: TilePos = TilePos {
    x: 32551,
    y: 32515,
    floor: -7,
};
const DISCOVERY_NOTICE: &str = "Subarea discovered! All seven points of interest found.";
pub(super) const DONATION_GOAL: u32 = 10_000_000;

pub(super) struct CheckedClient {
    client: DevClientSession,
    capacity: harness_support::CapacityAssertions,
    expected_change: Option<InventoryCapacity>,
    admission_sequence: Option<u64>,
}

impl std::ops::Deref for CheckedClient {
    type Target = DevClientSession;

    fn deref(&self) -> &Self::Target {
        &self.client
    }
}

impl std::ops::DerefMut for CheckedClient {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.client
    }
}

impl CheckedClient {
    pub(super) async fn admit(clients: &SeamClients<'_>, tag: u8) -> TestResult<Self> {
        let mut client = connect_character(clients, tag, 0).await?;
        if !client
            .selected_capabilities()
            .contains(&CAPABILITY_INVENTORY_CAPACITY_V1)
        {
            return Err("W12 admission omitted inventory capacity capability".into());
        }
        let expected = committed_capacity(clients).await?;
        let first_sequence = client
            .session_mut()
            .last_server_sequence()
            .checked_add(1)
            .ok_or("W12 exhausted server sequence at admission")?;
        let mut checked = Self {
            capacity: harness_support::CapacityAssertions::new(
                client.selected_capabilities(),
                expected,
            ),
            client,
            expected_change: None,
            admission_sequence: Some(first_sequence),
        };
        tokio::time::timeout(Duration::from_secs(20), async {
            loop {
                check_events(&mut checked)?;
                if checked.capacity.last().is_some() {
                    return TestResult::Ok(());
                }
                checked.service_liveness(Duration::from_millis(100)).await?;
            }
        })
        .await
        .map_err(|_| "W12 missing first capacity frame")??;
        evidence(&format!(
            "W12_CAPACITY admission={expected:?} server_sequence={first_sequence}"
        ));
        Ok(checked)
    }

    pub(super) async fn expect_committed_capacity(
        &mut self,
        clients: &SeamClients<'_>,
        command: &str,
    ) -> TestResult<()> {
        if self.expected_change.is_some() {
            return Err("W12 prior capacity expectation remains unconsumed".into());
        }
        let expected = committed_capacity(clients).await?;
        if self.capacity.last() != Some(expected) {
            self.expected_change = Some(expected);
        }
        evidence(&format!(
            "W12_CAPACITY cause={command} committed={expected:?}"
        ));
        Ok(())
    }

    pub(super) fn capacity_change_pending(&self) -> bool {
        self.expected_change.is_some()
    }
}

// Committed carried items and their custody path, including nested entries and pouch coins.
pub(super) const CARRIED_ITEMS: &str = "
WITH RECURSIVE carried(item, parent, ordinal, path) AS (
    SELECT item_instance_id, NULL::uuid, NULL::numeric, ARRAY[item_instance_id]
      FROM game_item_container_slots WHERE character_id=encode($1,'hex')::uuid
    UNION ALL
    SELECT item_instance_id, NULL::uuid, slot::numeric, ARRAY[item_instance_id]
      FROM game_character_equipment_slots WHERE character_id=encode($1,'hex')::uuid
    UNION ALL
    SELECT n.item_instance_id, n.parent_item_instance_id, n.placement_ordinal,
           ARRAY[n.parent_item_instance_id,n.item_instance_id]
      FROM game_item_character_inbox_locations p
      JOIN game_item_instances i ON i.item_instance_id=p.item_instance_id
      JOIN game_item_nested_entries n ON n.parent_item_instance_id=p.item_instance_id
     WHERE p.character_id=encode($1,'hex')::uuid
       AND i.definition_production_key='oteryn:item.tibia.i23721'
    UNION ALL
    SELECT e.item, c.item, e.ordinal, c.path || e.item
      FROM carried c JOIN (
           SELECT item_instance_id AS item, parent_item_instance_id AS parent, placement_ordinal AS ordinal
             FROM game_item_container_entries
           UNION ALL
           SELECT item_instance_id, parent_item_instance_id, placement_ordinal
             FROM game_item_nested_entries
      ) e ON e.parent=c.item
     WHERE NOT (c.item = ANY(c.path[1:cardinality(c.path)-1]))
)
";

async fn committed_capacity(clients: &SeamClients<'_>) -> TestResult<InventoryCapacity> {
    use crate::content::{ReferenceItemField, native_gameplay::ItemProfilesDocument};
    static ITEMS: std::sync::OnceLock<Result<ItemProfilesDocument, String>> =
        std::sync::OnceLock::new();
    let items = ITEMS
        .get_or_init(|| {
            let input = native_input().map_err(|error| error.to_string())?;
            let data = input
                .item_profiles
                .as_ref()
                .ok_or("missing item weight profiles")?;
            serde_json::from_slice(&data.bytes).map_err(|error| error.to_string())
        })
        .as_ref()
        .map_err(Clone::clone)?;
    let mut db = sqlx::PgConnection::connect(clients.url).await?;
    let mut tx = db.begin().await?;
    sqlx::query("SET TRANSACTION ISOLATION LEVEL REPEATABLE READ, READ ONLY")
        .execute(&mut *tx)
        .await?;
    let (level, vocation): (i64, String) = sqlx::query_as(
        "SELECT p.level, COALESCE(b.vocation,'none') FROM game_character_progression_state p
         LEFT JOIN game_character_build_state b USING(character_id)
         WHERE p.character_id=encode($1,'hex')::uuid",
    )
    .bind(clients.characters[0].as_slice())
    .fetch_one(&mut *tx)
    .await?;
    // Global Newhaven base and the accepted Formulae knight curve (D1199/D1230l).
    let capacity = match (vocation.as_str(), level) {
        ("knight", 8..) => 47_000 + 2_500 * level,
        ("knight" | "sorcerer", 1..=7) => 59_000 + 1_000 * level,
        ("none", 1..) => 56_000 + 2_000 * level,
        _ => return Err(format!("unexpected W12 capacity build {vocation} level={level}").into()),
    };
    let rows: Vec<(String, String, String, i64)> = sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "{CARRIED_ITEMS}
         SELECT i.item_instance_id::text, i.definition_production_key, i.definition_revision_ref,
                i.quantity::bigint
         FROM carried c JOIN game_item_instances i ON i.item_instance_id=c.item
         WHERE i.lifecycle=1 LIMIT 257"
    )))
    .bind(clients.characters[0].as_slice())
    .fetch_all(&mut *tx)
    .await?;
    tx.commit().await?;
    let mut seen = BTreeSet::new();
    let mut weight = 0_u64;
    if rows.len() > 256 {
        return Err("W12 carried inventory exceeds audit bound".into());
    }
    for (instance, key, revision, count) in rows {
        if !seen.insert(instance) {
            return Err("W12 repeated instance in committed carried tree".into());
        }
        let item = items
            .records
            .iter()
            .find(|item| {
                let definition = &item.production_definition;
                definition.production_key == key && definition.revision_ref == revision
            })
            .ok_or_else(|| format!("missing W12 weight profile for {key}/{revision}"))?;
        let ReferenceItemField::Known(ref physical) = item.semantics.physical else {
            return Err(format!("missing physical profile for {key}").into());
        };
        let ReferenceItemField::Known(unit) = physical.weight else {
            return Err(format!("missing weight for {key}").into());
        };
        weight += u64::from(unit) * u64::try_from(count)?;
    }
    InventoryCapacity::from_carried(u64::try_from(capacity)?, weight)
        .ok_or_else(|| "W12 capacity outside wire range".into())
}

pub(super) async fn staged_character(
    clients: &SeamClients<'_>,
    world: &BundleWorld,
    funded: bool,
) -> TestResult<character_prep::DedicatedCharacter> {
    if funded {
        stage_named_character(
            clients,
            world,
            "Cyclopedia Explorer",
            FULL_STAGE,
            (305, 306),
            true,
        )
        .await
    } else {
        stage_named_character(
            clients,
            world,
            "Cyclopedia Surveyor",
            CLIENT_STAGE,
            (24, 514),
            false,
        )
        .await
    }
}

async fn stage_named_character(
    clients: &SeamClients<'_>,
    world: &BundleWorld,
    name: &str,
    stage: TilePos,
    membership: (u32, u32),
    funded: bool,
) -> TestResult<character_prep::DedicatedCharacter> {
    if world.base().subareas.resolve(stage.x, stage.y, stage.floor) != Some(membership)
        || !world.enterable(stage)
    {
        return Err(
            format!("W12 staging tile is not enterable in {membership:?}: {stage:?}").into(),
        );
    }
    let dedicated =
        character_prep::dedicated_named_character(clients, "NODE_BOOT_W12_ACCOUNT", Some(name))
            .await?;
    let scope = dedicated.clients(clients);
    let mut initial = CheckedClient::admit(&scope, 0xfa).await?;
    if funded {
        let committed_before = funding_custody(&scope).await?;
        let before = initial
            .session_mut()
            .inventory()
            .cloned()
            .ok_or("W12 funding requires the live starter inventory")?;
        request_fixture_control(
            uuid_text(initial.join_snapshot().game_session_id.as_bytes()),
            "--profile",
            "w12-donation".to_owned(),
        )
        .await
        .map_err(|reason| format!("W12 crystal-coin fixture refused: {reason}"))?;
        evidence("FIXTURE row=W12 profile=w12-donation crystal_stacks=10 stack_size=100");
        initial
            .expect_committed_capacity(&scope, "fixture-gold")
            .await?;
        let after = observe_inventory_change(&mut initial).await?;
        check_funding_inventory(&before, &after)?;
        log_command_send(
            &mut initial,
            oteryn_protocol_oteryn::logout::COMMAND_TYPE_LOGOUT_INTENT,
        );
        harness_support::asserted_logout(&mut initial, scope.url).await?;
        check_closed_session_events(&mut initial)?;
        check_funding_custody(&committed_before, &funding_custody(&scope).await?)?;
    } else {
        log_command_send(
            &mut initial,
            oteryn_protocol_oteryn::logout::COMMAND_TYPE_LOGOUT_INTENT,
        );
        harness_support::asserted_logout(&mut initial, scope.url).await?;
        check_closed_session_events(&mut initial)?;
    }
    drop(initial);
    wait_character_released(&scope, 0).await?;
    let mut db = sqlx::PgConnection::connect(scope.url).await?;
    let mut tx = db.begin().await?;
    let changed = sqlx::query(
        "UPDATE game_character_last_positions AS p
         SET tile_x=$3, tile_y=$4, tile_floor=$5, write_sequence=write_sequence+1
         WHERE p.character_id=encode($1,'hex')::uuid AND p.world_id=encode($2,'hex')::uuid
           AND NOT EXISTS (
               SELECT 1 FROM game_durability_reconnect_sessions AS s
               WHERE s.character_id=p.character_id AND s.world_id=p.world_id AND s.session_state<>3
           )",
    )
    .bind(scope.characters[0].as_slice())
    .bind(scope.world.as_slice())
    .bind(i32::from(stage.x))
    .bind(i32::from(stage.y))
    .bind(i16::from(-stage.floor))
    .execute(&mut *tx)
    .await?;
    if changed.rows_affected() != 1 {
        return Err("W12 staging requires one saved offline position".into());
    }
    tx.commit().await?;
    evidence(&format!(
        "FIXTURE_PLACEMENT row=W12 account=q_w12 character={name:?} position={stage:?} carried_gold_granted={}",
        if funded { DONATION_GOAL } else { 0 }
    ));
    Ok(dedicated)
}

pub(super) type FundingItem = (String, String, i64, String);

pub(super) async fn funding_custody(clients: &SeamClients<'_>) -> TestResult<Vec<FundingItem>> {
    let mut db = sqlx::PgConnection::connect(clients.url).await?;
    let rows = sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "{CARRIED_ITEMS}
         SELECT i.item_instance_id::text, i.definition_production_key, i.quantity::bigint,
                concat_ws('|',i.definition_revision_ref,i.state_revision,c.parent,c.ordinal,c.path)
         FROM carried c JOIN game_item_instances i ON i.item_instance_id=c.item
         WHERE i.lifecycle=1 ORDER BY i.item_instance_id LIMIT 257"
    )))
    .bind(clients.characters[0].as_slice())
    .fetch_all(&mut db)
    .await?;
    Ok(rows)
}

fn check_funding_custody(before: &[FundingItem], after: &[FundingItem]) -> TestResult {
    let (retained, added): (Vec<_>, Vec<_>) = after
        .iter()
        .partition(|(id, ..)| before.iter().any(|(existing, ..)| existing == id));
    if after.len() > 256
        || !retained.into_iter().eq(before.iter())
        || added.len() != 10
        || added
            .iter()
            .any(|(_, key, quantity, _)| key != "oteryn:item.tibia.i3043" || *quantity != 100)
    {
        return Err("W12 fixture changed custody beyond the ten crystal stacks".into());
    }
    Ok(())
}

pub(super) async fn assert_saved_position(
    clients: &SeamClients<'_>,
    expected: TilePos,
) -> TestResult {
    let mut db = sqlx::PgConnection::connect(clients.url).await?;
    let (x, y, floor): (i32, i32, i16) = sqlx::query_as(
        "SELECT tile_x, tile_y, tile_floor FROM game_character_last_positions
         WHERE character_id=encode($1,'hex')::uuid AND world_id=encode($2,'hex')::uuid",
    )
    .bind(clients.characters[0].as_slice())
    .bind(clients.world.as_slice())
    .fetch_one(&mut db)
    .await?;
    if (x, y, floor)
        != (
            expected.x.into(),
            expected.y.into(),
            -i16::from(expected.floor),
        )
    {
        return Err(
            format!("W12 saved position ({x}, {y}, {floor}) differs from {expected:?}").into(),
        );
    }
    Ok(())
}

pub(super) fn check_staged_position(client: &DevClientSession, funded: bool) -> TestResult {
    let expected = if funded { FULL_STAGE } else { CLIENT_STAGE };
    let actual = tile(client.world_spatial().actor_position)?;
    if actual != expected {
        return Err(format!("W12 expected placement {expected:?}, landed at {actual:?}").into());
    }
    Ok(())
}

fn check_funding_inventory(before: &CharacterInventory, after: &CharacterInventory) -> TestResult {
    let (retained, added): (Vec<_>, Vec<_>) = after.entries.iter().copied().partition(|item| {
        before
            .entries
            .iter()
            .any(|existing| existing.handle == item.handle)
    });
    if after.main_backpack != before.main_backpack
        || after.equipment != before.equipment
        || retained != before.entries
        || added.len() != 10
        || added
            .iter()
            .any(|item| item.appearance_id != 3043 || item.count.get() != 100)
        || added
            .iter()
            .map(|item| item.handle)
            .collect::<BTreeSet<_>>()
            .len()
            != added.len()
    {
        return Err(
            "W12 fixture did not grant exactly ten new 100-crystal stacks with no other changes"
                .into(),
        );
    }
    Ok(())
}

fn take_inventory_frame(client: &mut CheckedClient) -> TestResult<Option<CharacterInventory>> {
    reject_duplicate_replies(client)?;
    let mut observed = None;
    for event in client.take_events() {
        match event {
            SessionEvent::Inventory(delta) => {
                if delta.base_revision.checked_add(1) != Some(delta.new_revision)
                    || observed.replace(delta.value).is_some()
                {
                    return Err("W12 duplicate or nonconsecutive inventory frame".into());
                }
            }
            event => drain_events(client, [event], false)?,
        }
    }
    Ok(observed)
}

pub(super) async fn observe_inventory_change(
    client: &mut CheckedClient,
) -> TestResult<CharacterInventory> {
    let inventory = tokio::time::timeout(Duration::from_secs(5), async {
        loop {
            if let Some(frame) = take_inventory_frame(client)? {
                return TestResult::Ok(frame);
            }
            client.service_liveness(Duration::from_millis(100)).await?;
        }
    })
    .await
    .map_err(|_| "W12 missing committed inventory publication")??;
    if client.capacity_change_pending() {
        tokio::time::timeout(Duration::from_secs(20), async {
            while client.capacity_change_pending() {
                client.service_liveness(Duration::from_millis(100)).await?;
                check_events(client)?;
            }
            TestResult::Ok(())
        })
        .await
        .map_err(|_| "W12 missing committed capacity publication")??;
    }
    Ok(inventory)
}

fn reject_duplicate_replies(client: &mut DevClientSession) -> TestResult {
    let duplicates = client.take_duplicate_outcomes();
    if !duplicates.is_empty() {
        return Err(format!("W12 late or duplicate command replies: {duplicates:?}").into());
    }
    Ok(())
}

pub(super) fn check_events(client: &mut CheckedClient) -> TestResult {
    reject_duplicate_replies(client)?;
    let events = client.take_events();
    drain_events(client, events, false)
}

fn drain_events(
    client: &mut CheckedClient,
    events: impl IntoIterator<Item = SessionEvent>,
    discovered: bool,
) -> TestResult {
    use oteryn_protocol_oteryn::tutorial_notices::TutorialNotice;
    let mut notice = None;
    for event in events {
        match event {
            SessionEvent::TutorialNotice(delta) if matches!(&delta.value, TutorialNotice::StatusText(text) if text == DISCOVERY_NOTICE) => {
                if !discovered || notice.replace(delta).is_some() {
                    return Err("W12 unexpected or duplicate discovery notice".into());
                }
            }
            SessionEvent::InventoryCapacity(delta) => {
                if let Some(expected) = client.admission_sequence.take()
                    && delta.server_sequence != expected
                {
                    return Err(format!(
                        "W12 first capacity frame came at server sequence {}, expected {expected}",
                        delta.server_sequence
                    )
                    .into());
                }
                client
                    .capacity
                    .observe_capacity(delta.value, &mut client.expected_change)?;
            }
            SessionEvent::Inventory(_)
            | SessionEvent::ContainerViews(_)
            | SessionEvent::OpenContainer(_)
            | SessionEvent::AchievementEarned(_) => {
                return Err(format!("W12 unexpected collateral frame: {event:?}").into());
            }
            _ => {}
        }
    }
    if discovered && notice.is_none() {
        return Err("W12 completion did not send its discovery notice".into());
    }
    Ok(())
}

pub(super) fn check_closed_session_events(client: &mut CheckedClient) -> TestResult {
    check_events(client)?;
    if client.capacity_change_pending() {
        return Err("W12 logout left an unobserved capacity change".into());
    }
    Ok(())
}

type Reply = oteryn_dev_client::client_runtime::server_mechanic::ServerMechanicResponse;

fn capture_reply(
    client: &mut DevClientSession,
    root: &Path,
    file: &str,
    reply: &Reply,
) -> TestResult {
    let frame = client
        .session_mut()
        .take_command_capture()
        .ok_or("W12 missing command frame")?;
    let envelope = oteryn_protocol_oteryn::decode_wire_envelope(&frame)?;
    let result = oteryn_protocol_oteryn::decode_command_result(envelope.payload())?;
    if envelope.server_sequence() != reply.server_sequence || result.command_id != reply.command_id
    {
        return Err("W12 command frame does not match the asserted reply".into());
    }
    evidence(&format!(
        "W12_CAPTURE file={file} session={} connection_generation={} command_id={} server_sequence={}",
        uuid_text(client.join_snapshot().game_session_id.as_bytes()),
        envelope.connection_generation(),
        reply.command_id,
        reply.server_sequence,
    ));
    capture(root, file, &frame)
}

pub(super) fn log_command_send(client: &mut DevClientSession, command_type: u32) {
    let session = client.join_snapshot().game_session_id;
    let command_id = client.session_mut().next_command_id();
    let previous_sequence = client.session_mut().last_server_sequence();
    evidence(&format!(
        "W12_CLIENT_SEND session={session:?} command_id={command_id} command_type={command_type} previous_sequence={previous_sequence}"
    ));
}

async fn exchange(
    client: &mut DevClientSession,
    operation: u8,
) -> TestResult<(wire::MapResult, Reply)> {
    let (kind, payload) = wire::request(operation, 0).map_err(|_| "map request encoder")?;
    log_command_send(client, kind);
    let reply = client
        .session_mut()
        .gated_command(wire::CAPABILITY_CYCLOPEDIA_MAP_V1, kind, &payload)
        .await?;
    if reply.status != CommandStatus::Accepted {
        return Err(format!("map operation {operation} status={:?}", reply.status).into());
    }
    let state = wire::decode_result(&reply.payload)
        .map_err(|_| format!("operation {operation} result malformed"))?;
    Ok((state, reply))
}

pub(super) fn exploration_tiles(
    world: &BundleWorld,
    origin: TilePos,
    subarea: u32,
) -> TestResult<BTreeSet<TilePos>> {
    use crate::domain::cyclopedia::{BasicArea, Point};
    let sampling = BasicArea::embedded().ok_or("W12 discovery sampling unavailable")?;
    let point = |at: TilePos| Point {
        x: at.x.into(),
        y: at.y.into(),
        floor: at.floor.into(),
    };
    // Cover the eligible terrain. The selected private points and their seed are
    // available only through the game; neither is read by qualification.
    let tiles = world
        .base()
        .subareas
        .runs
        .iter()
        .filter(|run| run.subarea == subarea)
        .flat_map(|run| {
            (run.begin..run.end).map(|x| TilePos {
                x,
                y: run.y,
                floor: run.floor,
            })
        })
        .filter(|at| {
            !point(*at).in_window(point(origin))
                && !world.facts().doors().at(*at)
                && world
                    .base()
                    .tile(at.x, at.y, at.floor)
                    .is_some_and(|tile| tile.walkable())
                && world.enterable(*at)
        })
        .take(sampling.pool_limit)
        .collect::<BTreeSet<_>>();
    if tiles.len() < sampling.generated_count {
        return Err(format!(
            "W12 exploration terrain has only {} eligible tiles",
            tiles.len()
        )
        .into());
    }
    if let Some(unreachable) = tiles.iter().find(|&&target| {
        route_avoiding(
            world,
            origin,
            |at| at == target,
            |at| {
                world
                    .base()
                    .subareas
                    .resolve(at.x, at.y, at.floor)
                    .is_some_and(|(_, id)| id == subarea)
            },
        )
        .is_none()
    }) {
        return Err(
            format!("W12 placement has an unreachable POI candidate: {unreachable:?}").into(),
        );
    }
    Ok(tiles)
}

fn occupant(
    client: &DevClientSession,
    at: TilePos,
) -> Option<oteryn_dev_client::WorldSpatialEntity> {
    use oteryn_dev_client::EntityKind;
    let entities = client.world_entities()?;
    let observed = entities.iter().find(|entity| {
        &entity.entity.identity != entities.own_identity()
            && matches!(
                entity.kind,
                EntityKind::Creature | EntityKind::Npc | EntityKind::Player
            )
            && tile(entity.position).ok() == Some(at)
    })?;
    if observed.kind == EntityKind::Player {
        return Some(*observed);
    }
    let name = observed.display_name.as_ref()?.as_str().ok()?;
    harness_support::exact_visible_actor(entities.iter(), observed.entity, name)
        .ok()
        .copied()
}

pub(super) async fn explore(
    client: &mut CheckedClient,
    world: &BundleWorld,
    subarea: u32,
    completion_percent: u8,
    mut pending: BTreeSet<TilePos>,
    mut observed: wire::MapResult,
    capture_root: Option<&Path>,
) -> TestResult<wire::MapResult> {
    use crate::domain::cyclopedia::Point;
    let point = |at: TilePos| Point {
        x: at.x.into(),
        y: at.y.into(),
        floor: at.floor.into(),
    };
    let mut known = BTreeSet::new();
    for _ in 0..512 {
        let from = tile(client.world_spatial().actor_position)?;
        for &(x, y, floor) in &observed.visible {
            let at = TilePos {
                x,
                y,
                floor: -floor,
            };
            if !pending.contains(&at) && !known.contains(&at) {
                return Err(
                    format!("W12 revealed a point outside its terrain coverage: {at:?}").into(),
                );
            }
            known.insert(at);
        }
        pending.retain(|at| !point(*at).in_window(point(from)));
        let path = route_avoiding(
            world,
            from,
            |at| {
                if known.is_empty() {
                    pending.iter().any(|candidate| point(*candidate).in_window(point(at)))
                } else {
                    known.contains(&at)
                }
            },
            |at| world.base().subareas.resolve(at.x, at.y, at.floor)
                .is_some_and(|(_, id)| id == subarea)
                && (known.contains(&at) || occupant(client, at).is_none()),
        ).ok_or_else(|| format!(
            "W12 has no route to a revealed point or uncovered viewport from {from:?}: known={known:?} uncovered={}",
            pending.len()
        ))?;
        let direction = *path
            .first()
            .ok_or("W12 exploration planned an empty step")?;
        let expected =
            destination(world, from, direction).ok_or("W12 planned landing disappeared")?;
        let command = client.session_mut().next_command_id();
        let sequence = client.session_mut().last_server_sequence();
        log_command_send(
            client,
            oteryn_protocol_oteryn::world_spatial::COMMAND_TYPE_WORLD_ACTOR_STEP_INTENT,
        );
        let stepped = client.session_mut().step(direction).await.map_err(|error| {
            format!("W12 STEP command={command} previous_sequence={sequence} from={from:?} direction={direction:?} planned={expected:?} found={}: {error}", observed.found)
        })?;
        if stepped.disposition == StepDisposition::Blocked {
            let stationary = tile(client.world_spatial().actor_position)? == from;
            let binding = harness_support::route_occupant(
                stationary,
                occupant(client, expected).map(|entity| entity.entity),
            );
            return Err(format!("W12 movement blocked {from:?} -> {expected:?} occupant={binding:?} frame={stepped:?}").into());
        }
        let landed = tile(client.world_spatial().actor_position)?;
        if stepped.status != CommandStatus::Accepted
            || stepped.disposition != StepDisposition::Moved
            || stepped.step_wait_ms == 0
            || stepped.world_spatial_delta.is_none()
            || landed != expected
        {
            return Err(format!(
                "W12 movement {from:?} -> {expected:?} landed {landed:?}: {stepped:?}"
            )
            .into());
        }
        verdict::Harness::global().progress("w12-exploration-step");
        let command = client.session_mut().next_command_id();
        let sequence = client.session_mut().last_server_sequence();
        let (next, reply) = exchange(client, 0).await.map_err(|error| {
            format!("W12 QUERY command={command} previous_sequence={sequence} at={landed:?} prior_found={}: {error}", observed.found)
        })?;
        // STEP and QUERY have applied these deltas to the session view. Consume the
        // event queue so a long survey cannot exhaust the session's envelope budget.
        let expected_found = observed.found + u8::from(known.remove(&landed));
        if next.code != 0
            || next.found != expected_found
            || (next.found > observed.found && next.revision <= observed.revision)
            || next.discovered != (next.found == 7)
        {
            return Err(format!(
                "W12 invalid movement discovery at {landed:?} expected_found={expected_found}: {observed:?} -> {next:?}"
            ).into());
        }
        reject_duplicate_replies(client)?;
        let events = client.take_events();
        drain_events(client, events, next.discovered)?;
        if let Some(root) = capture_root
            && next.found == 6
            && observed.found == 5
        {
            capture_reply(client, root, "w12-progress.bin", &reply)?;
            capture(
                root,
                "w12-progress.txt",
                describe("progress", &next).as_bytes(),
            )?;
        }
        if next.discovered {
            if observed.found != 6
                || next.area_percent != completion_percent
                || !next.visible.is_empty()
            {
                return Err(format!(
                    "W12 incomplete completion evidence: {observed:?} -> {next:?}"
                )
                .into());
            }
            if let Some(root) = capture_root {
                capture_reply(client, root, "w12-complete.bin", &reply)?;
                let notice = client
                    .session_mut()
                    .take_tutorial_notice_capture()
                    .ok_or("W12 missing raw completion notice")?;
                capture(root, "w12-notice.bin", &notice)?;
            }
            tokio::time::sleep(Duration::from_millis(stepped.step_wait_ms.into())).await;
            return Ok(next);
        }
        observed = next;
        tokio::time::sleep(Duration::from_millis(stepped.step_wait_ms.into())).await;
    }
    Err(format!("W12 exhausted its 512-step exploration budget: {observed:?}").into())
}

fn describe(prefix: &str, result: &wire::MapResult) -> String {
    format!(
        "{prefix}_code={}\n{prefix}_revision={}\n{prefix}_discovered={}\n{prefix}_found={}\n{prefix}_percent={}\n{prefix}_pool={}\n{prefix}_epoch={}\n{prefix}_improved={}\n{prefix}_visible={:?}\n",
        result.code,
        result.revision,
        result.discovered,
        result.found,
        result.area_percent,
        result.pool,
        result.epoch,
        result.improved,
        result.visible
    )
}

async fn private_exploration(
    db: &mut sqlx::PgConnection,
    clients: &SeamClients<'_>,
    subarea: u32,
) -> TestResult<Option<serde_json::Value>> {
    Ok(sqlx::query_scalar(
        "SELECT progress -> 'subareas' -> $2::text
         FROM game_character_cyclopedia WHERE character_id = encode($1,'hex')::uuid",
    )
    .bind(clients.characters[0].as_slice())
    .bind(subarea.to_string())
    .fetch_optional(db)
    .await?
    .flatten())
}

const CARDINAL_STEPS: [StepDirection; 4] = [
    StepDirection::North,
    StepDirection::East,
    StepDirection::South,
    StepDirection::West,
];

async fn observed_step(
    client: &mut CheckedClient,
    direction: StepDirection,
    expected: TilePos,
) -> TestResult<u32> {
    log_command_send(
        client,
        oteryn_protocol_oteryn::world_spatial::COMMAND_TYPE_WORLD_ACTOR_STEP_INTENT,
    );
    let step = client.session_mut().step(direction).await?;
    if step.status != CommandStatus::Accepted
        || step.disposition != StepDisposition::Moved
        || !step
            .world_spatial_delta
            .as_ref()
            .is_some_and(|delta| tile(delta.value.actor_position).ok() == Some(expected))
        || step.step_wait_ms == 0
    {
        return Err(format!(
            "W12 step expected {expected:?}, observed {step:?}, occupant={:?}",
            occupant(client, expected)
        )
        .into());
    }
    check_events(client)?;
    tokio::time::sleep(Duration::from_millis(step.step_wait_ms.into())).await;
    Ok(step.step_wait_ms)
}

async fn activate_without_query(
    client: &mut CheckedClient,
    clients: &SeamClients<'_>,
    world: &BundleWorld,
    origin: TilePos,
    subarea: u32,
) -> TestResult<(StepDirection, TilePos, u32)> {
    let mut db = sqlx::PgConnection::connect(clients.url).await?;
    if private_exploration(&mut db, clients, subarea)
        .await?
        .is_some()
    {
        return Err("W12 automatic activation requires a pristine subarea before movement".into());
    }
    let (direction, landing) = CARDINAL_STEPS
        .into_iter()
        .find_map(|direction| {
            let landing = destination(world, origin, direction)?;
            (world
                .base()
                .subareas
                .resolve(landing.x, landing.y, landing.floor)
                .is_some_and(|(_, id)| id == subarea)
                && CARDINAL_STEPS
                    .into_iter()
                    .any(|back| destination(world, landing, back) == Some(origin)))
            .then_some((direction, landing))
        })
        .ok_or("W12 no reversible first movement in the pristine subarea")?;
    let wait = observed_step(client, direction, landing).await?;
    let stored = private_exploration(&mut db, clients, subarea)
        .await?
        .ok_or("W12 first movement failed to activate the subarea before any map command")?;
    if stored["discovered"] != false
        || stored["exploration"]["found"] != 0
        || stored["exploration"]["points"].as_array().map(Vec::len) != Some(7)
    {
        return Err(format!("W12 unexpected movement-only activation: {stored}").into());
    }
    evidence(&format!(
        "W12_AUTO_ACTIVATION subarea={subarea} landing={landing:?} points=7 map_commands=0"
    ));
    Ok((direction, landing, wait))
}

async fn capture_atlas(client: &mut CheckedClient, root: &Path, file: &str) -> TestResult {
    let geometry = wire::geometry::encode_request(wire::geometry::Request {
        area: 0,
        floor: wire::geometry::AREA_LIST,
        after: 0,
    })
    .map_err(|error| format!("W12 atlas open request: {error:?}"))?;
    log_command_send(client, wire::COMMAND_TYPE_CYCLOPEDIA_QUERY);
    let atlas = client
        .session_mut()
        .gated_command(
            wire::CAPABILITY_CYCLOPEDIA_MAP_V1,
            wire::COMMAND_TYPE_CYCLOPEDIA_QUERY,
            &geometry,
        )
        .await?;
    if atlas.status != CommandStatus::Accepted
        || !matches!(wire::geometry::decode_reply(&atlas.payload), Ok(wire::geometry::Reply::Areas(page)) if !page.areas.is_empty())
    {
        return Err(format!("W12 atlas open did not publish its area list: {atlas:?}").into());
    }
    capture_reply(client, root, file, &atlas)?;
    check_events(client)
}

async fn earned_speed_capture(
    clients: &SeamClients<'_>,
    world: &BundleWorld,
    root: &Path,
) -> TestResult<((String, u64), (String, u64))> {
    let dedicated = stage_named_character(
        clients,
        world,
        "Cyclopedia Runner",
        FULL_STAGE,
        (305, 306),
        false,
    )
    .await?;
    let scope = dedicated.clients(clients);
    let mut client = CheckedClient::admit(&scope, 0xfe).await?;
    if tile(client.world_spatial().actor_position)? != FULL_STAGE {
        return Err("W12 speed fixture admitted at the wrong tile".into());
    }
    client.session_mut().enable_command_capture();
    let (direction, landing, baseline) =
        activate_without_query(&mut client, &scope, world, FULL_STAGE, 306).await?;
    let (initial, _) = exchange(&mut client, 0).await?;
    if initial.code != 0 || initial.discovered || initial.found != 0 || initial.area_percent != 0 {
        return Err(format!("W12 speed exploration is not pristine: {initial:?}").into());
    }
    let terrain = exploration_tiles(world, landing, 306)?;
    explore(&mut client, world, 306, 100, terrain, initial, None).await?;
    let from = tile(client.world_spatial().actor_position)?;
    let path = route_avoiding(
        world,
        from,
        |at| at == FULL_STAGE,
        |at| world.base().subareas.resolve(at.x, at.y, at.floor) == Some((305, 306)),
    )
    .ok_or("W12 no return to the exact speed probe")?;
    let mut at = from;
    for step in path {
        at = destination(world, at, step).ok_or("W12 speed probe path has no landing")?;
        observed_step(&mut client, step, at).await?;
    }
    let earned_wait = observed_step(&mut client, direction, landing).await?;
    if earned_wait >= baseline {
        return Err(format!(
            "W12 completed area movement did not speed up: {baseline}->{earned_wait}"
        )
        .into());
    }
    capture_atlas(&mut client, root, "w12-earned-atlas.bin").await?;
    let (completed, reply) = exchange(&mut client, 0).await?;
    if completed.code != 0
        || !completed.discovered
        || completed.found != 7
        || completed.area_percent != 100
        || !completed.visible.is_empty()
    {
        return Err(format!("W12 speed completion not confirmed: {completed:?}").into());
    }
    capture_reply(&mut client, root, "w12-earned-map.bin", &reply)?;
    let kind = wire::COMMAND_TYPE_CYCLOPEDIA_SPEED_QUERY;
    log_command_send(&mut client, kind);
    let speed = client
        .session_mut()
        .gated_command(wire::CAPABILITY_CYCLOPEDIA_MAP_V1, kind, &[])
        .await?;
    if speed.status != CommandStatus::Accepted || speed.payload != 100u16.to_le_bytes() {
        return Err(format!("W12 expected exact +100 earned speed: {speed:?}").into());
    }
    capture_reply(&mut client, root, "w12-earned-speed.bin", &speed)?;
    let session = uuid_text(client.join_snapshot().game_session_id.as_bytes());
    evidence(&format!(
        "W12_EARNED_SPEED session={session} earned=100 baseline_ms={baseline} completed_ms={earned_wait} command_id={} server_sequence={}",
        speed.command_id, speed.server_sequence
    ));
    // The paced probe is inside the no-logout zone. Use the same authored exit as W12.full.
    let approach = TilePos {
        x: 33707,
        y: 31183,
        floor: -7,
    };
    let exit = TilePos {
        x: 33799,
        y: 31356,
        floor: -7,
    };
    let path = route_avoiding(
        world,
        landing,
        |at| at == approach,
        |at| world.base().subareas.resolve(at.x, at.y, at.floor) == Some((305, 306)),
    )
    .ok_or("W12 no route to speed-fixture logout exit")?;
    at = landing;
    for direction in path {
        at = destination(world, at, direction)
            .ok_or("W12 speed-fixture exit step has no landing")?;
        observed_step(&mut client, direction, at).await?;
    }
    if destination(world, approach, StepDirection::West) != Some(exit) {
        return Err("W12 speed-fixture authored exit mismatch".into());
    }
    observed_step(&mut client, StepDirection::West, exit).await?;
    let ground = world
        .base()
        .ground_speed(landing.x, landing.y, landing.floor);
    super::full_row_w12::assert_outside_pace(&mut client, world, exit, ground, baseline).await?;
    log_command_send(
        &mut client,
        oteryn_protocol_oteryn::logout::COMMAND_TYPE_LOGOUT_INTENT,
    );
    harness_support::asserted_logout(&mut client, scope.url).await?;
    check_closed_session_events(&mut client)?;
    drop(client);

    let mut fresh = CheckedClient::admit(&scope, 0xff).await?;
    assert_saved_position(&scope, exit).await?;
    let fresh_session = uuid_text(fresh.join_snapshot().game_session_id.as_bytes());
    if fresh_session == session || tile(fresh.world_spatial().actor_position)? != exit {
        return Err(
            "W12 earned speed relog did not restore the exact exit tile on a new session".into(),
        );
    }
    super::full_row_w12::assert_outside_pace(&mut fresh, world, exit, ground, baseline).await?;
    fresh.session_mut().enable_command_capture();
    log_command_send(&mut fresh, kind);
    let restored = fresh
        .session_mut()
        .gated_command(wire::CAPABILITY_CYCLOPEDIA_MAP_V1, kind, &[])
        .await?;
    if restored.status != CommandStatus::Accepted || restored.payload != 100u16.to_le_bytes() {
        return Err(format!("W12 earned speed lost after relog: {restored:?}").into());
    }
    let mut db = sqlx::PgConnection::connect(scope.url).await?;
    let saved = private_exploration(&mut db, &scope, 306).await?;
    if saved.as_ref().is_none_or(|saved| {
        saved["discovered"] != true
            || !saved
                .get("exploration")
                .is_some_and(serde_json::Value::is_null)
    }) {
        return Err(format!("W12 earned discovery missing after relog: {saved:?}").into());
    }
    capture_reply(&mut fresh, root, "w12-earned-relog-speed.bin", &restored)?;
    super::full_row_w12::assert_outside_pace(&mut fresh, world, exit, ground, baseline).await?;
    log_command_send(
        &mut fresh,
        oteryn_protocol_oteryn::logout::COMMAND_TYPE_LOGOUT_INTENT,
    );
    harness_support::asserted_logout(&mut fresh, scope.url).await?;
    check_closed_session_events(&mut fresh)?;
    Ok((
        (session, speed.server_sequence),
        (fresh_session, restored.server_sequence),
    ))
}

async fn journey(clients: &SeamClients<'_>) -> TestResult<String> {
    let root = std::path::PathBuf::from(
        std::env::var_os("E2E_ALL_CAPTURE_DIR").ok_or("missing capture directory")?,
    )
    .join("w12");
    std::fs::create_dir(&root)?;
    let world = load_world(
        std::fs::read(required("NODE_BOOT_WORLD_BUNDLE")?)?,
        &serde_json::from_slice(&std::fs::read(required("NODE_BOOT_WORLD_PIN")?)?)?,
        WorldId::decode(&clients.world)?,
        ChannelId::decode(&clients.channel)?,
    )?;
    let parent_clients = clients;
    let dedicated = staged_character(parent_clients, world, false).await?;
    let clients = &dedicated.clients(parent_clients);
    let mut client = CheckedClient::admit(clients, 0xfc).await?;
    check_staged_position(&client, false)?;
    client.session_mut().enable_command_capture();
    let origin = tile(client.world_spatial().actor_position)?;
    let (region, subarea) = world
        .base()
        .subareas
        .resolve(origin.x, origin.y, origin.floor)
        .ok_or("W12 origin has no admitted subarea")?;
    let region_size = world
        .base()
        .subareas
        .areas
        .iter()
        .filter(|area| area.parent == Some(region))
        .count();
    let completion_percent = u8::try_from(
        100usize
            .checked_div(region_size)
            .ok_or("W12 empty region")?,
    )?;
    let (_, landing, _) =
        activate_without_query(&mut client, clients, world, origin, subarea).await?;
    let terrain = exploration_tiles(world, landing, subarea)?;
    let (query, initial_reply) = exchange(&mut client, 0).await?;
    if query.code != 0 || query.found != 0 || query.discovered || query.area_percent != 0 {
        return Err(format!("W12 expected a new exploration: {query:?}").into());
    }
    capture_reply(&mut client, &root, "w12-query.bin", &initial_reply)?;
    capture_atlas(&mut client, &root, "w12-atlas-open.bin").await?;
    let complete = explore(
        &mut client,
        world,
        subarea,
        completion_percent,
        terrain,
        query.clone(),
        Some(&root),
    )
    .await?;
    let (find, find_reply) = exchange(&mut client, 3).await?;
    if find != complete {
        return Err(format!(
            "stationary FIND changed completed exploration: {complete:?} -> {find:?}"
        )
        .into());
    }
    capture_reply(&mut client, &root, "w12-find.bin", &find_reply)?;
    let (start, start_reply) = exchange(&mut client, 1).await?;
    let mut expected_refusal = complete.clone();
    expected_refusal.code = 3;
    if start != expected_refusal {
        return Err(format!("legacy START did not refuse a completed area: {start:?}").into());
    }
    evidence(&format!(
        "W12_REFUSAL operation=START code={} command_id={} server_sequence={}",
        start.code, start_reply.command_id, start_reply.server_sequence
    ));
    capture_reply(&mut client, &root, "w12-start.bin", &start_reply)?;
    log_command_send(&mut client, wire::COMMAND_TYPE_CYCLOPEDIA_INTENT);
    let refused = client
        .session_mut()
        .gated_command(
            wire::CAPABILITY_CYCLOPEDIA_MAP_V1,
            wire::COMMAND_TYPE_CYCLOPEDIA_INTENT,
            &[1, 2, 0, 0, 0, 0, 0, 0, 0],
        )
        .await?;
    if refused.status != CommandStatus::Rejected || !refused.payload.is_empty() {
        return Err(format!("malformed intent was not refused: {refused:?}").into());
    }
    evidence(&format!(
        "W12_REFUSAL operation=malformed command_id={} server_sequence={} status={:?}",
        refused.command_id, refused.server_sequence, refused.status
    ));
    capture_reply(&mut client, &root, "w12-refused.bin", &refused)?;
    let (retained, _) = exchange(&mut client, 0).await?;
    if retained != complete {
        return Err(format!("W12 refusal changed discovery: {complete:?} -> {retained:?}").into());
    }
    let session = client.join_snapshot().game_session_id;
    let saved_position = tile(client.world_spatial().actor_position)?;
    log_command_send(
        &mut client,
        oteryn_protocol_oteryn::logout::COMMAND_TYPE_LOGOUT_INTENT,
    );
    harness_support::asserted_logout(&mut client, clients.url).await?;
    check_closed_session_events(&mut client)?;
    drop(client);
    let mut fresh = CheckedClient::admit(clients, 0xfd).await?;
    fresh.session_mut().enable_command_capture();
    let fresh_session = fresh.join_snapshot().game_session_id;
    let landed = tile(fresh.world_spatial().actor_position)?;
    if fresh_session == session
        || landed != saved_position
        || world
            .base()
            .subareas
            .resolve(landed.x, landed.y, landed.floor)
            .is_none_or(|(_, id)| id != subarea)
    {
        return Err(
            format!("W12 re-admission did not restore the test subarea: {landed:?}").into(),
        );
    }
    assert_saved_position(clients, saved_position).await?;
    capture_atlas(&mut fresh, &root, "w12-relog-atlas.bin").await?;
    let (after, after_reply) = exchange(&mut fresh, 0).await?;
    let mut expected_after = complete.clone();
    expected_after.revision = after.revision;
    if after != expected_after || after.revision < complete.revision {
        return Err(
            format!("W12 discovery changed across relog: {complete:?} -> {after:?}").into(),
        );
    }
    let mut db = sqlx::PgConnection::connect(clients.url).await?;
    let durable = private_exploration(&mut db, clients, subarea)
        .await?
        .ok_or("W12 completed discovery missing after relog")?;
    if durable["discovered"] != true
        || !durable
            .get("exploration")
            .is_some_and(serde_json::Value::is_null)
    {
        return Err(format!("W12 relog durable discovery mismatch: {durable}").into());
    }
    capture_reply(&mut fresh, &root, "w12-relog.bin", &after_reply)?;
    let kind = wire::COMMAND_TYPE_CYCLOPEDIA_SPEED_QUERY;
    log_command_send(&mut fresh, kind);
    let speed = fresh
        .session_mut()
        .gated_command(wire::CAPABILITY_CYCLOPEDIA_MAP_V1, kind, &[])
        .await?;
    if after.area_percent != 3 || speed.status != CommandStatus::Accepted || speed.payload != [0, 0]
    {
        return Err(format!(
            "W12 expected zero earned speed at 3% after relog: {after:?}; {speed:?}"
        )
        .into());
    }
    capture_reply(&mut fresh, &root, "w12-relog-speed.bin", &speed)?;

    log_command_send(
        &mut fresh,
        oteryn_protocol_oteryn::logout::COMMAND_TYPE_LOGOUT_INTENT,
    );
    harness_support::asserted_logout(&mut fresh, clients.url).await?;
    check_closed_session_events(&mut fresh)?;
    let (
        (earned_session, earned_speed_sequence),
        (earned_relog_session, earned_relog_speed_sequence),
    ) = earned_speed_capture(parent_clients, world, &root).await?;
    let expected = format!(
        "{}{}{}{}{}{}",
        describe("query", &query),
        std::fs::read_to_string(root.join("w12-progress.txt"))?,
        describe("complete", &complete),
        describe("find", &find),
        describe("start", &start),
        describe("relog", &after),
    );
    use sha2::{Digest, Sha256};
    let mut digest = Sha256::new();
    for name in [
        "w12-query.bin",
        "w12-atlas-open.bin",
        "w12-progress.bin",
        "w12-complete.bin",
        "w12-relog-atlas.bin",
        "w12-relog.bin",
        "w12-relog-speed.bin",
        "w12-earned-atlas.bin",
        "w12-earned-map.bin",
        "w12-earned-speed.bin",
        "w12-earned-relog-speed.bin",
        "w12-find.bin",
        "w12-start.bin",
        "w12-refused.bin",
        "w12-notice.bin",
    ] {
        let bytes = std::fs::read(root.join(name))?;
        digest.update((bytes.len() as u64).to_le_bytes());
        digest.update(&bytes);
    }
    digest.update(expected.as_bytes());
    let proof: String = digest
        .finalize()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    let session = uuid_text(session.as_bytes());
    let fresh_session = uuid_text(fresh_session.as_bytes());
    let binding = format!(
        "session={session} sequence={} relog_session={fresh_session} relog_sequence={} relog_speed_sequence={} earned_session={earned_session} earned_speed_sequence={earned_speed_sequence} earned_relog_session={earned_relog_session} earned_relog_speed_sequence={earned_relog_speed_sequence} sha256={proof}",
        refused.server_sequence, after_reply.server_sequence, speed.server_sequence
    );
    capture(
        &root,
        "w12-expected.txt",
        format!("binding={binding}\n{expected}").as_bytes(),
    )?;
    Ok(binding)
}

pub(super) async fn run_packet(clients: &SeamClients<'_>) {
    match verdict::indexed_timeout(Duration::from_secs(540), verdict::observe(journey(clients)))
        .await
    {
        Ok(Ok(observed)) => evidence(&format!(
            "e2e_capture scenario=W12.client status=CAPTURED {observed}"
        )),
        Ok(Err(error)) => evidence(&format!(
            "e2e_all scenario=W12.client status=FAIL evidence={error}"
        )),
        Err(_) => evidence("e2e_all scenario=W12.client status=FAIL evidence=timeout"),
    }
}
