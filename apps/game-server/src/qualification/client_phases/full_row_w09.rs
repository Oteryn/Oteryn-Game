//! W09 exercises the real USE owner with two seeded Kooldown Aids and four Drome Cubes.
use super::*;
use oteryn_dev_client::{DevClientSession, SessionEvent};
use oteryn_gameplay_items::concoctions::Concoction;
use oteryn_gameplay_items::drome_cube::DROME_CUBE_KEY;
use oteryn_protocol_oteryn::actor_spell::{SpellCastDisposition, SpellTarget};
use oteryn_protocol_oteryn::inventory_capacity::InventoryCapacity;
use oteryn_protocol_oteryn::presentation::{self, ActorCooldown, ActorCooldownKind};
use oteryn_protocol_oteryn::{tutorial_notices::TutorialNotice, world_object as wire};
use std::collections::BTreeMap;
use std::num::NonZeroU32;

const RESET_NOTICE: &str = "Your spells are no longer on cooldown.";

fn aid_reuse_seconds_matches(seconds: u64, server_remaining_ms: u64) -> bool {
    server_remaining_ms > 0 && seconds == server_remaining_ms.div_ceil(1000)
}

#[test]
fn aid_reuse_requires_exact_server_rounding() {
    assert!(aid_reuse_seconds_matches(86_399, 86_398_001));
    assert!(!aid_reuse_seconds_matches(86_398, 86_398_001));
    assert!(!aid_reuse_seconds_matches(86_400, 86_398_001));
    assert!(aid_reuse_seconds_matches(1, 1));
    assert!(!aid_reuse_seconds_matches(0, 0));
}

fn active_support_until(aid_commit: u64, recast_commit: u64, deadline: u64) -> bool {
    aid_commit < deadline && (aid_commit..deadline).contains(&recast_commit)
}

fn daily_remainder_matches(seconds: u64, milliseconds: u64, minimum: u64, maximum: u64) -> bool {
    (minimum..=maximum).contains(&milliseconds) && aid_reuse_seconds_matches(seconds, milliseconds)
}

#[test]
fn support_deadline_rejects_expiry_boundary() {
    assert!(active_support_until(10, 19, 20));
    assert!(!active_support_until(20, 20, 20));
    assert!(!active_support_until(10, 20, 20));
    assert!(!active_support_until(10, 9, 20));
}

#[test]
fn daily_reuse_rejects_one_hour_even_with_exact_notice() {
    assert!(daily_remainder_matches(
        86_370, 86_369_625, 86_369_000, 86_370_000
    ));
    assert!(!daily_remainder_matches(
        3_600, 3_600_000, 86_369_000, 86_370_000
    ));
}

async fn platform_premium_evidence(
    scope: &SeamClients<'_>,
    client: &mut DevClientSession,
    previous: Option<(&str, i64)>,
) -> TestResult<(String, i64)> {
    use sqlx::Connection;

    let mut connection = sqlx::PgConnection::connect(scope.url).await?;
    let deadline = tokio::time::Instant::now() + Duration::from_secs(30);
    loop {
        let current = sqlx::query_as::<_, (String, i64)>(
            "SELECT e.entitlement_id, e.authority_revision::bigint
             FROM game_premium_account_fence f
             JOIN game_premium_evidence e USING (account_id, authority_revision)
             WHERE f.account_id=$1::text::uuid AND f.conflict_authority_revision IS NULL
               AND e.entitlement_state=1 AND e.entitlement_id IS NOT NULL
               AND e.effective_from_us <= extract(epoch FROM statement_timestamp()) * 1000000
               AND LEAST(e.effective_until_us, e.authority_valid_until_us, e.refresh_after_us)
                   > extract(epoch FROM statement_timestamp()) * 1000000",
        )
        .bind(scope.accounts[0].as_str())
        .fetch_optional(&mut connection)
        .await?;
        if let Some((entitlement, revision)) = current {
            if let Some((expected, _)) = previous
                && entitlement != expected
            {
                return Err("W09 fresh admission received a different Premium entitlement".into());
            }
            if previous.is_none_or(|(_, old_revision)| revision > old_revision) {
                evidence(&format!("W09_CHECK platform-premium revision={revision}"));
                return Ok((entitlement, revision));
            }
        }
        if tokio::time::Instant::now() >= deadline {
            return Err(
                "W09 Platform Premium fixture snapshot was not accepted before the cast".into(),
            );
        }
        client.service_liveness(Duration::from_millis(250)).await?;
    }
}

async fn aid_daily_remainder(scope: &SeamClients<'_>) -> TestResult<u64> {
    use sqlx::Connection;
    let mut db = sqlx::PgConnection::connect(scope.url).await?;
    // Global Kooldown-Aid permits one use every 24 hours. The receipt provides
    // the start, while this oracle independently computes the deadline.
    let remaining: Vec<i64> = sqlx::query_scalar(
        "SELECT ceil(extract(epoch FROM
            (started_at + interval '24 hours' - public.game_daily_effect_now())) * 1000)::bigint
         FROM game_character_concoction_effects
         WHERE character_id=encode($1,'hex')::uuid AND concoction='kooldown_aid'",
    )
    .bind(scope.characters[0].as_slice())
    .fetch_all(&mut db)
    .await?;
    let [remaining] = remaining.as_slice() else {
        return Err("W09 requires exactly one durable Aid effect".into());
    };
    Ok(u64::try_from(*remaining)?)
}

// Global Thais castle, center of the three stair tiles at (32311, 32177) on both floors.
// https://tibiamaps.io/map#32311,32177,7:2
const CASTLE_AUDIENCE: TilePos = TilePos {
    x: 32311,
    y: 32173,
    floor: -6,
};
const CAST_TILE: TilePos = TilePos {
    x: 32369,
    y: 32238,
    floor: -7,
};
const CASTLE_STAIR_FOOT: TilePos = TilePos {
    x: 32311,
    y: 32178,
    floor: -7,
};
const CASTLE_STAIR_HEAD: TilePos = TilePos {
    x: 32311,
    y: 32176,
    floor: -6,
};

// The east doorway into the lower stair hall.
const CASTLE_DOOR: TilePos = TilePos {
    x: 32314,
    y: 32180,
    floor: -7,
};
const CASTLE_DOOR_OUTSIDE: TilePos = TilePos {
    y: 32181,
    ..CASTLE_DOOR
};
const CASTLE_DOOR_INSIDE: TilePos = TilePos {
    y: 32179,
    ..CASTLE_DOOR
};

const CASTLE_DOOR_ORDINAL: u8 = 1;

async fn toggle_castle_door(
    client: &mut DevClientSession,
    world: &BundleWorld,
    current_appearance: u16,
    expected_revision: u64,
) -> TestResult {
    use oteryn_protocol_oteryn::world_map::MapOrigin;

    let basis = spatial_basis::current(client)?;
    let map = client
        .session_mut()
        .world_map_snapshot()
        .ok_or("W09 missing live castle map")?;
    let position = basis.position(CASTLE_DOOR);
    let item = map
        .tiles
        .iter()
        .find(|tile| tile.position == position)
        .and_then(|tile| {
            tile.items
                .iter()
                .find(|item| item.appearance_id == current_appearance)
        })
        .ok_or("W09 expected castle door pose missing in the live map")?;
    let MapOrigin::BaseOrdinal {
        ordinal,
        object_revision,
    } = item.origin
    else {
        return Err("W09 castle door has no base placement".into());
    };
    let key = crate::map::view::placement_key(CASTLE_DOOR, ordinal)
        .ok_or("W09 invalid castle door placement")?;
    if ordinal != CASTLE_DOOR_ORDINAL
        || object_revision != expected_revision
        || map.header.bundle_digest != world.base().digest()
        || !world.facts().doors().contains(key)
    {
        return Err(format!("W09 castle door placement or revision mismatch: {item:?}").into());
    }
    let mut placement = map.header.bundle_digest.to_vec();
    placement.extend_from_slice(&key.to_be_bytes());
    let reply = client.use_object(&placement, expected_revision).await?;
    if reply.status != CommandStatus::Accepted
        || reply.disposition != wire::UseDisposition::Committed
    {
        return Err(format!("W09 castle door {CASTLE_DOOR:?} use failed: {reply:?}").into());
    }
    evidence(&format!(
        "ROUTE row=W09.full door={CASTLE_DOOR:?} revision={expected_revision} reply={reply:?}"
    ));
    Ok(())
}

// Global Sorcerer capacity in centi-oz: 600 oz at level 1, 10 oz for each level.
// https://www.tibiawiki.com.br/wiki/Capacidade
const W09_CAPACITY: u64 = (600 + (300 - 1) * 10) * 100;
// Global centi-oz weights of the fixed Sorcerer starter kit and W09 grants.
// Tibia Global 15.12 reduced the Gold Coin to 0.01 oz.
// https://www.tibiawiki.com.br/wiki/Drome_Cube
// https://www.tibiawiki.com.br/wiki/Kooldown-Aid
// https://www.tibiawiki.com.br/wiki/Crystal_Coin
const FUNDED_WEIGHT: u64 = 1800 + 2200 + 500           // Rope, Leather Helmet, Lit Torch
    + 4 * 4500 + 2 * 210 + 2 * 10 // Drome Cubes, Kooldown Aids, Crystal Coins
    + 3500 + 2400 + 10 * 270    // Shovel, Jacket, Mana Potions
    + 1800 + 2 * 270 + 900      // Leather Legs, Health Potions, Leather Boots
    + 1500 + 50 + 1400          // Scorcher, Gold Coins, Spellbook of the Novice
    + 520 + 210 + 1800; // Fish, Light Stone Shower Rune, Backpack

