//! Live Wheel persistence and Battle Instinct threshold for the native client replay.

use super::client_row_e02::{backpack_coins, coin_refs};
use super::full_row_c11::{
    admitted_vocation, talk, talk_with_receipt, wheel_command, wheel_command_with_receipt,
};
use super::*;
use oteryn_dev_client::DevClientSession;
use oteryn_protocol_oteryn::{battle_instinct_status as wire, wheel};
use sha2::{Digest, Sha256};
use std::collections::BTreeSet;
use std::io::Write;

pub(super) async fn run_packet(clients: &SeamClients<'_>) {
    if let Err(error) = verdict::observe(capture(clients)).await {
        evidence(&format!(
            "SEAM_EVIDENCE e2e_all scenario=C11.client status=FAIL evidence={error}"
        ));
    }
}

async fn query(
    client: &mut DevClientSession,
    expected: wire::BattleInstinctStatus,
) -> TestResult<(u64, Vec<u8>)> {
    let (reply, frame) = client
        .session_mut()
        .gated_command_with_frame(
            wire::CAPABILITY_BATTLE_INSTINCT_STATUS_V1,
            wire::COMMAND_TYPE_BATTLE_INSTINCT_STATUS_QUERY,
            &[],
        )
        .await?;
    if reply.status != CommandStatus::Accepted {
        return Err(format!("Battle Instinct query refused: {reply:?}").into());
    }
    require_status(&reply.payload, expected)?;
    Ok((reply.server_sequence, frame))
}

fn require_status(payload: &[u8], expected: wire::BattleInstinctStatus) -> TestResult {
    let observed =
        wire::BattleInstinctStatus::decode(payload).ok_or("invalid Battle Instinct payload")?;
    if observed != expected {
        return Err(format!("Battle Instinct observed {observed:?}, expected {expected:?}").into());
    }
    Ok(())
}

#[cfg(test)]
#[test]
fn c11_threshold_rejects_always_inactive_and_zero_bonus() -> TestResult {
    let inactive = wire::BattleInstinctStatus::default();
    let eligible = wire::BattleInstinctStatus {
        active: true,
        melee: 0,
        shielding: 0,
    };
    let active = wire::BattleInstinctStatus {
        active: true,
        melee: 1,
        shielding: 6,
    };
    let encode =
        |status: wire::BattleInstinctStatus| status.encode().ok_or("invalid C11 test status");
    assert!(require_status(&encode(inactive)?, eligible).is_err());
    assert!(require_status(&encode(eligible)?, active).is_err());
    assert!(require_status(&encode(active)?, eligible).is_err());
    require_status(&encode(eligible)?, eligible)?;
    require_status(&encode(active)?, active)
}

async fn relog(
    client: &mut DevClientSession,
    clients: &SeamClients<'_>,
    label: &str,
    target: TilePos,
    stage: bool,
    max_capacity: u64,
) -> TestResult<(
    harness_support::CapacityAssertions,
    Vec<oteryn_dev_client::SessionEvent>,
)> {
    let from = tile(client.world_spatial().actor_position)?;
    let old = client.join_snapshot().game_session_id;
    harness_support::asserted_logout(client, clients.url).await?;
    if stage {
        stage_position(clients, from, target).await?;
        evidence(&format!(
            "FIXTURE_PLACEMENT row=C11.client placement={label} from={from:?} to={target:?}"
        ));
    }
    let previous_premium = premium_evidence(clients).await?;
    *client = connect_character(clients, 0xcd, 1).await?;
    let mut capacity = harness_support::capacity_baseline(
        client,
        max_capacity,
        stored_carried_weight(&persisted_inventory(clients).await?)?,
        client.last_server_sequence(),
    )?;
    let observed = tile(client.world_spatial().actor_position)?;
    if observed != target {
        return Err(format!(
            "C11 {label} fixture admission expected {target:?}, observed {observed:?}"
        )
        .into());
    }
    if client.join_snapshot().game_session_id == old {
        return Err("C11 Knight relog reused the old session".into());
    }
    // Premium refresh runs asynchronously on admission. Wait for this session's
    // authority evidence before issuing the single purchase or checking Wheel.
    // Allow the normal 1/2/4/8-second refresh backoff to settle on the
    // disposable node's single database holder while servicing the connection.
    tokio::time::timeout(Duration::from_secs(25), async {
        loop {
            let observed = premium_evidence(clients).await?;
            if let Some((revision, 1, 1)) = observed
                && previous_premium.is_none_or(|previous| revision > previous.0)
            {
                evidence(&format!(
                    "C11_PREMIUM session={label} authority_revision={revision} lifecycle_revision=1"
                ));
                return Ok::<_, Box<dyn std::error::Error>>(());
            }
            client.service_liveness(Duration::from_millis(100)).await?;
        }
    })
    .await
    .map_err(|_| {
        format!(
            "C11 Platform Premium evidence did not advance for {label} from {previous_premium:?}"
        )
    })??;
    use oteryn_dev_client::SessionEvent;
    let deadline = tokio::time::Instant::now() + Duration::from_secs(3);
    let mut events = client.take_events();
    loop {
        let mut published = false;
        for event in &events {
            if let SessionEvent::InventoryCapacity(delta) = event {
                capacity.observe_capacity(delta.value, delta.server_sequence, &mut None)?;
                published = true;
            }
        }
        if published {
            return Ok((capacity, events));
        }
        if tokio::time::Instant::now() >= deadline {
            return Err("C11 admission did not publish capacity".into());
        }
        client.service_liveness(Duration::from_millis(20)).await?;
        events.extend(client.take_events());
    }
}