fn admission_route_capacity(
    capabilities: &[u32],
    events: Vec<SessionEvent>,
) -> TestResult<harness_support::CapacityAssertions> {
    let baseline =
        InventoryCapacity::from_carried(W09_CAPACITY, FUNDED_WEIGHT).ok_or("W09 capacity range")?;
    let mut capacity =
        harness_support::CapacityAssertions::new(capabilities, baseline, FUNDED_WEIGHT, 1)?;
    let mut seen = false;
    for event in events {
        if let SessionEvent::InventoryCapacity(delta) = event {
            capacity.observe_capacity(delta.value, delta.server_sequence, &mut None)?;
            seen = true;
        } else {
            check_route_events(std::iter::once(event))?;
        }
    }
    if !seen {
        return Err("W09 admission capacity frame was absent".into());
    }
    Ok(capacity)
}

fn check_route_events(events: impl IntoIterator<Item = SessionEvent>) -> TestResult {
    for event in events {
        if matches!(
            event,
            SessionEvent::Inventory(_)
                | SessionEvent::InventoryCapacity(_)
                | SessionEvent::ContainerViews(_)
                | SessionEvent::OpenContainer(_)
                | SessionEvent::ActorCooldowns(_)
                | SessionEvent::GiftOfLife { .. }
                | SessionEvent::ItemEffects(_)
        ) {
            return Err(format!(
                "W09 unexpected custody or cooldown event while travelling: {event:?}"
            )
            .into());
        }
    }
    Ok(())
}

async fn checked_castle_step(
    client: &mut DevClientSession,
    direction: StepDirection,
    landing: TilePos,
) -> TestResult {
    harness_support::route_step_expected(client, direction, landing).await?;
    check_route_events(client.take_events())
}

/// A passer-by can stand on the planned tile and be gone again before the reply is read.
const PASSER_BY_TRIES: usize = 6;

async fn walk_castle_floor(
    client: &mut DevClientSession,
    world: &BundleWorld,
    target: TilePos,
) -> TestResult {
    let mut at = tile(client.world_spatial().actor_position)?;
    let mut refused = 0;
    let mut plan = std::collections::VecDeque::from(castle_floor_route(world, at, target)?);
    while let Some(direction) = plan.pop_front() {
        let landing = destination_with_teleports(world, at, direction, false)
            .ok_or("W09 planned walking hop lost its landing")?;
        match checked_castle_step(client, direction, landing).await {
            Ok(()) => {
                at = landing;
                refused = 0;
            }
            // Refused in place: wait for the passer-by and take the same step again.
            Err(error)
                if refused < PASSER_BY_TRIES
                    && tile(client.world_spatial().actor_position)? == at =>
            {
                refused += 1;
                evidence(&format!(
                    "ROUTE row=W09.full step={direction:?} refused at={at:?} try={refused}: {error}"
                ));
                client.service_liveness(Duration::from_secs(1)).await?;
                check_route_events(client.take_events())?;
                plan.push_front(direction);
            }
            Err(error) => return Err(error),
        }
    }
    if tile(client.world_spatial().actor_position)? != target {
        return Err(format!("W09 did not reach the planned castle waypoint {target:?}").into());
    }
    Ok(())
}

fn castle_floor_route(
    world: &BundleWorld,
    from: TilePos,
    target: TilePos,
) -> Result<Vec<StepDirection>, String> {
    find_route(
        from,
        |at| at == target,
        |at, step| {
            destination_with_teleports(world, at, step, false)
                .filter(|next| next.floor == from.floor)
        },
    )
    .map_err(|visited| {
        format!("W09 no same-floor route from {from:?} to {target:?}; visited={visited}")
    })
}

async fn cross_castle_stair(
    client: &mut DevClientSession,
    world: &BundleWorld,
    direction: StepDirection,
    from: TilePos,
    to: TilePos,
) -> TestResult {
    if tile(client.world_spatial().actor_position)? != from
        || destination_with_teleports(world, from, direction, false) != Some(to)
    {
        return Err(format!("W09 castle stair did not connect {from:?} to {to:?}").into());
    }
    checked_castle_step(client, direction, to).await?;
    evidence(&format!("ROUTE row=W09.full stair from={from:?} to={to:?}"));
    Ok(())
}

async fn talk_once(
    client: &mut DevClientSession,
    npc: oteryn_dev_client::EntityRef,
    text: &str,
    expected: &str,
) -> TestResult<oteryn_dev_client::native_session::GatedCommandResult> {
    use oteryn_protocol_oteryn::npc_service as npc_wire;
    let payload = npc_wire::encode_npc_talk_intent(&npc_wire::NpcTalkIntent {
        npc_actor: npc,
        text: text.into(),
    })
    .map_err(|error| format!("W09 NPC encode: {error:?}"))?;
    let mut limited = 0;
    let (reply, command_id, disposition) = loop {
        let reply = client
            .session_mut()
            .settled_reply(
                npc_wire::CAPABILITY_NPC_SERVICE_V1,
                npc_wire::COMMAND_TYPE_NPC_TALK_INTENT,
                &payload,
            )
            .await?;
        let command_id = character_prep::last_command_id(client.session_mut());
        let disposition = npc_wire::decode_npc_intent_result(&reply.payload)
            .map_err(|error| format!("W09 NPC result: {error:?} {reply:?}"))?;
        // The talk limit drops the phrase before the NPC hears it; a player says it again.
        if disposition != npc_wire::NpcIntentDisposition::RateLimited || limited == 5 {
            break (reply, command_id, disposition);
        }
        limited += 1;
        client
            .service_liveness(Duration::from_millis(1_100))
            .await?;
    };
    if reply.command_id != command_id
        || reply.status != CommandStatus::Accepted
        || disposition != npc_wire::NpcIntentDisposition::Ok
    {
        let detail = format!(
            "W09 NPC first refusal command_id={command_id} server_sequence={} text={text:?} reply={reply:?} disposition={disposition:?}",
            reply.server_sequence
        );
        evidence(&detail);
        return Err(detail.into());
    }
    let delta = client
        .session_mut()
        .read_gated_delta(npc_wire::STATE_DOMAIN_NPC_CONVERSATION, 1)
        .await?;
    let conversation = npc_wire::decode_npc_conversation(&delta.payload)
        .map_err(|error| format!("W09 NPC conversation: {error:?}"))?;
    if delta.server_sequence <= reply.server_sequence
        || conversation.open.map(|(entity, _)| entity) != Some(npc)
        || conversation.lines != [expected]
    {
        return Err(format!(
            "W09 NPC command {command_id} expected {expected:?}, got {conversation:?}"
        )
        .into());
    }
    Ok(reply)
}

async fn carried_gold(client: &mut DevClientSession) -> TestResult<u64> {
    Ok(
        oteryn_dev_client::client_runtime::npc_shop::balances(client.session_mut())
            .await?
            .ok_or("W09 promotion balance absent")?
            .carried_gold,
    )
}

async fn gift_activation(client: &mut DevClientSession) -> TestResult<Option<[u8; 16]>> {
    use oteryn_protocol_oteryn::wheel;
    let reply = client
        .session_mut()
        .settled_reply(
            wire::CAPABILITY_GAMEPLAY_OCCURRENCES_V1,
            wheel::COMMAND_TYPE_WHEEL_GIFT_ACTIVATION,
            &[],
        )
        .await?;
    if reply.status != CommandStatus::Accepted {
        return Err(format!("W09 Gift activation query refused: {reply:?}").into());
    }
    Ok(wheel::GiftActivationReply::decode(&reply.payload)
        .ok_or("W09 malformed Gift activation reply")?
        .0)
}

async fn gift_remaining_ms(
    client: &mut DevClientSession,
    capture_label: Option<&str>,
) -> TestResult<u64> {
    use oteryn_protocol_oteryn::wheel_presentation as wheel;

    let (reply, capture) =
        oteryn_dev_client::capture_qualification_exchange(client.session_mut().settled_reply(
            wheel::CAPABILITY_WHEEL_PRESENTATION_V1,
            wheel::COMMAND_TYPE_WHEEL_GIFT_OF_LIFE_STATUS,
            &[],
        ))
        .await;
    let reply = reply?;
    if reply.status != CommandStatus::Accepted
        || reply.payload.len() != wheel::GIFT_OF_LIFE_STATUS_BYTES
    {
        return Err(format!("W09 Gift of Life status refused or malformed: {reply:?}").into());
    }
    if reply.payload[0] != 1 {
        return Err(format!(
            "W09 expected active Gift of Life stage 1, got {}",
            reply.payload[0]
        )
        .into());
    }
    if let Some(label) = capture_label {
        use std::io::Write;
        let dir = std::path::PathBuf::from(required("E2E_ALL_CAPTURE_DIR")?);
        for (suffix, bytes) in [
            ("server", capture.inbound.as_slice()),
            ("client", capture.outbound.as_slice()),
            (
                "session",
                client.join_snapshot().game_session_id.as_bytes().as_slice(),
            ),
        ] {
            std::fs::File::create_new(dir.join(format!("w09-gift-{label}-{suffix}.bin")))?
                .write_all(bytes)?;
        }
    }
    Ok(u64::from_le_bytes(reply.payload[1..].try_into()?))
}