async fn premium_evidence(clients: &SeamClients<'_>) -> TestResult<Option<(i64, i16, i64)>> {
    use sqlx::Connection as _;
    let mut db = sqlx::PgConnection::connect(clients.url).await?;
    let observed = sqlx::query_as(
        "SELECT e.authority_revision::bigint, e.entitlement_state, e.lifecycle_revision::bigint
         FROM game_premium_account_fence f
         JOIN game_premium_evidence e USING (account_id, authority_revision)
         WHERE f.account_id=$1::text::uuid AND f.conflict_authority_revision IS NULL",
    )
    .bind(clients.accounts[1].as_str())
    .fetch_optional(&mut db)
    .await?;
    db.close().await?;
    Ok(observed)
}

// Operates only on the isolated node-boot database after terminal release. Keep all
// digests, vitals and lease fields from the real logout; advance its write order.
async fn stage_position(clients: &SeamClients<'_>, from: TilePos, to: TilePos) -> TestResult {
    use sqlx::Connection as _;
    let mut db = sqlx::PgConnection::connect(clients.url).await?;
    let result = sqlx::query(
        "UPDATE game_character_last_positions AS p
         SET tile_x=$6, tile_y=$7,
             tile_floor=CASE WHEN p.tile_floor=$5::smallint THEN $8::smallint ELSE -($8::smallint) END,
             write_sequence=p.write_sequence+1
         WHERE p.world_id=encode($1,'hex')::uuid
           AND p.character_id=encode($2,'hex')::uuid
           AND p.tile_x=$3 AND p.tile_y=$4 AND p.tile_floor IN ($5::smallint,-($5::smallint))
           AND p.house_key IS NULL
           AND NOT EXISTS (SELECT 1 FROM game_durability_reconnect_sessions s
                           WHERE s.character_id=p.character_id AND s.session_state<>3)",
    )
    .bind(clients.world.as_slice())
    .bind(clients.characters[1].as_slice())
    .bind(i32::from(from.x))
    .bind(i32::from(from.y))
    .bind(i16::from(from.floor))
    .bind(i32::from(to.x))
    .bind(i32::from(to.y))
    .bind(i16::from(to.floor))
    .execute(&mut db)
    .await?;
    db.close().await?;
    if result.rows_affected() != 1 {
        return Err(format!(
            "C11 placement expected one released saved position at {from:?}: matched {}",
            result.rows_affected()
        )
        .into());
    }
    Ok(())
}

const CASTLE_EXIT: TilePos = TilePos {
    x: 32313,
    y: 32180,
    floor: -7,
};
const COMBAT_STAGING: TilePos = TilePos {
    y: 32182,
    ..CASTLE_EXIT
};

async fn combat_route(
    client: &mut DevClientSession,
    world: &BundleWorld,
    throne: TilePos,
    capacity: &mut harness_support::CapacityAssertions,
) -> TestResult {
    use StepDirection::{East, South};

    for dx in -1..=1 {
        for dy in -1..=1 {
            let at = TilePos {
                x: COMBAT_STAGING
                    .x
                    .checked_add_signed(dx)
                    .ok_or("C11 staging x")?,
                y: COMBAT_STAGING
                    .y
                    .checked_add_signed(dy)
                    .ok_or("C11 staging y")?,
                ..COMBAT_STAGING
            };
            if !world.enterable(at)
                || !world.base().tile(at.x, at.y, at.floor).is_some_and(|tile| {
                    tile.walkable() && !tile.protection_zone() && !tile.no_logout()
                })
            {
                return Err(format!("C11 combat staging neighborhood obstructed at {at:?}").into());
            }
        }
    }

    // The throne's stairs descend into a walled PZ vestibule. STEP alone cannot
    // leave it. Open the authored south door and restore its pose after crossing.
    let mut before = throne;
    for (direction, x, y, floor) in [
        (East, 32312, 32173, -6),
        (South, 32312, 32174, -6),
        (South, 32312, 32175, -6),
        (South, 32312, 32176, -6),
        (South, 32312, 32178, -7),
        (East, 32313, 32178, -7),
        (South, 32313, 32179, -7),
        (South, CASTLE_EXIT.x, CASTLE_EXIT.y, CASTLE_EXIT.floor),
        (South, 32313, 32181, -7),
        (
            South,
            COMBAT_STAGING.x,
            COMBAT_STAGING.y,
            COMBAT_STAGING.floor,
        ),
    ] {
        let expected = TilePos { x, y, floor };
        if tile(client.world_spatial().actor_position)? != before {
            return Err(format!("C11 castle route lost its position at {before:?}").into());
        }
        if expected == CASTLE_EXIT {
            toggle_castle_exit(client, capacity, 1632, 1633, 0).await?;
        }
        let reply =
            harness_support::route_step(client, direction, before, expected, "C11 castle exit")
                .await?;
        evidence(&format!(
            "C11_ROUTE command={} server_sequence={} from={before:?} to={expected:?}",
            reply.command_id, reply.result_server_sequence
        ));
        if reply.step_wait_ms != 0 {
            client
                .service_liveness(Duration::from_millis(u64::from(reply.step_wait_ms)))
                .await?;
        }
        require_stable_combat_publications(client, capacity)?;
        if expected.y == 32181 {
            toggle_castle_exit(client, capacity, 1633, 1632, 1).await?;
        }
        before = expected;
    }
    Ok(())
}

async fn toggle_castle_exit(
    client: &mut DevClientSession,
    capacity: &mut harness_support::CapacityAssertions,
    before_appearance: u16,
    after_appearance: u16,
    revision: u64,
) -> TestResult {
    use oteryn_protocol_oteryn::{world_map::MapOrigin, world_object::UseDisposition};

    let position = spatial_basis::current(client)?.position(CASTLE_EXIT);
    let map = client
        .session_mut()
        .world_map_snapshot()
        .ok_or("C11 castle map unavailable")?;
    let door = map
        .tiles
        .iter()
        .find(|tile| tile.position == position)
        .and_then(|tile| {
            tile.items
                .iter()
                .find(|item| item.appearance_id == before_appearance)
        })
        .ok_or("C11 castle exit appearance unavailable")?;
    let MapOrigin::BaseOrdinal {
        ordinal,
        object_revision,
    } = door.origin
    else {
        return Err("C11 castle exit lacks a base placement".into());
    };
    if object_revision != revision {
        return Err(
            format!("C11 castle exit revision {object_revision}, expected {revision}").into(),
        );
    }
    let key = crate::map::view::placement_key(CASTLE_EXIT, ordinal).ok_or("C11 castle exit key")?;
    let mut placement = map.header.bundle_digest.to_vec();
    placement.extend_from_slice(&key.to_be_bytes());
    let reply = client.use_object(&placement, revision).await?;
    if reply.status != CommandStatus::Accepted || reply.disposition != UseDisposition::Committed {
        return Err(format!("C11 castle exit USE at {CASTLE_EXIT:?}: {reply:?}").into());
    }
    // The map owner publishes this change on its normal 250 ms update.
    let deadline = tokio::time::Instant::now() + Duration::from_secs(2);
    loop {
        let events = client.take_events();
        let mut observed = false;
        for event in &events {
            if let oteryn_dev_client::SessionEvent::WorldMap(delta) = event
                && delta.server_sequence > reply.result_server_sequence
                && let Some(tile) = delta
                    .value
                    .tiles
                    .iter()
                    .find(|tile| tile.position == position)
            {
                if observed
                    || !tile.items.iter().any(|item| {
                        item.appearance_id == after_appearance
                            && item.origin
                                == (MapOrigin::BaseOrdinal {
                                    ordinal,
                                    object_revision: revision + 1,
                                })
                    })
                {
                    return Err(format!("C11 unexpected castle exit publication: {delta:?}").into());
                }
                observed = true;
            }
        }
        check_stable_combat_events(events, capacity)?;
        if observed {
            evidence(&format!(
                "C11_ROUTE door={key} command={} server_sequence={} appearance={after_appearance} revision={}",
                reply.command_id,
                reply.result_server_sequence,
                revision + 1
            ));
            return Ok(());
        }
        if tokio::time::Instant::now() >= deadline {
            return Err(format!("C11 castle exit publication absent after {reply:?}").into());
        }
        client.service_liveness(Duration::from_millis(25)).await?;
    }
}

fn adjacent_creatures(
    client: &DevClientSession,
) -> TestResult<BTreeSet<oteryn_dev_client::EntityRef>> {
    let here = client.world_spatial().actor_position;
    let entities = client
        .world_entities()
        .ok_or("C11 entity view unavailable")?;
    Ok(entities
        .iter()
        .filter(|entry| {
            entry.kind == oteryn_dev_client::EntityKind::Creature
                && entry.position.floor == here.floor
                && entry
                    .position
                    .x
                    .abs_diff(here.x)
                    .max(entry.position.y.abs_diff(here.y))
                    == 1
        })
        .map(|entry| entry.entity)
        .collect())
}

async fn spawn_adjacent(
    client: &mut DevClientSession,
    expected: &mut BTreeSet<oteryn_dev_client::EntityRef>,
) -> TestResult {
    let session = uuid_text(client.join_snapshot().game_session_id.as_bytes());
    let reply = request_spawn(session, "oteryn:creature.rat".into()).await?;
    evidence(&format!(
        "FIXTURE row=C11.client adjacent_rat reply={reply}"
    ));
    let actor = parse_spawned_entity(&reply)?;
    if !expected.insert(actor) {
        return Err("C11 spawn reused a previous actor".into());
    }
    let deadline = tokio::time::Instant::now() + Duration::from_secs(3);
    while adjacent_creatures(client)? != *expected {
        if tokio::time::Instant::now() >= deadline {
            return Err(format!(
                "C11 expected {expected:?}, observed {:?}",
                adjacent_creatures(client)?
            )
            .into());
        }
        client.service_liveness(Duration::from_millis(20)).await?;
    }
    Ok(())
}