fn quantities(client: &DevClientSession) -> TestResult<BTreeMap<NonZeroU32, u64>> {
    let mut quantities = BTreeMap::new();
    let inventory = client.inventory().ok_or("W09 inventory view missing")?;
    for entry in &inventory.entries {
        *quantities.entry(entry.item_definition_ref).or_default() += u64::from(entry.count.get());
    }
    Ok(quantities)
}

async fn use_item(
    client: &mut DevClientSession,
    reference: NonZeroU32,
    expected: (CommandStatus, wire::UseDisposition),
) -> TestResult<u64> {
    let payload = wire::encode_item_use_intent(&wire::UseIntent {
        target: wire::UseTarget::ItemByDefinition(reference),
        use_with: None,
        use_with_map_item: None,
        use_with_position: None,
    })
    .map_err(|error| format!("W09 USE encode: {error:?}"))?;
    let command_id = client.next_command_id();
    let last_sequence = client.last_server_sequence();
    let reply = client
        .session_mut()
        .world_context_use(&payload)
        .await
        .map_err(|error| {
            verdict::context(
                format!("W09 USE reference={reference} expected={expected:?} observed={error}"),
                error,
            )
        })?;
    let (body, _) = oteryn_protocol_oteryn::refusal_detail::split_refusal_detail(&reply.payload)
        .map_err(|error| format!("W09 USE refusal detail: {error:?}"))?;
    let (disposition, gate, _) = wire::decode_use_reward_result(body)
        .map_err(|error| format!("W09 USE decode: {error:?}"))?;
    if reply.status != CommandStatus::Accepted || disposition != wire::UseDisposition::Committed {
        evidence(&format!(
            "W09 USE refusal reference={reference} command_id={} server_sequence={} status={:?} disposition={disposition:?}",
            reply.command_id, reply.server_sequence, reply.status,
        ));
    }
    if reply.command_id != command_id
        || reply.server_sequence <= last_sequence
        || (reply.status, disposition) != expected
        || gate.is_some()
    {
        return Err(format!(
            "W09 USE reference={reference} expected={expected:?} observed={:?}/{disposition:?}",
            reply.status
        )
        .into());
    }
    Ok(reply.server_sequence)
}

fn cube_reward(
    mut expected: BTreeMap<NonZeroU32, u64>,
    actual: &BTreeMap<NonZeroU32, u64>,
    pool: &[NonZeroU32],
) -> Option<NonZeroU32> {
    let reward = pool.iter().copied().find(|reference| {
        actual.get(reference).copied().unwrap_or_default()
            == expected.get(reference).copied().unwrap_or_default() + 1
    })?;
    *expected.entry(reward).or_default() += 1;
    (expected == *actual).then_some(reward)
}

async fn collateral_custody(scope: &SeamClients<'_>) -> TestResult<Vec<String>> {
    use sqlx::Connection;
    let mut connection = sqlx::PgConnection::connect(scope.url).await?;
    let snapshot = sqlx::query_scalar(include_str!("full_row_w09_custody.sql"))
        .bind(scope.characters[0].as_slice())
        .fetch_all(&mut connection)
        .await?;
    connection.close().await?;
    Ok(snapshot)
}

async fn expected_cube_draws(
    scope: &SeamClients<'_>,
    pool: &[NonZeroU32],
) -> TestResult<Vec<NonZeroU32>> {
    use sha2::{Digest, Sha256};
    use sqlx::Connection;

    // Read only the identity of the fixture input. All outcome checks use the live inventory.
    let mut connection = sqlx::PgConnection::connect(scope.url).await?;
    let stacks: Vec<(Vec<u8>, i64)> = sqlx::query_as(
        "SELECT uuid_send(i.item_instance_id), i.quantity::bigint
         FROM game_item_container_entries e
         JOIN game_item_container_slots b USING (character_id, world_id)
         JOIN game_item_instances i ON i.item_instance_id=e.item_instance_id AND i.world_id=e.world_id
         WHERE e.character_id=encode($1,'hex')::uuid
           AND e.parent_item_instance_id=b.item_instance_id
           AND i.definition_production_key=$2 AND i.lifecycle=1
         ORDER BY e.placement_ordinal DESC
         LIMIT 5",
    )
    .bind(scope.characters[0].as_slice())
    .bind(DROME_CUBE_KEY)
    .fetch_all(&mut connection)
    .await?;
    connection.close().await?;
    if stacks.len() != 4 || stacks.iter().any(|(_, quantity)| *quantity != 1) {
        return Err(format!(
            "W09 fixture requires four single-unit Cubes in the main backpack; observed quantities {:?}",
            stacks.iter().map(|(_, quantity)| quantity).collect::<Vec<_>>()
        ).into());
    }
    let draws = stacks
        .iter()
        .map(|(source, quantity)| {
            // Independently calculate the source-unit occurrence in hotkey display order.
            let mut occurrence = b"oteryn.drome-cube.reward.v1".to_vec();
            occurrence.extend_from_slice(source);
            occurrence.extend_from_slice(&u64::try_from(*quantity)?.to_be_bytes());
            let sample = Sha256::digest(&occurrence)
                .into_iter()
                .find(|byte| *byte < 240)
                .ok_or("W09 Cube fixture draw exhausted entropy")?;
            Ok(pool[usize::from(sample % 20)])
        })
        .collect::<TestResult<Vec<_>>>()?;
    if draws.windows(2).all(|pair| pair[0] == pair[1]) {
        return Err("W09 Cube fixture draws do not distinguish a fixed reward".into());
    }
    Ok(draws)
}

async fn wait_inventory(
    client: &mut DevClientSession,
    expected: &BTreeMap<NonZeroU32, u64>,
) -> TestResult {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    while quantities(client)? != *expected {
        if tokio::time::Instant::now() >= deadline {
            return Err(format!(
                "W09 inventory mismatch: expected {expected:?}, observed {:?}",
                quantities(client)?
            )
            .into());
        }
        client.service_liveness(Duration::from_millis(50)).await?;
    }
    Ok(())
}

async fn cast_once(
    client: &mut DevClientSession,
    spell: NonZeroU32,
) -> TestResult<(u64, u64, oteryn_dev_client::CastOutcome)> {
    let command = client.next_command_id();
    let sequence = client.last_server_sequence();
    let result = client.cast_spell(spell, SpellTarget::None, false).await?;
    if result.status != CommandStatus::Accepted || result.disposition != SpellCastDisposition::Cast
    {
        evidence(&format!(
            "W09 cast refusal spell={spell} command_id={} server_sequence={} status={:?} disposition={:?}",
            result.command_id, result.result_server_sequence, result.status, result.disposition,
        ));
    }
    if result.command_id != command || result.result_server_sequence <= sequence {
        return Err(
            format!("W09 cast outcome does not match command {command}: {result:?}").into(),
        );
    }
    Ok((command, sequence, result))
}

struct PaidCast {
    command: u64,
    previous_sequence: u64,
    events: Vec<SessionEvent>,
}

async fn cast_paid(
    client: &mut DevClientSession,
    spell: NonZeroU32,
    mana_cost: u32,
) -> TestResult<PaidCast> {
    let before_sequence = client.last_server_sequence();
    let mut before = client
        .actor_vitals()
        .copied()
        .ok_or("W09 caster vitals missing")?;
    let (command, previous_sequence, cast) = cast_once(client, spell).await?;
    let events = client.take_events();
    // The transport can deliver a regeneration frame before the cast result.
    // Use that exact wire state when it is the immediate predecessor of the debit.
    let prior = events
        .iter()
        .filter_map(|event| match event {
            SessionEvent::ActorVitals(delta)
                if delta.server_sequence > before_sequence
                    && delta.server_sequence < cast.result_server_sequence =>
            {
                Some(delta)
            }
            _ => None,
        })
        .max_by_key(|delta| delta.server_sequence);
    if let Some(delta) = prior {
        if cast
            .actor_vitals_delta
            .as_ref()
            .map(|debit| debit.base_revision)
            != Some(delta.new_revision)
        {
            return Err("W09 pre-cast vitals revision does not precede the debit".into());
        }
        before = delta.value;
        evidence(&format!(
            "W09_CHECK cast-prestate command={} sequence={} revision={} mana={}",
            cast.command_id, delta.server_sequence, delta.new_revision, before.mana
        ));
    }
    let expected_mana = before
        .mana
        .checked_sub(mana_cost)
        .ok_or("W09 insufficient mana for cooldown probe")?;
    if cast.status != CommandStatus::Accepted
        || cast.disposition != SpellCastDisposition::Cast
        || cast
            .actor_vitals_delta
            .as_ref()
            .map(|delta| delta.value.mana)
            != Some(expected_mana)
    {
        return Err(format!(
            "W09 spell {spell} did not spend {mana_cost} mana: before={before:?} cast={cast:?}"
        )
        .into());
    }
    Ok(PaidCast {
        command,
        previous_sequence,
        events,
    })
}