async fn capture(clients: &SeamClients<'_>) -> TestResult {
    let dir =
        std::env::var_os("E2E_ALL_CAPTURE_DIR").ok_or("C11 fresh capture directory missing")?;
    let run = required("C11_CAPTURE_RUN")?;
    let bytes = std::fs::read(required("NODE_BOOT_WORLD_BUNDLE")?)?;
    let pin = serde_json::from_slice(&std::fs::read(required("NODE_BOOT_WORLD_PIN")?)?)?;
    let world = load_world(
        bytes,
        &pin,
        WorldId::decode(&clients.world)?,
        ChannelId::decode(&clients.channel)?,
    )?;
    let dedicated =
        character_prep::dedicated_character(clients, "NODE_BOOT_C11_KNIGHT_ACCOUNT").await?;
    let (accounts, characters) = dedicated.replace_slot(clients, 1)?;
    let clients = &SeamClients {
        accounts: &accounts,
        characters: &characters,
        ..*clients
    };
    character_prep::declare_seeded(
        "C11.client",
        "knight-level-625,premium,promotion-gold,adjacent-rats",
        "Wheel prerequisite inputs",
    );
    let mut client = connect_character(clients, 0xcd, 1).await?;
    request_fixture_control(
        uuid_text(client.join_snapshot().game_session_id.as_bytes()),
        "--profile",
        "c11-knight".into(),
    )
    .await?;
    evidence("FIXTURE row=C11.client profile=c11-knight level=625 vocation=knight");
    character_prep::grant_item(&client, 3043, 2).await?;
    evidence("FIXTURE row=C11.client item=3043 quantity=2 purpose=promotion-funding");
    // Authored King: (32311,32172,z=6). Stage on the adjacent throne-room floor.
    let throne = TilePos {
        x: 32311,
        y: 32173,
        floor: -6,
    };
    if !world.enterable(throne)
        || !world
            .base()
            .tile(throne.x, throne.y, throne.floor)
            .is_some_and(|tile| !tile.no_logout())
    {
        return Err(format!(
            "C11 throne-room fixture tile is not enterable or logout-safe: {throne:?}"
        )
        .into());
    }
    // Global Knight capacity at level 625, in centi-ounces, with the Newhaven base.
    const KNIGHT_CAPACITY: u64 = (625 * 25 + 470) * 100;
    let (mut promotion_capacity, admission_events) = relog(
        &mut client,
        clients,
        "throne-room",
        throne,
        true,
        KNIGHT_CAPACITY,
    )
    .await?;
    check_item_publications(admission_events, None)?;
    let (vocation, level) = admitted_vocation(&mut client).await?;
    if Some(vocation) != oteryn_protocol_oteryn::cyclopedia_character::vocation_id("knight")
        || level != 625
    {
        return Err(
            format!("C11 preparation expected level-625 Knight: {vocation}/{level}").into(),
        );
    }
    let king_position =
        spatial_basis::current(&mut client)?.position(TilePos { y: 32172, ..throne });
    let entities = client
        .world_entities()
        .ok_or("C11 missing NPC admission view")?;
    let kings: Vec<_> = entities
        .iter()
        .filter(|entry| {
            entry.kind == oteryn_dev_client::EntityKind::Npc
                && entry
                    .display_name
                    .as_ref()
                    .and_then(|name| name.as_str().ok())
                    == Some("King Tibianus")
        })
        .collect();
    let [king] = kings.as_slice() else {
        return Err("C11 expected one visible King Tibianus".into());
    };
    if king.position != king_position {
        return Err(format!(
            "C11 King Tibianus at unexpected position: {:?}",
            king.position
        )
        .into());
    }
    let king = king.entity;
    // Global NPC transcript: https://www.tibiawiki.com.br/wiki/King_Tibianus
    let greeting = talk(&mut client, king, "Hail King").await?;
    if greeting != ["I greet thee, my loyal subject."] {
        return Err(format!("C11 King Tibianus command=Hail King observed={greeting:?}").into());
    }
    let quote = talk(&mut client, king, "promotion").await?;
    if quote != ["Do you want to be promoted for 20000 gold coins?"] {
        return Err(format!("C11 King Tibianus command=promotion observed={quote:?}").into());
    }
    let coins = coin_refs()?;
    let before_fee = backpack_coins(&client, coins)?;
    // The first-admission build also carries 50 starter gold.
    let expected_remainder = [50, 0, 0];
    if before_fee != [50, 0, 2] {
        return Err(
            format!("C11 promotion requires exactly 20,050 carried gold: {before_fee:?}").into(),
        );
    }
    require_stable_combat_publications(&mut client, &mut promotion_capacity)?;
    let inventory_before = persisted_inventory(clients).await?;
    let mut other_items = client
        .inventory()
        .ok_or("C11 missing pre-promotion inventory")?
        .clone();
    let largest_handle = other_items
        .main_backpack
        .iter()
        .chain(&other_items.entries)
        .chain(other_items.equipment.iter().map(|entry| &entry.item))
        .map(|item| item.handle)
        .max()
        .ok_or("C11 missing initial item handles")?;
    other_items
        .entries
        .retain(|item| !coins.contains(&item.item_definition_ref));
    let after_fee = |actual: &Inventory| {
        actual.main_backpack == other_items.main_backpack
            && actual.equipment == other_items.equipment
            && actual.entries.split_first().is_some_and(|(change, other)| {
                change.item_definition_ref == coins[0]
                    && change.appearance_id == 3031
                    && change.count.get() == 50
                    && change.sub_type == 0
                    && change.handle > largest_handle
                    && other == other_items.entries.as_slice()
            })
    };
    let promotion_session = client.join_snapshot().game_session_id;
    // Global promotion fee: https://tibia.fandom.com/wiki/Vocation_Promotion
    let (promotion_command, confirmation, promotion_frame) =
        talk_with_receipt(&mut client, king, "yes").await?;
    if confirmation != ["You are now promoted."] {
        return Err(format!("C11 King Tibianus command=yes observed={confirmation:?}").into());
    }
    require_committed_publication(
        &mut client,
        &mut promotion_capacity,
        harness_support::CapacityChange::from_command(&promotion_frame, promotion_command, -20)?,
        Some(&after_fee),
    )
    .await?;
    let remaining_inventory = client
        .inventory()
        .ok_or("C11 missing post-promotion inventory")?
        .clone();
    if !after_fee(&remaining_inventory) {
        return Err("C11 carried inventory changed after its promotion publication".into());
    }
    evidence("C11_PROMOTION_FEE carried_before=20050 carried_after=50 charged=20000");

    query(&mut client, wire::BattleInstinctStatus::default()).await?;
    let read = wheel::WheelAllocationRequest {
        action: 0,
        occurrence: [0; 16],
        expected_revision: 0,
        points: [0; 36],
        vessels: None,
    };
    let occurrence = v7(0xcd, 1);
    let before = wheel_command(&mut client, &read).await?;
    if before.refused || before.points != [0; 36] {
        return Err(format!("C11 expected clean eligible Wheel: {before:?}").into());
    }
    let mut points = [0; 36];
    for (slot, capacity) in [(15, 50), (9, 75), (8, 100), (7, 150), (1, 200)] {
        points[slot - 1] = capacity;
    }
    require_stable_combat_publications(&mut client, &mut promotion_capacity)?;
    let (saved, allocation_command, allocation_frame) = wheel_command_with_receipt(
        &mut client,
        &wheel::WheelAllocationRequest {
            action: 1,
            occurrence,
            expected_revision: before.revision,
            points,
            vessels: None,
        },
    )
    .await?;
    if saved.refused
        || saved.points != points
        || Some(saved.revision) != before.revision.checked_add(1)
    {
        return Err(format!("C11 exact Wheel allocation failed: {saved:?}").into());
    }
    require_committed_publication(
        &mut client,
        &mut promotion_capacity,
        harness_support::CapacityChange::from_command(&allocation_frame, allocation_command, 0)?
            .with_max_delta(25_000),
        None,
    )
    .await?;
    if wheel_command(&mut client, &read).await? != saved {
        return Err("C11 Wheel readback disagrees with the committed allocation".into());
    }
    let eligible = wire::BattleInstinctStatus {
        active: true,
        melee: 0,
        shielding: 0,
    };
    query(&mut client, eligible).await?;
    require_stable_combat_publications(&mut client, &mut promotion_capacity)?;
    combat_route(&mut client, world, throne, &mut promotion_capacity).await?;
    // The 50-point dedication slice adds 5 ounces per point.
    let (mut capacity, admission_events) = relog(
        &mut client,
        clients,
        "combat",
        COMBAT_STAGING,
        false,
        KNIGHT_CAPACITY + 25_000,
    )
    .await?;
    check_item_publications(admission_events, None)?;
    if wheel_command(&mut client, &read).await? != saved {
        return Err("C11 exact Wheel allocation failed to survive relog".into());
    }
    let relogged_inventory = client
        .inventory()
        .ok_or("C11 missing relogged inventory")?
        .clone();
    if backpack_coins(&client, coins)? != expected_remainder
        || normalized_inventory(relogged_inventory.clone())
            != normalized_inventory(remaining_inventory)
    {
        return Err("C11 promotion debit did not survive relog".into());
    }
    let (vocation, level) = admitted_vocation(&mut client).await?;
    if Some(vocation) != oteryn_protocol_oteryn::cyclopedia_character::vocation_id("elite_knight")
        || level != 625
    {
        return Err(format!(
            "C11 expected persisted level-625 Elite Knight, got {vocation}/{level}"
        )
        .into());
    }
    let durable_inventory = require_persisted(
        clients,
        promotion_session.as_bytes(),
        promotion_command,
        king,
        &occurrence,
        points,
        inventory_before,
    )
    .await?;
    query(&mut client, eligible)
        .await
        .map_err(|error| format!("C11 post-relog eligibility: {error}"))?;
    if persisted_inventory(clients).await? != durable_inventory {
        return Err(
            "C11 persisted inventory differs from the exact promotion burn and change".into(),
        );
    }
    evidence("C11_DURABILITY promotion_coins=50 wheel_allocation=exact perk_eligible=true");
    require_stable_combat_publications(&mut client, &mut capacity)?;
    let mut creatures = adjacent_creatures(&client)?;
    if !creatures.is_empty() {
        return Err(
            format!("C11 combat fixture begins with adjacent creatures: {creatures:?}").into(),
        );
    }
    for _ in 0..4 {
        spawn_adjacent(&mut client, &mut creatures).await?;
        require_stable_combat_publications(&mut client, &mut capacity)?;
    }
    // Global four/five threshold and bonuses: https://www.tibiawiki.com.br/wiki/Wheel_of_Destiny
    let four = query(&mut client, eligible).await?;
    if adjacent_creatures(&client)? != creatures {
        return Err("C11 exact four actors did not remain adjacent during the query".into());
    }
    spawn_adjacent(&mut client, &mut creatures).await?;
    let five = query(
        &mut client,
        wire::BattleInstinctStatus {
            active: true,
            melee: 1,
            shielding: 6,
        },
    )
    .await?;
    if adjacent_creatures(&client)? != creatures {
        return Err("C11 exact five actors did not remain adjacent during the query".into());
    }
    let rejected = client
        .session_mut()
        .gated_command(
            wire::CAPABILITY_BATTLE_INSTINCT_STATUS_V1,
            wire::COMMAND_TYPE_BATTLE_INSTINCT_STATUS_QUERY,
            &[0],
        )
        .await?;
    evidence(&format!("C11_MALFORMED_REFUSAL {rejected:?}"));
    if rejected.status != CommandStatus::Rejected || rejected.payload != wire::MALFORMED_QUERY {
        return Err(format!(
            "C11 malformed query did not return the typed malformed refusal: {rejected:?}"
        )
        .into());
    }
    let recovered = query(
        &mut client,
        wire::BattleInstinctStatus {
            active: true,
            melee: 1,
            shielding: 6,
        },
    )
    .await?;

    wait_for_logout_eligibility(&mut client, &mut capacity).await?;
    require_stable_combat_publications(&mut client, &mut capacity)?;
    require_inventory(&client, &relogged_inventory)?;
    harness_support::asserted_logout(&mut client, clients.url).await?;
    require_stable_combat_publications(&mut client, &mut capacity)?;
    require_inventory(&client, &relogged_inventory)?;
    if persisted_inventory(clients).await? != durable_inventory {
        return Err("C11 combat phase changed durable inventory".into());
    }
    let session = uuid_text(client.join_snapshot().game_session_id.as_bytes());
    let capture = serde_json::to_vec(&serde_json::json!({
        "run": run,
        "session": session,
        "four": four.1,
        "five": five.1,
        "recovered": recovered.1,
    }))?;
    let digest = Sha256::digest(&capture)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect::<String>();
    std::fs::File::create_new(Path::new(&dir).join("c11-capture.json"))?.write_all(&capture)?;
    evidence(&format!(
        "C11_CAPTURED run={run} session={session} sequences={},{},{} digest={digest}",
        four.0, five.0, recovered.0
    ));
    Ok(())
}

type Inventory = oteryn_protocol_oteryn::item_view::CharacterInventory;

fn require_inventory(client: &DevClientSession, expected: &Inventory) -> TestResult {
    let observed = client
        .inventory()
        .ok_or("C11 missing character inventory")?;
    if observed != expected {
        return Err(
            format!("C11 inventory mismatch: expected {expected:?}, got {observed:?}").into(),
        );
    }
    Ok(())
}

async fn require_persisted(
    clients: &SeamClients<'_>,
    session: &[u8],
    command: u64,
    king: oteryn_dev_client::EntityRef,
    occurrence: &[u8; 16],
    points: [u16; 36],
    inventory_before: Vec<StoredItem>,
) -> TestResult<Vec<StoredItem>> {
    use sqlx::Connection as _;
    let mut db = sqlx::PgConnection::connect(clients.url).await?;
    let character = clients.characters[1].as_slice();
    let purchase: Vec<(i64, i64, i64, i64, String, String, String)> = sqlx::query_as(
        "SELECT r.fee_gold_units, f.burned_gold_units, f.change_gold_units, f.bank_debit_gold_units,
                f.transaction_id::text, f.change_gold_item_instance_id::text, f.change_placement_ordinal::text
         FROM game_character_npc_purchase_receipts r
         JOIN game_character_promotions p USING (character_id, purchase_occurrence_id)
         JOIN game_item_fee_burns f ON f.transaction_id = r.fee_transaction_id
         WHERE r.character_id=encode($1,'hex')::uuid
           AND r.account_id=$2::uuid AND r.command_session_id=encode($3,'hex')::uuid
           AND r.command_id=$4::text::numeric AND r.npc_identity=$5
           AND r.npc_generation=$6::text::numeric AND r.npc_key='oteryn:npc.king_tibianus'",
    )
    .bind(character)
    .bind(clients.accounts[1].as_str())
    .bind(session)
    .bind(command.to_string())
    .bind(king.identity.as_slice())
    .bind(king.generation.to_string())
    .fetch_all(&mut db)
    .await?;
    let [(20_000, 20_050, 50, 0, transaction, change_id, ordinal)] = purchase.as_slice() else {
        return Err(format!("C11 persisted promotion debit mismatch: {purchase:?}").into());
    };
    let mut inventory_after = inventory_before;
    let gold = take_coin(&mut inventory_after, "oteryn:item.tibia.i3031", 50)?;
    let crystal = take_coin(&mut inventory_after, "oteryn:item.tibia.i3043", 2)?;
    let lines: Vec<(String, String, i64, i64, i64)> = sqlx::query_as(
        "SELECT item_instance_id::text, placement_ordinal::text, coin_worth, quantity_before, quantity_after
         FROM game_item_fee_burn_lines WHERE transaction_id=$1::uuid ORDER BY line_ordinal",
    )
    .bind(transaction)
    .fetch_all(&mut db)
    .await?;
    if lines
        != [
            (gold.0.clone(), gold.5.clone(), 1, 50, 0),
            (crystal.0.clone(), crystal.5.clone(), 10_000, 2, 0),
        ]
    {
        return Err(format!("C11 wrong item burn lines: {lines:?}").into());
    }
    let next_ordinal = inventory_after
        .iter()
        .chain([&gold, &crystal])
        .filter(|item| item.4 == gold.4)
        .map(|item| item.5.parse::<u64>())
        .collect::<Result<Vec<_>, _>>()?
        .into_iter()
        .max()
        .and_then(|value| value.checked_add(1))
        .ok_or("C11 invalid change placement ordinal")?;
    if ordinal != &next_ordinal.to_string()
        || inventory_after
            .iter()
            .chain([&gold, &crystal])
            .any(|item| &item.0 == change_id)
    {
        return Err(
            "C11 change did not receive a fresh instance at the next backpack ordinal".into(),
        );
    }
    inventory_after.push((
        change_id.clone(),
        gold.1,
        gold.2,
        50,
        gold.4,
        ordinal.clone(),
    ));
    inventory_after.sort_by(|left, right| left.0.cmp(&right.0));
    evidence(&format!(
        "C11_PROMOTION_RECEIPT burn_lines=2 change_instance={change_id} change_gold=50"
    ));
    let stored: Option<(i64, i32, Vec<i16>)> = sqlx::query_as(
        "SELECT w.wheel_revision::bigint, w.allocated_total, r.slots_after
         FROM game_character_wheel_state w JOIN game_character_wheel_receipts r
           ON r.character_id=w.character_id AND r.wheel_occurrence_id=w.last_wheel_occurrence_id
         WHERE w.character_id=encode($1,'hex')::uuid
           AND r.wheel_occurrence_id=encode($2,'hex')::uuid AND r.kind='ALLOCATION'",
    )
    .bind(character)
    .bind(occurrence.as_slice())
    .fetch_optional(&mut db)
    .await?;
    let vocation: Option<String> = sqlx::query_scalar(
        "SELECT vocation FROM game_character_build_state WHERE character_id=encode($1,'hex')::uuid",
    )
    .bind(character)
    .fetch_optional(&mut db)
    .await?;
    if vocation.as_deref() != Some("knight") {
        return Err(format!("C11 persisted vocation mismatch: {vocation:?}").into());
    }
    let slots: Vec<(i16, i16)> = sqlx::query_as(
        "SELECT slot, points FROM game_character_wheel_slots
         WHERE character_id=encode($1,'hex')::uuid ORDER BY slot",
    )
    .bind(character)
    .fetch_all(&mut db)
    .await?;
    let expected_points = points.map(|value| value as i16);
    let expected_slots: Vec<_> = (1..=36_i16)
        .zip(expected_points)
        .filter(|(_, points)| *points != 0)
        .collect();
    if stored != Some((1, 575, expected_points.to_vec())) || slots != expected_slots {
        return Err(
            format!("C11 persisted Wheel mismatch: state={stored:?} slots={slots:?}").into(),
        );
    }
    db.close().await?;
    Ok(inventory_after)
}