fn log_field<'a>(line: &'a str, key: &str) -> Option<&'a str> {
    line.split_ascii_whitespace()
        .filter_map(|word| word.split_once('='))
        .find_map(|(name, value)| (name == key).then_some(value))
}

fn log_number(line: &str, field: &str) -> TestResult<u64> {
    Ok(log_field(line, field)
        .ok_or_else(|| format!("W09 cooldown publication omitted {field}: {line}"))?
        .parse()?)
}

struct CooldownPublication<'a> {
    session: &'a str,
    generation: u64,
    command: u64,
    sequence: u64,
}

impl CooldownPublication<'_> {
    fn matches(&self, line: &str) -> bool {
        log_field(line, "event") == Some("cooldown_publication")
            && log_field(line, "session") == Some(self.session)
            && log_number(line, "generation").ok() == Some(self.generation)
            && log_number(line, "command_id").ok() == Some(self.command)
            && log_number(line, "server_sequence").ok() == Some(self.sequence)
    }
}

async fn assert_cast_cooldowns(
    client: &mut DevClientSession,
    spell: NonZeroU32,
    spell_ms: u64,
    stance: bool,
    mut cast: PaidCast,
) -> TestResult<([ActorCooldown; 2], u64)> {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    let session = uuid_text(client.join_snapshot().game_session_id.as_bytes());
    let generation = client.session_mut().connection_generation();
    loop {
        cast.events.extend(client.take_events());
        for event in std::mem::take(&mut cast.events) {
            let SessionEvent::ActorCooldowns(frame) = event else {
                continue;
            };
            if frame.server_sequence <= cast.previous_sequence {
                continue;
            }
            let identity = CooldownPublication {
                session: &session,
                generation,
                command: cast.command,
                sequence: frame.server_sequence,
            };
            let trace = std::fs::read_to_string(required("NODE_BOOT_CAST_EVIDENCE_LOG")?)?;
            let lines: Vec<_> = trace
                .lines()
                .filter(|line| identity.matches(line))
                .collect();
            if lines.is_empty() {
                return Err(format!(
                    "W09 missing Server clock trace command={} sequence={}",
                    cast.command, frame.server_sequence
                )
                .into());
            }
            let mut expected = vec![
                (ActorCooldownKind::Spell, spell.get(), spell_ms),
                (ActorCooldownKind::Group, 3, 2_000),
            ];
            if stance {
                expected.push((ActorCooldownKind::Group, 9, spell_ms));
            }
            if frame.value.snapshot
                || frame.value.server_now_ms != 0
                || lines.len() != expected.len()
                || frame.value.entries.len() != expected.len()
            {
                return Err(format!(
                    "W09 sparse cooldown frame or trace count mismatch: {frame:?} {lines:?}"
                )
                .into());
            }
            let commit = log_number(lines[0], "commit_clock_us")?;
            let publication = log_number(lines[0], "publication_clock_us")?;
            if publication < commit {
                return Err("W09 Server published before cooldown commit".into());
            }
            let mut absolute = Vec::with_capacity(expected.len());
            for ((kind, id, duration_ms), entry) in expected.into_iter().zip(&frame.value.entries) {
                let field = match kind {
                    ActorCooldownKind::Spell => "spell_deadline_us",
                    ActorCooldownKind::Group => "group_deadline_us",
                };
                let mut source = lines.iter().filter(|line| {
                    log_field(line, field).is_some()
                        && log_number(line, "cooldown_id").ok() == Some(u64::from(id))
                });
                let line = *source
                    .next()
                    .ok_or("W09 missing exact cooldown slot trace")?;
                let expiry = log_number(line, field)?;
                if source.next().is_some()
                    || log_number(line, "commit_clock_us")? != commit
                    || log_number(line, "publication_clock_us")? != publication
                    || expiry.checked_sub(commit) != duration_ms.checked_mul(1_000)
                    || entry.kind != kind
                    || entry.id != id
                    || entry.expires_at_ms != expiry.saturating_sub(publication).div_ceil(1_000)
                {
                    return Err(format!("W09 cooldown value diverged: {entry:?} {line}").into());
                }
                absolute.push(ActorCooldown {
                    kind,
                    id,
                    expires_at_ms: expiry.div_ceil(1_000),
                });
                evidence(&format!("W09_CLOCK {line}"));
            }
            let [spell_entry, support, ..] = absolute.as_slice() else {
                return Err("W09 cooldowns did not include spell and Support".into());
            };
            return Ok(([*spell_entry, *support], commit));
        }
        if tokio::time::Instant::now() >= deadline {
            return Err(format!(
                "W09 cooldown update missing through sequence={}",
                client.last_server_sequence()
            )
            .into());
        }
        client.service_liveness(Duration::from_millis(50)).await?;
    }
}