type StoredItem = (String, String, String, i64, String, String);

fn take_coin(items: &mut Vec<StoredItem>, key: &str, quantity: i64) -> TestResult<StoredItem> {
    let mut matching = items.iter().enumerate().filter(|(_, item)| item.1 == key);
    let (index, item) = matching.next().ok_or("C11 missing durable coin stack")?;
    if item.3 != quantity || matching.next().is_some() {
        return Err(format!("C11 wrong number or quantity of coin stacks for {key}").into());
    }
    Ok(items.remove(index))
}

async fn persisted_inventory(clients: &SeamClients<'_>) -> TestResult<Vec<StoredItem>> {
    use sqlx::Connection as _;
    let mut db = sqlx::PgConnection::connect(clients.url).await?;
    let items = sqlx::query_as(
        "WITH RECURSIVE carried (item_id, parent, ordinal) AS (
             SELECT item_instance_id, 'backpack'::text, '0'::text
             FROM game_item_container_slots WHERE character_id=encode($1,'hex')::uuid
             UNION ALL
             SELECT item_instance_id, 'equipment', slot::text
             FROM game_character_equipment_slots WHERE character_id=encode($1,'hex')::uuid
         ), inventory (item_id, parent, ordinal) AS (
             SELECT * FROM carried
             UNION ALL
             SELECT child.item_instance_id, child.parent_item_instance_id::text, child.ordinal
             FROM inventory i
             JOIN (
                 SELECT item_instance_id, parent_item_instance_id, placement_ordinal::text AS ordinal
                 FROM game_item_container_entries WHERE character_id=encode($1,'hex')::uuid
                 UNION ALL
                 SELECT item_instance_id, parent_item_instance_id, placement_ordinal::text
                 FROM game_item_nested_entries
             ) child ON child.parent_item_instance_id=i.item_id
         )
         SELECT item_instance_id::text, definition_production_key, definition_revision_ref,
                quantity, parent, ordinal
         FROM inventory JOIN game_item_instances ON item_instance_id=item_id
         ORDER BY item_instance_id",
    )
    .bind(clients.characters[1].as_slice())
    .fetch_all(&mut db)
    .await?;
    db.close().await?;
    Ok(items)
}

fn normalized_inventory(mut inventory: Inventory) -> Inventory {
    for item in inventory
        .main_backpack
        .iter_mut()
        .chain(&mut inventory.entries)
        .chain(inventory.equipment.iter_mut().map(|entry| &mut entry.item))
    {
        item.handle = std::num::NonZeroU64::MIN;
    }
    inventory
}

pub(super) fn require_no_item_events(client: &mut DevClientSession) -> TestResult {
    check_item_events(client, None).map(|_| ())
}

fn check_item_events(
    client: &mut DevClientSession,
    mut allowed_inventory: Option<&dyn Fn(&Inventory) -> bool>,
) -> TestResult<bool> {
    let observed_inventory =
        check_item_publications(client.take_events(), allowed_inventory.take())?;
    let duplicates = client.take_duplicate_outcomes();
    if !duplicates.is_empty() {
        return Err(format!("C11 duplicate replies: {duplicates:?}").into());
    }
    Ok(observed_inventory)
}

fn check_item_publications(
    events: Vec<oteryn_dev_client::SessionEvent>,
    mut allowed_inventory: Option<&dyn Fn(&Inventory) -> bool>,
) -> TestResult<bool> {
    use oteryn_dev_client::SessionEvent;
    let mut observed_inventory = false;
    for event in events {
        match event {
            SessionEvent::Inventory(ref delta)
                if allowed_inventory
                    .take()
                    .is_some_and(|check| check(&delta.value)) =>
            {
                observed_inventory = true;
            }
            SessionEvent::Inventory(_)
            | SessionEvent::ContainerViews(_)
            | SessionEvent::OpenContainer(_)
            | SessionEvent::AchievementEarned(_) => {
                return Err(format!("C11 unexpected publication: {event:?}").into());
            }
            _ => {}
        }
    }
    Ok(observed_inventory)
}