async fn reconnect_cooldowns(
    client: DevClientSession,
    scope: &SeamClients<'_>,
    expected: [ActorCooldown; 2],
) -> TestResult<DevClientSession> {
    let session = client.join_snapshot().game_session_id;
    let sequence = client.last_server_sequence();
    let next_command = client.next_command_id();
    let generation = platform_generation(scope.descriptor, &scope.accounts[0]).await?;
    let (nonce, _) = fresh_grant_material(0xd2)?;
    let previous = client.disconnect();
    // Silent closes become reconnectable after the server liveness window.
    let deadline = tokio::time::Instant::now() + Duration::from_secs(40);
    while !matches!(
        session_loss_row(scope.url, *session.as_bytes()).await?,
        Some((1, _, _))
    ) {
        if tokio::time::Instant::now() >= deadline {
            return Err("W09 transport never became reconnectable".into());
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    let credential = sign_recovery(
        scope.recovery,
        &scope.accounts[0],
        &scope.characters[0],
        &scope.world,
        generation,
        now_seconds()?,
        nonce,
    );
    let mut resumed = oteryn_dev_client::resume_session(
        oteryn_dev_client::RecoveryTransport {
            address: scope.address,
            server_name: "localhost",
            root_certificate: scope.certificate,
            deadline: Duration::from_secs(20),
        },
        previous,
        oteryn_dev_client::Recovery {
            reconnect_material: credential.as_bytes(),
            schema_revision: 1,
            client_build_id: "oteryn-dev-client/world-qualification",
            deadline: Duration::from_secs(20),
            appearance_items: None,
        },
    )
    .await?;
    let resumed_sequence = resumed.last_server_sequence();
    let resumed_next_command = resumed.next_command_id();
    let resumed_session = resumed.join_snapshot().game_session_id;
    let continuity = format!(
        "original_session={session:?} resumed_session={resumed_session:?} original_sequence={sequence} resumed_sequence={resumed_sequence} original_next_command={next_command} resumed_next_command={resumed_next_command}"
    );
    let cooldowns = resumed
        .session_mut()
        .gated_snapshot(presentation::STATE_DOMAIN_ACTOR_COOLDOWNS)
        .ok_or("W09 reconnect omitted ACTOR_COOLDOWNS")
        .and_then(|snapshot| {
            presentation::decode_actor_cooldowns(&snapshot.payload)
                .map_err(|_| "W09 reconnect sent malformed ACTOR_COOLDOWNS")
        })
        .map_err(|error| format!("{error} {continuity}"))?;
    let active: Vec<_> = expected
        .into_iter()
        .filter(|entry| entry.expires_at_ms > cooldowns.server_now_ms)
        .collect();
    // FND-04B allows a resume snapshot at the retained sequence when no new frame was sent.
    if resumed_session != session
        || resumed_sequence < sequence
        || resumed_next_command != next_command
        || !active
            .iter()
            .any(|entry| entry.kind == ActorCooldownKind::Spell)
        || cooldowns.entries != active
    {
        return Err(format!(
            "W09 reconnect cooldown replay diverged {continuity} frame={cooldowns:?} expected={active:?}"
        ).into());
    }
    evidence(&format!(
        "W09_CHECK cooldown-reconnect {continuity} spell-deadline=preserved"
    ));
    Ok(resumed)
}

async fn assert_cooling_down(
    client: &mut DevClientSession,
    spell: NonZeroU32,
    expected: &BTreeMap<NonZeroU32, u64>,
) -> TestResult {
    let before = client
        .actor_vitals()
        .copied()
        .ok_or("W09 caster vitals missing")?;
    let (command_id, sequence, blocked) = cast_once(client, spell).await?;
    if blocked.status != CommandStatus::Accepted
        || blocked.disposition != SpellCastDisposition::CoolingDown
        || blocked.command_id != command_id
        || blocked.result_server_sequence <= sequence
        || command_id.checked_add(1) != Some(client.next_command_id())
        || blocked.actor_vitals_delta.is_some()
        || client.actor_vitals().copied() != Some(before)
        || &quantities(client)? != expected
    {
        return Err(format!(
            "W09 Conjure cooldown refusal failed after command={command_id} sequence={sequence}: {blocked:?}"
        )
        .into());
    }
    Ok(())
}

async fn connect_w09_character(scope: &SeamClients<'_>) -> TestResult<DevClientSession> {
    let mut capabilities = oteryn_dev_client::CLIENT_SUPPORTED_CAPABILITIES.to_vec();
    capabilities.push(wire::CAPABILITY_GAMEPLAY_OCCURRENCES_V1);
    capabilities.sort_unstable();
    // The client offers it by default now; a repeated id is an invalid capability set.
    capabilities.dedup();
    let client = connect_character_with_capabilities(scope, 0xd2, 0, &capabilities).await?;
    if !client
        .selected_capabilities()
        .contains(&wire::CAPABILITY_GAMEPLAY_OCCURRENCES_V1)
    {
        return Err("W09 admission did not select the Gift activation query capability".into());
    }
    Ok(client)
}

async fn journey(clients: &SeamClients<'_>) -> TestResult {
    let cube_id = character_prep::item_id(DROME_CUBE_KEY)?;
    let aid_id = Concoction::KooldownAid.item_id();
    let index = provisioning::item_index()?;
    let crystal_coin = provisioning::item_reference(&index, 3043)?;
    let cube = provisioning::item_reference(&index, cube_id)?;
    let aid = provisioning::item_reference(&index, aid_id)?;
    // Global pool: https://www.tibiawiki.com.br/wiki/Drome_Cube.
    // Item IDs for those twenty names: Crystal 201189f8, data/scripts/actions/items/drome_cube.lua.
    let pool = (36723..=36742)
        .map(|id| provisioning::item_reference(&index, id))
        .collect::<TestResult<Vec<_>>>()?;
    let dedicated = character_prep::dedicated_character(clients, "NODE_BOOT_W09_ACCOUNT").await?;
    let scope = dedicated.clients(clients);
    let mut client = connect_w09_character(&scope).await?;
    let mut expected = quantities(&client)?;
    if expected.contains_key(&cube) || expected.contains_key(&aid) {
        return Err("W09 requires a fresh dedicated character".into());
    }
    let preparation_session = client.join_snapshot().game_session_id;
    character_prep::declare_seeded(
        "W09.full",
        "level-300 Premium Master Sorcerer, four Drome Cubes and two Kooldown Aids",
        "ordinary leveling exceeds the row budget and the inputs have no authored acquisition route",
    );
    request_fixture_control(
        uuid_text(preparation_session.as_bytes()),
        "--profile",
        "w09-aid-audit".to_owned(),
    )
    .await?;
    evidence("FIXTURE row=W09.full input=character-level vocation=sorcerer level=300");
    use_item(
        &mut client,
        aid,
        (CommandStatus::Accepted, wire::UseDisposition::NothingToUse),
    )
    .await?;
    if quantities(&client)? != expected {
        return Err("W09 missing Aid refusal changed inventory".into());
    }
    character_prep::grant_items(&client, &[(cube_id, 4), (aid_id, 2), (3043, 2)]).await?;
    evidence(&format!(
        "FIXTURE row=W09.full input=items cube_id={cube_id} cubes=4 aid_id={aid_id} aids=2 crystal_coins=2"
    ));
    harness_support::asserted_logout(&mut client, scope.url).await?;
    let mut client = connect_w09_character(&scope).await?;
    if client.join_snapshot().game_session_id == preparation_session {
        return Err("W09 preparation reused its original session".into());
    }
    expected.extend([(cube, 4), (aid, 2)]);
    let mut funded = expected.clone();
    *funded.entry(crystal_coin).or_default() += 2;
    if quantities(&client)? != funded {
        return Err(
            "W09 fresh admission did not preserve the exact promotion funds and items".into(),
        );
    }
    let (initial_entitlement, initial_revision) =
        platform_premium_evidence(&scope, &mut client, None).await?;
    let level = full_e2ef7::player_level(&mut client).await?;
    let vitals = client.actor_vitals().ok_or("W09 seeded vitals missing")?;
    if (level, vitals.max_health, vitals.max_mana) != (300, 1645, 8850) {
        return Err(format!(
            "W09 expected level-300 vitals 1645/8850: level={level} vitals={vitals:?}"
        )
        .into());
    }
    let bytes = std::fs::read(required("NODE_BOOT_WORLD_BUNDLE")?)?;
    let metadata = crate::qualification::client_world::served_walk(&bytes)?;
    let pin = serde_json::from_slice(&std::fs::read(required("NODE_BOOT_WORLD_PIN")?)?)?;
    let world = load_world(
        bytes,
        &pin,
        WorldId::decode(&scope.world)?,
        ChannelId::decode(&scope.channel)?,
    )?;
    if tile(client.world_spatial().actor_position)? != CAST_TILE {
        return Err("W09 admission was not at the planned casting tile".into());
    }
    let king = metadata
        .npcs
        .npcs
        .iter()
        .find(|npc| npc.key == "oteryn:npc.king_tibianus")
        .ok_or("W09 compiled King Tibianus absent")?;
    let placement = king
        .placements
        .first()
        .ok_or("W09 compiled King Tibianus placement absent")?;
    let king_tile = TilePos {
        x: placement.x,
        y: placement.y,
        floor: placement.floor,
    };
    if king_tile.x != CASTLE_AUDIENCE.x
        || king_tile.y.checked_add(1) != Some(CASTLE_AUDIENCE.y)
        || king_tile.floor != CASTLE_AUDIENCE.floor
    {
        return Err("W09 King Tibianus placement differs from the planned audience tile".into());
    }
    let capabilities = client.selected_capabilities().to_vec();
    let mut capacity = admission_route_capacity(&capabilities, client.take_events())?;
    walk_castle_floor(&mut client, world, CASTLE_DOOR_OUTSIDE).await?;
    toggle_castle_door(&mut client, world, 1632, 0).await?;
    checked_castle_step(&mut client, StepDirection::North, CASTLE_DOOR).await?;
    checked_castle_step(&mut client, StepDirection::North, CASTLE_DOOR_INSIDE).await?;
    walk_castle_floor(&mut client, world, CASTLE_STAIR_FOOT).await?;
    cross_castle_stair(
        &mut client,
        world,
        StepDirection::North,
        CASTLE_STAIR_FOOT,
        CASTLE_STAIR_HEAD,
    )
    .await?;
    walk_castle_floor(&mut client, world, CASTLE_AUDIENCE).await?;
    let king = npc_lookup::live_npc(&mut client, world, king).await?;
    let before = carried_gold(&mut client).await?;
    // Global Hail King transcript: https://www.tibiawiki.com.br/wiki/King_Tibianus
    talk_once(
        &mut client,
        king,
        "Hail King!",
        "I greet thee, my loyal subject.",
    )
    .await?;
    talk_once(
        &mut client,
        king,
        "promotion",
        "Do you want to be promoted for 20000 gold coins?",
    )
    .await?;
    // `talk_once` has compared the id with the command that it sent last.
    let promotion = talk_once(&mut client, king, "yes", "You are now promoted.").await?;
    let mut promotion_weight = Some(harness_support::CapacityChange::from_gated_command(
        &promotion,
        promotion.command_id,
        -20,
    )?);
    let after = carried_gold(&mut client).await?;
    if before.checked_sub(after) != Some(20_000) {
        return Err(format!("W09 promotion fee mismatch: {before} -> {after}").into());
    }
    wait_inventory(&mut client, &expected).await?;
    let capacity_deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    loop {
        for event in client.take_events() {
            match event {
                SessionEvent::Inventory(delta) if Some(&delta.value) == client.inventory() => {}
                SessionEvent::InventoryCapacity(delta) => {
                    capacity.observe_capacity(
                        delta.value,
                        delta.server_sequence,
                        &mut promotion_weight,
                    )?;
                }
                SessionEvent::NpcConversation(_) => {}
                event => check_route_events(std::iter::once(event))?,
            }
        }
        if promotion_weight.is_none() {
            break;
        }
        if tokio::time::Instant::now() >= capacity_deadline {
            return Err("W09 promotion did not publish the committed capacity change".into());
        }
        client.service_liveness(Duration::from_millis(50)).await?;
    }
    walk_castle_floor(&mut client, world, CASTLE_STAIR_HEAD).await?;
    cross_castle_stair(
        &mut client,
        world,
        StepDirection::South,
        CASTLE_STAIR_HEAD,
        CASTLE_STAIR_FOOT,
    )
    .await?;
    walk_castle_floor(&mut client, world, CASTLE_DOOR_INSIDE).await?;
    checked_castle_step(&mut client, StepDirection::South, CASTLE_DOOR).await?;
    checked_castle_step(&mut client, StepDirection::South, CASTLE_DOOR_OUTSIDE).await?;
    toggle_castle_door(&mut client, world, 1633, 1).await?;
    walk_castle_floor(&mut client, world, CAST_TILE).await?;
    check_route_events(client.take_events())?;
    if quantities(&client)? != expected {
        return Err("W09 walking changed the exact inventory after promotion".into());
    }

    let collateral_before = collateral_custody(&scope).await?;
    if collateral_before.is_empty() {
        return Err("W09 durable custody omitted the main backpack".into());
    }

    // Global Gift of Life requires a level-300 character and a 250-point green allocation.
    // https://tibia.fandom.com/wiki/Gift_of_Life
    use oteryn_protocol_oteryn::wheel;
    let mut points = [0; 36];
    points[14] = 50;
    points[8] = 75;
    points[13] = 75;
    points[7] = 50;
    let allocation = wheel::WheelAllocationRequest {
        action: 1,
        occurrence: [0x09, 0, 0, 0, 0, 0, 0x70, 0, 0x80, 0, 0, 0, 0, 0, 0, 1],
        expected_revision: 0,
        points,
        vessels: None,
    };
    let payload = wheel::encode_wheel_request(&allocation)
        .map_err(|error| format!("W09 Wheel fixture encoding: {error:?}"))?;
    let reply = client
        .session_mut()
        .settled_reply(
            wheel::CAPABILITY_WHEEL_ALLOCATION_V1,
            wheel::COMMAND_TYPE_WHEEL_ALLOCATION,
            &payload,
        )
        .await?;
    if reply.status != CommandStatus::Accepted {
        return Err(format!(
            "W09 Wheel fixture refused: command_type={} status={:?} payload_len={} payload={}",
            wheel::COMMAND_TYPE_WHEEL_ALLOCATION,
            reply.status,
            reply.payload.len(),
            super::client_row_p20::hex(&reply.payload)
        )
        .into());
    }
    let saved = wheel::decode_wheel_reply(&reply.payload)
        .map_err(|error| format!("W09 Wheel fixture reply: {error:?}"))?;
    if saved.refused || saved.revision != 1 || saved.points != points {
        return Err(format!("W09 Gift of Life allocation failed: {saved:?}").into());
    }
    if gift_remaining_ms(&mut client, None).await? != 0
        || gift_activation(&mut client).await?.is_some()
    {
        return Err("W09 Gift of Life must begin unactivated".into());
    }

    let expected_draws = expected_cube_draws(&scope, &pool).await?;
    let committed = (CommandStatus::Accepted, wire::UseDisposition::Committed);
    let missing = (CommandStatus::Accepted, wire::UseDisposition::NothingToUse);
    let book = native_spell_book()?;
    let spell = crate::qualification::client_spell_journey::spell_index(book, "exevo gran mort")?;
    let natural_cooldown = Duration::from_micros(
        book.indexed(spell)
            .ok_or("W09 Conjure Wand of Darkness missing from native book")?
            .cooldown_micros,
    );
    // Global: https://www.tibiawiki.com.br/wiki/Conjure_Wand_of_Darkness
    if natural_cooldown != Duration::from_secs(1800) {
        return Err(format!("W09 unexpected donor spell cooldown: {natural_cooldown:?}").into());
    }
    let wand = provisioning::item_reference(&index, 25760)?;
    if expected.contains_key(&wand)
        || !client
            .inventory()
            .is_some_and(|inventory| inventory.main_backpack.is_some())
    {
        return Err("W09 requires a main backpack with no Wand of Darkness".into());
    }
    let capture_dir = std::path::PathBuf::from(required("E2E_ALL_CAPTURE_DIR")?);
    client.take_events();
    let conjure_session = client.join_snapshot().game_session_id;
    let (cast, conjure_capture) = oteryn_dev_client::capture_qualification_exchange(async {
        let events = cast_paid(&mut client, spell, 250).await?;
        assert_cast_cooldowns(&mut client, spell, 1_800_000, false, events).await
    })
    .await;
    let (cooldowns, first_commit) = cast?;
    *expected.entry(wand).or_default() += 1;
    wait_inventory(&mut client, &expected).await?;
    let mut client = reconnect_cooldowns(client, &scope, cooldowns).await?;
    if quantities(&client)? != expected {
        return Err("W09 reconnect changed the first conjure inventory".into());
    }
    platform_premium_evidence(
        &scope,
        &mut client,
        Some((&initial_entitlement, initial_revision)),
    )
    .await?;
    assert_cooling_down(&mut client, spell, &expected).await?;
    let gift_before = gift_remaining_ms(&mut client, Some("before")).await?;
    if gift_before == 0 || gift_activation(&mut client).await?.is_none() {
        return Err("W09 Gift of Life did not activate through live gameplay".into());
    }
    // Global: https://www.tibiawiki.com.br/wiki/Master_of_Thunder.
    // Its 30-second stance group survives the live command latency.
    let stance = crate::qualification::client_spell_journey::spell_index(book, "uteta vis")?;
    client.take_events();
    let (cast, stance_capture) = oteryn_dev_client::capture_qualification_exchange(async {
        let events = cast_paid(&mut client, stance, 400).await?;
        assert_cast_cooldowns(&mut client, stance, 30_000, true, events).await
    })
    .await;
    let ([stance_spell, support], stance_commit) = cast?;
    let stance_group = ActorCooldown {
        kind: ActorCooldownKind::Group,
        id: 9,
        expires_at_ms: stance_spell.expires_at_ms,
    };
    let mut reset_prestate = [cooldowns[0], stance_spell, support, stance_group];
    reset_prestate.sort_by_key(|entry| (entry.kind, entry.id));
    client.take_events();
    let aid_session = uuid_text(client.join_snapshot().game_session_id.as_bytes());
    let aid_generation = client.session_mut().connection_generation();
    let aid_command = client.next_command_id();
    let before_aid = client.last_server_sequence();
    let (reset, capture) = oteryn_dev_client::capture_qualification_exchange(async {
        let aid_result_sequence = use_item(&mut client, aid, committed).await?;
        let trace = std::fs::read_to_string(required("NODE_BOOT_CAST_EVIDENCE_LOG")?)?;
        let mut receipts = trace.lines().filter(|line| {
            log_field(line, "event") == Some("kooldown_aid_receipt")
                && log_field(line, "session") == Some(&aid_session)
                && log_number(line, "command").ok() == Some(aid_command)
        });
        let receipt = receipts.next().ok_or("W09 committed Aid receipt trace missing")?;
        if receipts.next().is_some() {
            return Err("W09 duplicate Aid receipt trace".into());
        }
        let commit = log_number(receipt, "commit_us")?;
        let support_deadline = log_number(receipt, "support_deadline_us")?;
        if stance_commit.checked_add(2_000_000) != Some(support_deadline) {
            return Err("W09 Aid receipt Support deadline differs from cast".into());
        }
        if commit >= support_deadline {
            return Err("W09 Aid must clear Support strictly before its natural deadline".into());
        }
        let expected_clear: Vec<_> = reset_prestate.iter()
            .map(|entry| ActorCooldown { expires_at_ms: 0, ..*entry })
            .collect();
        if commit >= first_commit.checked_add(1_800_000_000).ok_or("W09 spell expiry overflow")?
            || commit >= stance_commit.checked_add(30_000_000).ok_or("W09 stance expiry overflow")?
        {
            return Err("W09 Aid was used after a cooldown had naturally cleared".into());
        }
        let reset_until = tokio::time::Instant::now() + Duration::from_secs(5);
        let mut saw_reset = false;
        let mut clearance = None;
        loop {
            for event in client.take_events() {
                match event {
                    SessionEvent::ActorCooldowns(frame) if frame.server_sequence > before_aid => {
                        let identity = CooldownPublication {
                            session: &aid_session,
                            generation: aid_generation,
                            command: aid_command,
                            sequence: frame.server_sequence,
                        };
                        let trace = std::fs::read_to_string(required("NODE_BOOT_CAST_EVIDENCE_LOG")?)?;
                        let lines: Vec<_> = trace.lines().filter(|line| identity.matches(line)).collect();
                        if lines.len() != expected_clear.len() || frame.value.snapshot
                            || frame.value.server_now_ms != 0 || frame.value.entries != expected_clear
                        {
                            return Err(format!("W09 Aid clearance mismatch: {frame:?} expected={expected_clear:?} traces={lines:?}").into());
                        }
                        let publication = log_number(lines[0], "publication_clock_us")?;
                        if publication < commit {
                            return Err("W09 Aid was published before commit".into());
                        }
                        for entry in &expected_clear {
                            let field = match entry.kind {
                                ActorCooldownKind::Spell => "spell_deadline_us",
                                ActorCooldownKind::Group => "group_deadline_us",
                            };
                            let mut matches = lines.iter().filter(|line| {
                                log_field(line, field).is_some()
                                    && log_number(line, "cooldown_id").ok() == Some(u64::from(entry.id))
                            });
                            let line = *matches.next().ok_or("W09 Aid clearance trace omitted a slot")?;
                            if matches.next().is_some() || log_number(line, field)? != commit
                                || log_number(line, "commit_clock_us")? != commit
                                || log_number(line, "publication_clock_us")? != publication
                            {
                                return Err(format!("W09 Aid clearance trace diverged: {line}").into());
                            }
                            evidence(&format!("W09_CLOCK {line}"));
                        }
                        if clearance.replace((frame.server_sequence, publication)).is_some() {
                            return Err("W09 duplicate Aid clearance frame".into());
                        }
                    }
                    SessionEvent::TutorialNotice(delta)
                        if delta.server_sequence > aid_result_sequence && matches!(&delta.value,
                            TutorialNotice::StatusText(text) if text == RESET_NOTICE) =>
                    {
                        if saw_reset {
                            return Err("W09 duplicate Aid notice".into());
                        }
                        saw_reset = true;
                    }
                    _ => {}
                }
            }
            if let Some((sequence, publication)) = clearance && saw_reset {
                return Ok::<_, Box<dyn std::error::Error>>((commit, support_deadline, sequence, publication));
            }
            if tokio::time::Instant::now() >= reset_until {
                return Err("W09 missing Aid clearance or notice".into());
            }
            client.service_liveness(Duration::from_millis(50)).await?;
        }
    }).await;
    let (commit, support_deadline, sequence, publication) = reset?;
    // The recast has to land inside the two-second Support group, so the capture
    // files are written only after it.
    let cast_events = cast_paid(&mut client, stance, 400).await?;
    let ([new_stance, _], stance_recast_commit) =
        assert_cast_cooldowns(&mut client, stance, 30_000, true, cast_events).await?;
    if !active_support_until(commit, stance_recast_commit, support_deadline) {
        return Err(format!("W09 stance recast {stance_recast_commit} did not precede original Support deadline {support_deadline} after Aid {commit}").into());
    }
    let receipt = format!(
        "{commit} {support_deadline} {publication} {aid_generation} {aid_command} {sequence}"
    );
    for (file, bytes) in [
        ("w09-conjure-server.bin", conjure_capture.inbound.as_slice()),
        ("w09-stance-server.bin", stance_capture.inbound.as_slice()),
        (
            "w09-conjure-client.bin",
            conjure_capture.outbound.as_slice(),
        ),
        (
            "w09-conjure-session.bin",
            conjure_session.as_bytes().as_slice(),
        ),
        ("w09-stance-client.bin", stance_capture.outbound.as_slice()),
        ("w09-aid-receipt.txt", receipt.as_bytes()),
        ("w09-aid-server.bin", capture.inbound.as_slice()),
        ("w09-aid-client.bin", capture.outbound.as_slice()),
        (
            "w09-aid-session.bin",
            client.join_snapshot().game_session_id.as_bytes().as_slice(),
        ),
    ] {
        use std::io::Write;
        std::fs::File::create_new(capture_dir.join(file))?.write_all(bytes)?;
    }
    expected.insert(aid, 1);
    wait_inventory(&mut client, &expected).await?;
    let gift_after = gift_remaining_ms(&mut client, Some("after")).await?;
    if gift_after != gift_before {
        return Err(format!(
            "W09 Aid changed the paused Gift timer: {gift_before} -> {gift_after} ms"
        )
        .into());
    }
    evidence(&format!(
        "W09_CHECK aid-debit=one gift-before-ms={gift_before} gift-after-ms={gift_after}"
    ));

    let support_end = tokio::time::Instant::now() + Duration::from_secs(2);
    while tokio::time::Instant::now() < support_end {
        client.service_liveness(Duration::from_millis(50)).await?;
    }
    let cast_events = cast_paid(&mut client, spell, 250).await?;
    let ([new_conjure, new_support], second_commit) =
        assert_cast_cooldowns(&mut client, spell, 1_800_000, false, cast_events).await?;
    let mut durable_cooldowns = [
        new_conjure,
        new_stance,
        new_support,
        ActorCooldown {
            expires_at_ms: new_stance.expires_at_ms,
            ..stance_group
        },
    ];
    durable_cooldowns.sort_by_key(|entry| (entry.kind, entry.id));
    let original_deadline = first_commit
        .checked_add(u64::try_from(natural_cooldown.as_micros())?)
        .ok_or("W09 Conjure deadline overflow")?;
    evidence(&format!(
        "W09_SECOND_CAST commit_clock_us={second_commit} original_spell_deadline_us={original_deadline} before_deadline={}",
        second_commit < original_deadline
    ));
    let recast_support_deadline = stance_recast_commit
        .checked_add(2_000_000)
        .ok_or("W09 Support deadline overflow")?;
    if second_commit < recast_support_deadline || second_commit >= original_deadline {
        return Err(
            "W09 Conjure Wand of Darkness recast did not precede natural cooldown expiry".into(),
        );
    }
    *expected.entry(wand).or_default() += 1;
    wait_inventory(&mut client, &expected).await?;
    for (offset, reward) in expected_draws.into_iter().enumerate() {
        use_item(&mut client, cube, committed).await?;
        let remaining = 3 - u64::try_from(offset)?;
        if remaining == 0 {
            expected.remove(&cube);
        } else {
            expected.insert(cube, remaining);
        }
        let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
        loop {
            let actual = quantities(&client)?;
            if cube_reward(expected.clone(), &actual, &[reward]) == Some(reward) {
                expected = actual;
                break;
            }
            if tokio::time::Instant::now() >= deadline {
                return Err(format!(
                    "W09 Cube draw {offset} expected one reward ref={reward} with {remaining} Cubes left"
                ).into());
            }
            client.service_liveness(Duration::from_millis(50)).await?;
        }
        evidence(&format!(
            "W09_CHECK cube-draw={offset} reward-ref={reward} remaining={remaining}"
        ));
    }
    let settled = expected;
    let used_session = client.join_snapshot().game_session_id;
    logout_with_custody(&mut client, &scope, &collateral_before).await?;
    let mut fresh = connect_w09_character(&scope).await?;
    if fresh.join_snapshot().game_session_id == used_session {
        return Err("W09 durable verification reused the USE session".into());
    }
    if quantities(&fresh)? != settled {
        return Err("W09 fresh admission did not serve the settled inventory".into());
    }
    if gift_remaining_ms(&mut fresh, Some("relog")).await? != gift_after {
        return Err("W09 fresh admission changed the persisted Gift of Life remainder".into());
    }
    evidence(&format!(
        "W09_CHECK gift-stage=1 paused-and-persisted-ms={gift_after}"
    ));
    use_item(&mut fresh, cube, missing).await?;
    if quantities(&fresh)? != settled {
        return Err("W09 missing Cube refusal changed inventory".into());
    }
    fresh.take_events();
    let reuse_session = uuid_text(fresh.join_snapshot().game_session_id.as_bytes());
    let reuse_command = fresh.next_command_id();
    let maximum_remainder = aid_daily_remainder(&scope).await?;
    let reuse_result_sequence = use_item(
        &mut fresh,
        aid,
        (CommandStatus::Accepted, wire::UseDisposition::Exhausted),
    )
    .await?;
    let minimum_remainder = aid_daily_remainder(&scope).await?;
    if quantities(&fresh)? != settled {
        return Err("W09 refused Kooldown Aid consumed the second unit".into());
    }
    let until = tokio::time::Instant::now() + Duration::from_secs(5);
    loop {
        let events = fresh.take_events();
        let remaining = events.iter().find_map(|event| {
            let SessionEvent::TutorialNotice(delta) = event else {
                return None;
            };
            let TutorialNotice::StatusText(text) = &delta.value else {
                return None;
            };
            if delta.server_sequence <= reuse_result_sequence {
                return None;
            }
            let (seconds, unit) = text
                .strip_prefix("Kooldown Aid can be used again in ")?
                .split_once(' ')?;
            let seconds = seconds.parse::<u64>().ok()?;
            (unit == if seconds == 1 { "second." } else { "seconds." }).then_some(seconds)
        });
        if let Some(seconds) = remaining {
            let trace = std::fs::read_to_string(required("NODE_BOOT_CAST_EVIDENCE_LOG")?)?;
            let mut refusals = trace.lines().filter(|line| {
                log_field(line, "event") == Some("kooldown_aid_exhausted")
                    && log_field(line, "session") == Some(&reuse_session)
                    && log_number(line, "command").ok() == Some(reuse_command)
            });
            let refusal = refusals
                .next()
                .ok_or("W09 Aid reuse refusal trace missing")?;
            if refusals.next().is_some() {
                return Err("W09 duplicate Aid reuse refusal trace".into());
            }
            let remaining_ms = log_number(refusal, "remaining_ms")?;
            if !daily_remainder_matches(seconds, remaining_ms, minimum_remainder, maximum_remainder)
            {
                return Err(format!(
                    "W09 Aid reported {seconds}s for server remainder {remaining_ms}ms"
                )
                .into());
            }
            evidence(&format!(
                "W09_CHECK cooldown-aid-reuse remaining_seconds={seconds} {refusal}"
            ));
            break;
        }
        if tokio::time::Instant::now() >= until {
            return Err(format!(
                "W09 missing remaining-time notice after sequence={}",
                fresh.last_server_sequence()
            )
            .into());
        }
        fresh.service_liveness(Duration::from_millis(50)).await?;
    }
    let refused_session = fresh.join_snapshot().game_session_id;
    let (entitlement, revision) = platform_premium_evidence(&scope, &mut fresh, None).await?;
    if entitlement != initial_entitlement {
        return Err("W09 Premium entitlement changed before the final relog".into());
    }
    logout_with_custody(&mut fresh, &scope, &collateral_before).await?;
    let mut verified = connect_w09_character(&scope).await?;
    if verified.join_snapshot().game_session_id == refused_session
        || quantities(&verified)? != settled
    {
        return Err("W09 fresh admission did not preserve inventory through both refusals".into());
    }
    let sequence = verified.last_server_sequence();
    let cooldowns = verified
        .session_mut()
        .gated_snapshot(presentation::STATE_DOMAIN_ACTOR_COOLDOWNS)
        .ok_or("W09 full relog omitted ACTOR_COOLDOWNS")
        .and_then(|snapshot| {
            presentation::decode_actor_cooldowns(&snapshot.payload)
                .map_err(|_| "W09 full relog sent malformed ACTOR_COOLDOWNS")
        })?;
    let snapshot_session = uuid_text(verified.join_snapshot().game_session_id.as_bytes());
    let trace = std::fs::read_to_string(required("NODE_BOOT_CAST_EVIDENCE_LOG")?)?;
    let mut snapshots = trace.lines().filter(|line| {
        log_field(line, "event") == Some("actor_cooldown_snapshot_clock")
            && log_field(line, "session") == Some(&snapshot_session)
    });
    let clock_us = log_number(
        snapshots
            .next()
            .ok_or("W09 admission snapshot clock evidence missing")?,
        "clock_us",
    )?;
    if snapshots.next().is_some() || cooldowns.server_now_ms != clock_us / 1000 {
        return Err("W09 admission cooldown snapshot clock disagreed with server evidence".into());
    }
    let active: Vec<_> = durable_cooldowns
        .into_iter()
        .filter(|entry| entry.expires_at_ms > clock_us / 1000)
        .collect();
    if !active
        .iter()
        .any(|entry| entry.kind == ActorCooldownKind::Spell)
        || cooldowns.entries != active
    {
        return Err(format!(
            "W09 full relog changed the active deadlines sequence={sequence} expected={active:?} frame={cooldowns:?}"
        ).into());
    }
    platform_premium_evidence(&scope, &mut verified, Some((&entitlement, revision))).await?;
    assert_cooling_down(&mut verified, spell, &settled).await?;
    logout_with_custody(&mut verified, &scope, &collateral_before).await?;
    use sha2::{Digest, Sha256};
    for entry in std::fs::read_dir(&capture_dir)? {
        let entry = entry?;
        let name = entry.file_name();
        let name = name.to_str().ok_or("W09 capture filename is not UTF-8")?;
        if name.starts_with("w09-") {
            let bytes = std::fs::read(entry.path())?;
            if bytes.is_empty() {
                return Err(format!("W09 empty capture {name}").into());
            }
            use std::fmt::Write as _;
            let mut digest = String::with_capacity(64);
            for byte in Sha256::digest(bytes) {
                write!(digest, "{byte:02x}")?;
            }
            evidence(&format!("W09_CAPTURE file={name} sha256={digest}"));
        }
    }

    evidence(
        "W09_CHECK spell-reset=paid-recast durable-inventory=verified cooldown-refusal=observed",
    );
    Ok(())
}

async fn logout_with_custody(
    client: &mut DevClientSession,
    scope: &SeamClients<'_>,
    expected: &[String],
) -> TestResult {
    let inventory = client
        .inventory()
        .cloned()
        .ok_or("W09 inventory missing at logout")?;
    let views = client.session_mut().container_views().cloned();
    let open = client.session_mut().open_container().cloned();
    client.take_events();
    harness_support::asserted_logout(client, scope.url).await?;
    for event in client.take_events() {
        let (changed, sequence) = match event {
            SessionEvent::Inventory(delta) => (delta.value != inventory, delta.server_sequence),
            SessionEvent::ContainerViews(delta) => {
                (Some(&delta.value) != views.as_ref(), delta.server_sequence)
            }
            SessionEvent::OpenContainer(delta) => {
                (Some(&delta.value) != open.as_ref(), delta.server_sequence)
            }
            _ => continue,
        };
        if changed {
            return Err(format!("W09 late custody change at logout sequence={sequence}").into());
        }
    }
    let actual = collateral_custody(scope).await?;
    if actual != expected {
        return Err(format!(
            "W09 durable backpack, equipment or nested custody changed: {expected:?} -> {actual:?}"
        )
        .into());
    }
    Ok(())
}

pub(super) async fn run_packet(clients: &SeamClients<'_>) {
    let started = std::time::Instant::now();
    // The round trip has over 200 individually asserted steps. The indexed watchdog
    // still checks for progress on each hop, and the mechanics use their own deadlines.
    let result =
        verdict::indexed_timeout(Duration::from_secs(900), verdict::observe(journey(clients)))
            .await;
    let (status, detail) = match result {
        Ok(Ok(())) => ("PASS", "reset-and-cube-transform".to_owned()),
        Ok(Err(error)) => ("FAIL", error.to_string()),
        Err(_) => ("FAIL", "step=journey-observed=timeout".to_owned()),
    };
    evidence(&format!(
        "e2e_all scenario=W09.full status={status} seconds={:.3} evidence={}",
        started.elapsed().as_secs_f64(),
        detail.split_whitespace().collect::<Vec<_>>().join("-")
    ));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn castle_route_rejects_capacity_changes_in_drained_events() {
        use oteryn_dev_client::native_session::AppliedDelta;
        use oteryn_protocol_oteryn::inventory_capacity::InventoryCapacity;

        assert!(check_route_events(Vec::new()).is_ok());
        let capacity = SessionEvent::InventoryCapacity(AppliedDelta {
            server_sequence: 10,
            base_revision: 4,
            new_revision: 5,
            value: InventoryCapacity {
                capacity: 5_000,
                free: 4_000,
            },
        });
        assert!(check_route_events(vec![capacity]).is_err());
    }

    #[test]
    fn castle_route_requires_exact_first_capacity_frame() {
        use oteryn_dev_client::native_session::AppliedDelta;

        let frame = |server_sequence, free| {
            SessionEvent::InventoryCapacity(AppliedDelta {
                server_sequence,
                base_revision: 1,
                new_revision: 2,
                value: InventoryCapacity {
                    capacity: 359_000,
                    free,
                },
            })
        };
        assert!(admission_route_capacity(&[], vec![frame(1, 318_740)]).is_ok());
        assert!(admission_route_capacity(&[], vec![frame(2, 318_740)]).is_err());
        assert!(admission_route_capacity(&[], vec![frame(1, 318_741)]).is_err());
        assert!(admission_route_capacity(&[], Vec::new()).is_err());
    }

    #[test]
    fn cube_reward_requires_one_pool_unit_and_preserves_every_other_stack() -> TestResult {
        let reward = NonZeroU32::new(1).ok_or("reward ref")?;
        let unrelated = NonZeroU32::new(2).ok_or("unrelated ref")?;
        let before = BTreeMap::from([(reward, 2), (unrelated, 1)]);
        let after = BTreeMap::from([(reward, 3), (unrelated, 1)]);
        assert_eq!(cube_reward(before.clone(), &after, &[reward]), Some(reward));
        assert_eq!(cube_reward(before.clone(), &before, &[reward]), None);
        assert_eq!(cube_reward(before.clone(), &after, &[unrelated]), None);
        assert_eq!(
            cube_reward(before, &BTreeMap::from([(reward, 3)]), &[reward]),
            None
        );
        Ok(())
    }
}

#[test]
fn castle_route_crosses_authored_door_and_both_stair_landings() -> TestResult {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| check_castle_route().map_err(|error| error.to_string()))?
        .join()
        .map_err(|_| "W09 castle route test thread panicked")??;
    Ok(())
}

#[cfg(test)]
fn check_castle_route() -> TestResult {
    let (world, _, _) = compiled_town_bundle()?;
    let world = &world;
    let doors = world.facts().doors();
    assert!(doors.blocks(CASTLE_DOOR));
    let key = crate::map::view::placement_key(CASTLE_DOOR, CASTLE_DOOR_ORDINAL)
        .ok_or("W09 castle door key")?;
    assert!(doors.contains(key));
    assert!(castle_floor_route(world, CAST_TILE, CASTLE_STAIR_FOOT).is_err());
    for (from, to) in [
        (CAST_TILE, CASTLE_DOOR_OUTSIDE),
        (CASTLE_DOOR_INSIDE, CASTLE_STAIR_FOOT),
        (CASTLE_STAIR_HEAD, CASTLE_AUDIENCE),
        (CASTLE_AUDIENCE, CASTLE_STAIR_HEAD),
        (CASTLE_STAIR_FOOT, CASTLE_DOOR_INSIDE),
        (CASTLE_DOOR_OUTSIDE, CAST_TILE),
    ] {
        assert!(!castle_floor_route(world, from, to)?.is_empty());
    }
    use crate::map::door::DoorUse;
    assert_eq!(
        doors.toggle(key, 0, false, 300, false),
        Some(DoorUse::Toggled {
            revision: 1,
            open: true
        })
    );
    assert!(!doors.blocks(CASTLE_DOOR));
    assert_eq!(
        destination_with_teleports(world, CASTLE_DOOR_OUTSIDE, StepDirection::North, false),
        Some(CASTLE_DOOR)
    );
    assert_eq!(
        destination_with_teleports(world, CASTLE_DOOR_INSIDE, StepDirection::South, false),
        Some(CASTLE_DOOR)
    );
    assert_eq!(
        doors.toggle(key, 1, false, 300, false),
        Some(DoorUse::Toggled {
            revision: 2,
            open: false
        })
    );
    assert!(doors.blocks(CASTLE_DOOR));
    for (from, direction, to) in [
        (CASTLE_STAIR_FOOT, StepDirection::North, CASTLE_STAIR_HEAD),
        (CASTLE_STAIR_HEAD, StepDirection::South, CASTLE_STAIR_FOOT),
    ] {
        assert_eq!(
            destination_with_teleports(world, from, direction, false),
            Some(to)
        );
    }
    Ok(())
}