fn require_stable_combat_publications(
    client: &mut DevClientSession,
    capacity: &mut harness_support::CapacityAssertions,
) -> TestResult {
    check_stable_combat_events(client.take_events(), capacity)
}

fn check_stable_combat_events(
    events: Vec<oteryn_dev_client::SessionEvent>,
    capacity: &mut harness_support::CapacityAssertions,
) -> TestResult {
    for event in &events {
        if let oteryn_dev_client::SessionEvent::InventoryCapacity(delta) = event {
            capacity.observe_capacity(delta.value, delta.server_sequence, &mut None)?;
        }
    }
    check_item_publications(events, None)?;
    Ok(())
}

fn stored_carried_weight(items: &[StoredItem]) -> TestResult<u64> {
    items.iter().try_fold(0, |total, (_, key, _, count, _, _)| {
        // The capacity protocol publishes committed composition weights. The
        // staged Gold Coin definition uses 0.10 oz, while current Global lists 0.01 oz.
        let weight = match key.strip_prefix("oteryn:item.tibia.i") {
            Some("266" | "268") => 270,
            Some("2854" | "3003" | "3559") => 1800,
            Some("3031" | "3043") => 10,
            Some("3272") => 1500,
            Some("3355") => 2200,
            Some("34017") => 500,
            Some("3412") => 4000,
            Some("3457") => 3500,
            Some("3552") => 900,
            Some("3561") => 2400,
            Some("3578") => 520,
            _ => return Err(format!("C11 unexpected carried item: {key}").into()),
        };
        Ok(total + u64::try_from(*count)? * weight)
    })
}

async fn require_committed_publication(
    client: &mut DevClientSession,
    capacity: &mut harness_support::CapacityAssertions,
    change: harness_support::CapacityChange,
    mut inventory: Option<&dyn Fn(&Inventory) -> bool>,
) -> TestResult {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(3);
    let mut change = Some(change);
    loop {
        let events = client.take_events();
        for event in &events {
            if let oteryn_dev_client::SessionEvent::InventoryCapacity(delta) = event {
                capacity.observe_capacity(delta.value, delta.server_sequence, &mut change)?;
            }
        }
        if check_item_publications(events, inventory)? {
            inventory = None;
        }
        if change.is_none() && inventory.is_none() {
            return Ok(());
        }
        if tokio::time::Instant::now() >= deadline {
            return Err(format!(
                "C11 command failed to publish committed state: capacity_pending={} inventory_pending={}",
                change.is_some(),
                inventory.is_some(),
            ).into());
        }
        client.service_liveness(Duration::from_millis(20)).await?;
    }
}

async fn wait_for_logout_eligibility(
    client: &mut DevClientSession,
    capacity: &mut harness_support::CapacityAssertions,
) -> TestResult {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(65);
    loop {
        require_stable_combat_publications(client, capacity)?;
        if client
            .session_mut()
            .combat_state()
            .is_some_and(|state| !state.in_fight)
        {
            return Ok(());
        }
        if tokio::time::Instant::now() >= deadline {
            return Err("C11 combat lock did not release before logout".into());
        }
        client.service_liveness(Duration::from_millis(100)).await?;
    }
}
