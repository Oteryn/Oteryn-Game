//! G16: daily reward details and one-click shrine claim (commands 738 and 354).
//! Global parity: https://www.tibiawiki.com.br/wiki/Daily_Reward_System
//! The Winter Update 2026 rework uses one click and keeps the daily bounty
//! reroll token on the Bounty Task Board.

use super::*;
use crate::map::view::MapFacts;
use oteryn_dev_client::DevClientSession;
use oteryn_protocol_oteryn::CommandStatus;
use oteryn_protocol_oteryn::daily_reward::{self as daily, details};
use oteryn_protocol_oteryn::world_map::MapDefinition;

pub(super) async fn run_packet(clients: &SeamClients<'_>) {
    let started = std::time::Instant::now();
    let result =
        verdict::indexed_timeout(Duration::from_secs(240), verdict::observe(journey(clients)))
            .await;
    let (status, detail) = match result {
        Ok(Ok(())) => (
            "PASS",
            "daily-shrine-claim-delivered-and-durable".to_owned(),
        ),
        Ok(Err(error)) => ("FAIL", compact(&error.to_string())),
        Err(_) => ("FAIL", "step=journey-observed=timeout".to_owned()),
    };
    evidence(&format!(
        "e2e_all scenario=G16.full status={status} seconds={:.3} evidence={detail}",
        started.elapsed().as_secs_f64()
    ));
}

fn compact(value: &str) -> String {
    let joined = value.split_whitespace().collect::<Vec<_>>().join("-");
    joined.chars().take(400).collect()
}

fn gate(client: &DevClientSession, capability: u32) -> TestResult {
    if client.selected_capabilities().contains(&capability) {
        return Ok(());
    }
    Err(format!(
        "step=admit observed=capability-{capability}-not-selected needed=capability-{capability}-selected"
    )
    .into())
}

async fn send(
    client: &mut DevClientSession,
    capability: u32,
    command: u32,
    payload: &[u8],
) -> TestResult<oteryn_dev_client::native_session::GatedCommandResult> {
    gate(client, capability)?;
    let reply = client
        .session_mut()
        .gated_command(capability, command, payload)
        .await?;
    if reply.status != CommandStatus::Accepted {
        evidence(&format!(
            "G16_REFUSAL command_type={command} command_id={} server_sequence={} status={:?} payload={:?}",
            reply.command_id, reply.server_sequence, reply.status, reply.payload
        ));
    }
    Ok(reply)
}

async fn accepted(
    client: &mut DevClientSession,
    capability: u32,
    command: u32,
    payload: &[u8],
) -> TestResult<Vec<u8>> {
    let reply = send(client, capability, command, payload).await?;
    let status = reply.status;
    if status != CommandStatus::Accepted {
        return Err(format!(
            "step=command-{command} observed=status:{status:?} needed=accepted-reply"
        )
        .into());
    }
    Ok(reply.payload)
}

const CAPABILITY: u32 = daily::CAPABILITY_DAILY_REWARD_V2;

fn decode_wall(payload: &[u8]) -> TestResult<daily::DailyRewardWall> {
    use oteryn_dev_client::client_runtime::daily_reward::{
        DailyRewardCommand, DailyRewardReply, decode_reply,
    };
    match decode_reply(DailyRewardCommand::Query, payload)? {
        DailyRewardReply::Wall(value) => Ok(value),
        observed => Err(format!("step=wall observed={observed:?}").into()),
    }
}

async fn wall(client: &mut DevClientSession) -> TestResult<daily::DailyRewardWall> {
    let payload = accepted(
        client,
        CAPABILITY,
        daily::COMMAND_TYPE_DAILY_REWARD_QUERY,
        &[],
    )
    .await?;
    decode_wall(&payload)
}

fn write_capture(
    session_id: &[u8; 16],
    character: &[u8; 16],
    server: &[u8],
    commands: &[u8],
) -> TestResult {
    use sha2::{Digest, Sha256};
    use std::io::Write;
    const MAX_STREAM_BYTES: usize = 64 * 1024 * 1024;
    if [server, commands].iter().any(|bytes| bytes.is_empty() || bytes.len() > MAX_STREAM_BYTES) {
        return Err("G16 missing or oversized wire transcript".into());
    }
    let dir = required("G16_CAPTURE_DIR")?;
    let run_id = required("G16_CAPTURE_RUN")?;
    let mut file = std::fs::File::create_new(Path::new(&dir).join("journey.bin"))?;
    let header = format!("{run_id}\n");
    let size = u32::try_from(server.len())?.to_le_bytes();
    let mut digest = Sha256::new();
    for bytes in [
        header.as_bytes(),
        session_id,
        character,
        &size,
        server,
        commands,
    ] {
        file.write_all(bytes)?;
        digest.update(bytes);
    }
    file.sync_all()?;
    evidence(&format!(
        "G16_CAPTURE run={run_id} session={} character={} sha256={}",
        uuid_text(session_id),
        uuid_text(character),
        digest
            .finalize()
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect::<String>(),
    ));
    Ok(())
}

type RewardLine = (String, i32, Option<i16>, bool);

struct ClaimEvidence {
    transaction: [u8; 16],
    epoch: u64,
    reset_day: i64,
    jokers: u8,
}

const DAY: u8 = 1;
const NEXT_DAY: u8 = 2;
const CLAIMED_STREAK: u32 = 1;
// TibiaWiki Daily Reward System, Free Account and Premium Account columns.
const GLOBAL_CYCLE: [details::Day; 7] = [
    reward_day((2, 0, 0, 0), (4, 0, 0, 0)),
    reward_day((0, 1, 0, 0), (0, 2, 0, 0)),
    reward_day((0, 0, 1, 0), (0, 0, 1, 0)),
    reward_day((0, 0, 0, 10), (0, 0, 0, 25)),
    reward_day((3, 0, 0, 0), (6, 0, 0, 0)),
    reward_day((0, 1, 0, 0), (0, 2, 0, 0)),
    reward_day((0, 0, 0, 20), (0, 0, 0, 50)),
];
const FREE_TIER: details::Tier = GLOBAL_CYCLE[0].free;

const fn reward_day(free: (u8, u8, u8, u8), premium: (u8, u8, u8, u8)) -> details::Day {
    const fn tier(
        (cosmetic_tokens, prey_wildcards, temple_scrolls, xp_percent): (u8, u8, u8, u8),
    ) -> details::Tier {
        details::Tier {
            cosmetic_tokens,
            prey_wildcards,
            temple_scrolls,
            xp_percent,
            xp_minutes: if xp_percent == 0 { 0 } else { 30 },
            bounty_tokens: 0,
        }
    }
    details::Day {
        free: tier(free),
        premium: tier(premium),
    }
}

fn verify_catalogue(table: &details::Details) -> TestResult {
    for (offset, advertised) in table.days.iter().enumerate() {
        let expected = GLOBAL_CYCLE.get(offset).copied().unwrap_or_default();
        if *advertised != expected {
            return Err(format!(
                "step=catalogue day={} observed={advertised:?} expected={expected:?}",
                offset + 1
            )
            .into());
        }
    }
    Ok(())
}

async fn visible_balance(client: &mut DevClientSession) -> TestResult<u64> {
    use oteryn_protocol_oteryn::store::cosmetic_tokens;
    let raw = accepted(
        client,
        cosmetic_tokens::CAPABILITY,
        cosmetic_tokens::BALANCE,
        &[],
    )
    .await?;
    cosmetic_tokens::decode_balance(&raw)
        .map_err(|error| format!("step=cosmetic-balance observed={error:?}").into())
}

fn expected_lines(tier: details::Tier) -> Vec<RewardLine> {
    [
        ("BOUNTY_REROLL", tier.bounty_tokens, None),
        ("COSMETIC_TOKEN", tier.cosmetic_tokens, None),
        ("PREY_WILDCARD", tier.prey_wildcards, None),
        ("TEMPLE_SCROLL", tier.temple_scrolls, None),
        (
            "XP_BOOST",
            tier.xp_minutes,
            Some(i16::from(tier.xp_percent)),
        ),
    ]
    .into_iter()
    .filter(|(_, quantity, _)| *quantity > 0)
    .map(|(kind, quantity, percent)| (kind.to_owned(), i32::from(quantity), percent, true))
    .collect()
}

async fn claim_count(clients: &SeamClients<'_>) -> TestResult<i64> {
    let mut connection = sqlx::PgConnection::connect(clients.url).await?;
    Ok(sqlx::query_scalar(
        "SELECT count(*) FROM game_character_daily_reward_claims WHERE character_id=encode($1,'hex')::uuid AND world_id=encode($2,'hex')::uuid",
    ).bind(clients.characters[0].as_slice()).bind(clients.world.as_slice())
        .fetch_one(&mut connection).await?)
}

async fn delivery(clients: &SeamClients<'_>, data: &ClaimEvidence) -> TestResult<Vec<RewardLine>> {
    let mut connection = sqlx::PgConnection::connect(clients.url).await?;
    Ok(sqlx::query_as(
        "SELECT l.kind, l.quantity, CASE WHEN l.kind='XP_BOOST' THEN l.xp_boost_percent END,
                COALESCE(l.status='DELIVERED' AND l.delivering_transaction_id=c.transaction_id, false)
         FROM game_character_daily_reward_claims c
         JOIN game_character_daily_reward_lines l ON l.claim_id=c.transaction_id
         WHERE c.character_id=encode($1,'hex')::uuid AND c.world_id=encode($2,'hex')::uuid
           AND c.reset_epoch=$3::text::numeric AND c.transaction_id=encode($4,'hex')::uuid
           AND c.lane_day=$5
         ORDER BY l.kind, l.line",
    ).bind(clients.characters[0].as_slice()).bind(clients.world.as_slice())
    .bind(data.epoch.to_string()).bind(data.transaction.as_slice()).bind(i16::from(DAY))
        .fetch_all(&mut connection).await?)
}

async fn balances(clients: &SeamClients<'_>) -> TestResult<(i64, i64)> {
    let mut connection = sqlx::PgConnection::connect(clients.url).await?;
    Ok(sqlx::query_as(
        "SELECT COALESCE((SELECT balance FROM game_character_cosmetic_tokens
                          WHERE character_id=encode($1,'hex')::uuid AND world_id=encode($2,'hex')::uuid), 0),
                COALESCE((SELECT balance FROM game_character_bounty_reroll_tokens
                          WHERE character_id=encode($1,'hex')::uuid AND world_id=encode($2,'hex')::uuid), 0)",
    )
    .bind(clients.characters[0].as_slice())
    .bind(clients.world.as_slice())
    .fetch_one(&mut connection).await?)
}

async fn committed_reset(clients: &SeamClients<'_>) -> TestResult<(u64, i64)> {
    let mut connection = sqlx::PgConnection::connect(clients.url).await?;
    let (epoch, day): (String, i64) = sqlx::query_as(
        "SELECT reset_epoch::text, reset_day FROM game_world_reset_history
         WHERE world_id=encode($1,'hex')::uuid ORDER BY reset_epoch DESC LIMIT 1",
    )
    .bind(clients.world.as_slice())
    .fetch_one(&mut connection)
    .await?;
    Ok((epoch.parse()?, day))
}

async fn verify_receipt(clients: &SeamClients<'_>, data: &ClaimEvidence) -> TestResult<bool> {
    let mut connection = sqlx::PgConnection::connect(clients.url).await?;
    Ok(sqlx::query_scalar(
        "SELECT EXISTS (
            SELECT 1
              FROM game_character_daily_rewards s
              JOIN game_character_daily_reward_claims c USING (character_id, world_id)
              JOIN game_character_cosmetic_tokens b USING (character_id, world_id)
              JOIN game_character_cosmetic_token_entries e USING (character_id, world_id)
             WHERE s.character_id=encode($1,'hex')::uuid AND s.world_id=encode($2,'hex')::uuid
               AND c.transaction_id=encode($3,'hex')::uuid AND c.reset_epoch=$4::text::numeric
               AND c.reset_day=$5 AND c.lane_day=1 AND c.streak_before=0 AND c.streak_after=1
               AND c.jokers_spent=0 AND NOT c.premium AND c.reward_version=2
               AND s.last_claim_epoch=c.reset_epoch AND s.last_claim_day=c.reset_day
               AND s.lane_day=$6 AND s.streak=$7
               AND b.balance=$8 AND b.last_claim_id=c.transaction_id
               AND e.claim_id=c.transaction_id AND e.previous_claim_id IS NULL
               AND e.amount=$8 AND e.balance_before=0 AND e.balance_after=$8
         )",
    )
    .bind(clients.characters[0].as_slice())
    .bind(clients.world.as_slice())
    .bind(data.transaction.as_slice())
    .bind(data.epoch.to_string())
    .bind(data.reset_day)
    .bind(i16::from(NEXT_DAY))
    .bind(i32::try_from(CLAIMED_STREAK)?)
    .bind(i64::from(FREE_TIER.cosmetic_tokens))
    .fetch_one(&mut connection)
    .await?)
}

fn claim_result(payload: &[u8]) -> TestResult<daily::DailyRewardResult> {
    use oteryn_dev_client::client_runtime::daily_reward::{
        DailyRewardCommand, DailyRewardReply, decode_reply,
    };
    match decode_reply(DailyRewardCommand::Claim, payload)? {
        DailyRewardReply::Result(value) => Ok(value),
        observed => Err(format!("step=claim observed={observed:?}").into()),
    }
}

fn shrine_tile(world: &BundleWorld, start: TilePos) -> TestResult<(TilePos, u8, u32)> {
    let content = crate::content::daily_reward::DailyRewardContent::catalogue()
        .ok_or("step=shrine observed=daily-catalogue-unavailable")?;
    let index = provisioning::item_index()?;
    let refs = content
        .shrine_source_ids
        .iter()
        .map(|id| provisioning::item_reference(&index, *id))
        .collect::<TestResult<Vec<_>>>()?;
    let facts = world.facts().pinned();
    for (floor, x, y, tile_data) in world.base().tiles() {
        let at = TilePos { floor, x, y };
        if start.x.abs_diff(x) > 160 || start.y.abs_diff(y) > 160 {
            continue;
        }
        for (ordinal, (id, _)) in tile_data
            .ids()
            .iter()
            .zip(tile_data.depths())
            .filter(|(_, depth)| **depth == 0)
            .enumerate()
        {
            let ordinal = u8::try_from(ordinal)?;
            if let Some(entry) = facts.base_entry(at, ordinal, *id)
                && matches!(entry.definition, MapDefinition::Item(reference) if refs.contains(&reference))
            {
                return Ok((at, ordinal, *id));
            }
        }
    }
    Err("step=shrine observed=no-daily-shrine-in-town-window".into())
}

async fn walk_once(
    client: &mut DevClientSession,
    world: &BundleWorld,
    path: &[StepDirection],
    capacity: &mut harness_support::CapacityAssertions,
) -> TestResult {
    let mut planned = tile(client.world_spatial().actor_position)?;
    for &direction in path {
        planned = destination(world, planned, direction).ok_or("G16 invalid route step")?;
        harness_support::route_step_expected(client, direction, planned).await?;
        check_publications(client, capacity)?;
    }
    Ok(())
}

async fn use_shrine(client: &mut DevClientSession) -> TestResult {
    let opened = client
        .session_mut()
        .use_object(b"oteryn:placement/daily-reward-shrine", 0)
        .await?;
    if opened.status != CommandStatus::Accepted
        || opened.disposition != oteryn_protocol_oteryn::world_object::UseDisposition::Committed
        || opened.gate_message_id.is_some()
    {
        evidence(&format!("G16_REFUSAL shrine={opened:?}"));
        return Err(format!("step=shrine observed={opened:?}").into());
    }
    Ok(())
}

async fn body(
    client: &mut DevClientSession,
    clients: &SeamClients<'_>,
    world: &BundleWorld,
    capacity: &mut harness_support::CapacityAssertions,
    baseline: &Collateral,
) -> TestResult<(ClaimEvidence, (daily::DailyRewardWall, details::Details))> {
    let table = accepted(client, CAPABILITY, details::COMMAND_TYPE, &[]).await?;
    let table = details::Details::decode(&table)?;
    check_publications(client, capacity)?;
    capacity.require_publication()?;
    verify_catalogue(&table)?;
    let (epoch, reset_day) = committed_reset(clients).await?;
    let initial = wall(client).await?;
    if table.epoch != epoch
        || initial.claimed
        || initial.claim_enabled
        || initial.lane_day != DAY
        || initial.streak != 0
        || table.history.iter().any(Option::is_some)
    {
        return Err(format!(
            "step=wall observed={initial:?}-epoch:{} needed=unclaimed-unopened-day",
            table.epoch
        )
        .into());
    }
    let start = tile(client.world_spatial().actor_position)?;
    let (shrine, ordinal, static_id) = shrine_tile(world, start)?;
    let in_reach = |at: TilePos| {
        at.floor == shrine.floor && at.x.abs_diff(shrine.x).max(at.y.abs_diff(shrine.y)) <= 1
    };
    let path =
        route(world, start, in_reach).ok_or("step=shrine observed=no-route-to-selected-shrine")?;
    walk_once(client, world, &path, capacity).await?;
    let landing = tile(client.world_spatial().actor_position)?;
    if !in_reach(landing) {
        return Err(
            format!("step=shrine target={shrine:?} landing={landing:?} outside-reach").into(),
        );
    }
    evidence(&format!(
        "G16_SHRINE placement=oteryn:placement/daily-reward-shrine static_id={static_id} ordinal={ordinal} tile={shrine:?} actor={landing:?}"
    ));
    if claim_count(clients).await? != 0
        || balances(clients).await? != (0, 0)
        || visible_balance(client).await? != 0
    {
        return Err("step=claim observed=preexisting-epoch-receipt-or-balance".into());
    }
    use_shrine(client).await?;
    let ready = wall(client).await?;
    let ready_table = accepted(client, CAPABILITY, details::COMMAND_TYPE, &[]).await?;
    if details::Details::decode(&ready_table)? != table {
        return Err("step=shrine observed=catalogue-changed-before-claim".into());
    }
    if ready
        != (daily::DailyRewardWall {
            claim_enabled: true,
            ..initial
        })
        || claim_count(clients).await? != 0
        || balances(clients).await? != (0, 0)
        || &collateral(clients).await? != baseline
    {
        return Err(format!("step=shrine observed=wall:{ready:?}").into());
    }
    check_publications(client, capacity)?;
    let reply = accepted(
        client,
        CAPABILITY,
        daily::COMMAND_TYPE_DAILY_REWARD_CLAIM,
        &[],
    )
    .await?;
    let result = claim_result(&reply)?;
    if result.disposition != 1 {
        return Err(format!("step=claim observed={result:?} needed=new-disposition").into());
    }
    let transaction = result
        .transaction_id
        .ok_or("step=claim observed=no-transaction")?;
    let data = ClaimEvidence {
        transaction,
        epoch,
        reset_day,
        jokers: initial.jokers,
    };
    let claimed = verify(client, clients, &data, true).await?;
    if &collateral(clients).await? != baseline {
        return Err("G16 collateral changed after first claim".into());
    }
    check_publications(client, capacity)?;
    let reply = send(
        client,
        CAPABILITY,
        daily::COMMAND_TYPE_DAILY_REWARD_CLAIM,
        &[],
    )
    .await?;
    let duplicate = claim_result(&reply.payload)?;
    evidence(&format!(
        "G16_REFUSAL duplicate={duplicate:?} command_id={} server_sequence={} status={:?}",
        reply.command_id, reply.server_sequence, reply.status
    ));
    if reply.status != CommandStatus::Accepted
        || duplicate.disposition != 2
        || duplicate.transaction_id.is_some()
    {
        return Err(format!("step=duplicate observed={duplicate:?}").into());
    }
    let after_duplicate = verify(client, clients, &data, false).await?;
    if after_duplicate != claimed || &collateral(clients).await? != baseline {
        return Err("step=duplicate observed=reward-state-changed".into());
    }
    // Open the normal Store surface so replay renders the credited balance.
    use oteryn_protocol_oteryn::store::browse;
    let request = browse::Query {
        category: "featured".into(),
        search: String::new(),
        sort: 0,
        cursor: String::new(),
    }
    .encode()
    .map_err(|error| format!("G16 Store browse: {error:?}"))?;
    let result = accepted(client, 154, browse::COMMAND_TYPE, &request).await?;
    let page = browse::Page::decode(&result)
        .map_err(|error| format!("G16 Store browse reply: {error:?}"))?;
    if page.categories.is_empty() {
        return Err("G16 Store browse returned no categories".into());
    }
    Ok((data, claimed))
}

fn matches_free_delivery(lines: &[RewardLine], premium: bool, balances: (i64, i64)) -> bool {
    let expected = expected_lines(FREE_TIER);
    !expected.is_empty()
        && lines == expected
        && !premium
        && balances
            == (
                i64::from(FREE_TIER.cosmetic_tokens),
                i64::from(FREE_TIER.bounty_tokens),
            )
}

async fn verify(
    client: &mut DevClientSession,
    clients: &SeamClients<'_>,
    data: &ClaimEvidence,
    refresh: bool,
) -> TestResult<(daily::DailyRewardWall, details::Details)> {
    // The balance command is the first read after each claim disposition.
    let credit = visible_balance(client).await?;
    if refresh {
        use_shrine(client).await?;
    }
    let wall = wall(client).await?;
    let table =
        details::Details::decode(&accepted(client, CAPABILITY, details::COMMAND_TYPE, &[]).await?)?;
    verify_catalogue(&table)?;
    let mut history = table.history.iter().flatten();
    let receipt = history.next().ok_or("G16 first history reply is empty")?;
    let history_matches = history.next().is_none()
        && table.history[0] == Some(*receipt)
        && receipt.epoch == data.epoch
        && receipt.reset_day == data.reset_day
        && receipt.lane_day == DAY
        && receipt.streak == CLAIMED_STREAK
        && receipt.jokers_spent == 0
        && receipt.own_character;
    let lines = delivery(clients, data).await?;
    let expected = expected_lines(FREE_TIER);
    let delivered = balances(clients).await?;
    let durable = verify_receipt(clients, data).await?;
    if claim_count(clients).await? != 1
        || credit != u64::from(FREE_TIER.cosmetic_tokens)
        || !history_matches
        || table.epoch != data.epoch
        || wall.lane_day != NEXT_DAY
        || wall.streak != CLAIMED_STREAK
        || wall.jokers != data.jokers
        || !wall.claimed
        || wall.claim_enabled
        || !durable
        || !matches_free_delivery(&lines, false, delivered)
    {
        return Err(format!("step=verify observed=wall:{wall:?},history:{history_matches},lines:{lines:?},durable:{durable},balances:{delivered:?},client_credit:{credit} needed={expected:?}").into());
    }
    evidence("G16_CHECK pg=receipt-lines-and-delivered-balances status=PASS");
    Ok((wall, table))
}

// Include every nested descendant and its canonical location, including Inbox custody.
#[derive(Debug, PartialEq)]
struct Collateral {
    items: Vec<(String, i64, bool, serde_json::Value)>,
    bank_and_prey: serde_json::Value,
}

async fn collateral(clients: &SeamClients<'_>) -> TestResult<Collateral> {
    let mut connection = sqlx::PgConnection::connect(clients.url).await?;
    let character = clients.characters[0].as_slice();
    let items = sqlx::query_as(
        "WITH RECURSIVE own AS (SELECT encode($1,'hex')::uuid AS id),
         roots AS (
             SELECT item_instance_id, true AS carried, 'backpack' AS kind, to_jsonb(t) AS location
                 FROM game_item_container_slots t, own WHERE t.character_id=own.id
             UNION ALL
             SELECT item_instance_id, true, 'equipment', to_jsonb(t)
                 FROM game_character_equipment_slots t, own WHERE t.character_id=own.id
             UNION ALL
             SELECT item_instance_id, false, 'inbox', to_jsonb(t)
                 FROM game_item_character_inbox_locations t, own WHERE t.character_id=own.id
         ), edges AS (
             SELECT item_instance_id, parent_item_instance_id, to_jsonb(t) AS location
                 FROM game_item_container_entries t
             UNION ALL
             SELECT item_instance_id, parent_item_instance_id, to_jsonb(t)
                 FROM game_item_nested_entries t
         ), tree AS (
             SELECT *, ARRAY[item_instance_id] AS path FROM roots
             UNION ALL
             SELECT e.item_instance_id, t.carried, 'child', e.location, t.path || e.item_instance_id
                 FROM tree t JOIN edges e ON e.parent_item_instance_id=t.item_instance_id
                 WHERE NOT e.item_instance_id=ANY(t.path)
         )
         SELECT i.definition_production_key, i.quantity::bigint, t.carried,
                jsonb_build_array(t.kind,t.location,to_jsonb(i))
           FROM tree t JOIN game_item_instances i USING (item_instance_id)
          ORDER BY i.item_instance_id LIMIT 501",
    )
    .bind(character)
    .fetch_all(&mut connection)
    .await?;
    let bank_and_prey = sqlx::query_scalar(
        "SELECT jsonb_build_array(
             (SELECT to_jsonb(b) FROM game_account_bank_balances b
                WHERE b.account_id=r.account_id AND b.world_id=r.world_id),
             (SELECT to_jsonb(p) FROM game_account_prey_wildcards p
                WHERE p.account_id=r.account_id AND p.world_id=r.world_id))
         FROM game_character_roots r WHERE r.character_id=encode($1,'hex')::uuid",
    )
    .bind(character)
    .fetch_one(&mut connection)
    .await?;
    let result = Collateral {
        items,
        bank_and_prey,
    };
    if result.items.len() > 500 {
        return Err("G16 inventory collateral exceeds the inspection bound".into());
    }
    Ok(result)
}

impl Collateral {
    fn carried(&self) -> TestResult<u64> {
        self.items
            .iter()
            .try_fold(0, |total, (key, quantity, carried, _)| {
                if !carried {
                    return Ok(total);
                }
                // Centi-ounce item weights from the starter-kit item reference
                // at CrystalServer 201189f8, data/items/items.xml.
                let weight = match key.strip_prefix("oteryn:item.tibia.i") {
                    Some("266" | "268") => 270,
                    Some("2854" | "3003" | "3059" | "3559") => 1800,
                    Some("3031") => 1,
                    Some("3074") => 1900,
                    Some("3355") => 2200,
                    Some("3362") => 2600,
                    Some("3457") => 3500,
                    Some("3552" | "7992") => 900,
                    Some("3561") => 2400,
                    Some("3572") => 200,
                    Some("3578") => 520,
                    Some("5710" | "21348") => 1500,
                    Some("7991") => 2500,
                    Some("21351") => 210,
                    Some("21400") => 1400,
                    Some("34017") => 500,
                    _ => return Err(format!("G16 missing reference weight for {key}").into()),
                };
                Ok(total + weight * u64::try_from(*quantity)?)
            })
    }
}

async fn capacity_at_admission(
    client: &DevClientSession,
    clients: &SeamClients<'_>,
    baseline: &Collateral,
) -> TestResult<harness_support::CapacityAssertions> {
    let mut connection = sqlx::PgConnection::connect(clients.url).await?;
    let (level, vocation): (i64, String) = sqlx::query_as(
        "SELECT p.level, COALESCE(b.vocation,'none')
           FROM game_character_progression_state p LEFT JOIN game_character_build_state b USING (character_id)
          WHERE p.character_id=encode($1,'hex')::uuid",
    ).bind(clients.characters[0].as_slice()).fetch_one(&mut connection).await?;
    let level = u64::try_from(level)?;
    // TibiaWiki Formulae, plus Newhaven's Global base capacity (D1199/D1230l).
    let capacity = match vocation.as_str() {
        "sorcerer" => 59_000 + 1_000 * level,
        "none" => 56_000 + 2_000 * level,
        _ => return Err(format!("G16 unexpected starter vocation {vocation}").into()),
    };
    harness_support::capacity_baseline(client, capacity, baseline.carried()?)
}

fn check_publications(
    client: &mut DevClientSession,
    capacity: &mut harness_support::CapacityAssertions,
) -> TestResult {
    use oteryn_protocol_oteryn::container_tree::STATE_DOMAIN_CONTAINER_VIEWS;
    use oteryn_protocol_oteryn::item_view::{
        STATE_DOMAIN_CHARACTER_INVENTORY, STATE_DOMAIN_OPEN_CONTAINER,
    };

    for event in client.take_events() {
        if let oteryn_dev_client::SessionEvent::InventoryCapacity(delta) = &event {
            capacity.observe_capacity(delta.value, delta.server_sequence, &mut None)?;
        }
        if matches!(
            event.domain_id(),
            STATE_DOMAIN_CHARACTER_INVENTORY
                | STATE_DOMAIN_CONTAINER_VIEWS
                | STATE_DOMAIN_OPEN_CONTAINER
        ) {
            return Err(format!("step=collateral observed={event:?}").into());
        }
    }
    Ok(())
}

async fn close_and_check(
    client: &mut DevClientSession,
    database: &str,
    mut capacity: harness_support::CapacityAssertions,
) -> TestResult {
    harness_support::asserted_logout(client, database).await?;
    check_publications(client, &mut capacity)?;
    capacity.require_publication()
}

async fn journey(clients: &SeamClients<'_>) -> TestResult {
    let fixture = character_prep::dedicated_character(clients, "NODE_BOOT_G16_ACCOUNT").await?;
    let clients = &fixture.clients(clients);
    evidence(
        "FIXTURE row=G16 account=dedicated character=Daily-Shrine-Player source=platform-bootstrap",
    );
    let bytes = std::fs::read(required("NODE_BOOT_WORLD_BUNDLE")?)?;
    let pin = serde_json::from_slice(&std::fs::read(required("NODE_BOOT_WORLD_PIN")?)?)?;
    let world = load_world(
        bytes,
        &pin,
        WorldId::decode(&clients.world)?,
        ChannelId::decode(&clients.channel)?,
    )?;
    // G16 qualifies local shrine commands 738 and 354. Remote access has its own row.
    let capabilities = oteryn_dev_client::CLIENT_SUPPORTED_CAPABILITIES
        .iter()
        .copied()
        .filter(|id| *id != daily::CAPABILITY_DAILY_REWARD_ACCESS_V1)
        .collect::<Vec<_>>();
    let capture = oteryn_dev_client::WireCapture::default();
    wait_character_released(clients, 0).await?;
    let mut client = connect_released_character_with_options(
        clients, 0x7a, 0, &capabilities, Some(capture.clone()), None,
    ).await?;
    let session_id = client.join_snapshot().game_session_id;
    let baseline = collateral(clients).await?;
    let mut capacity = capacity_at_admission(&client, clients, &baseline).await?;
    let outcome =
        verdict::observe(body(&mut client, clients, world, &mut capacity, &baseline)).await;
    let closed = verdict::observe(close_and_check(&mut client, clients.url, capacity)).await;
    let (data, claimed) = outcome?;
    closed?;
    drop(client);
    let (server, commands) = capture.finish().await?;
    write_capture(session_id.as_bytes(), &clients.characters[0], &server, &commands)?;
    let mut fresh = connect_released_character_with_options(
        clients, 0x7b, 0, &capabilities, None, None,
    ).await?;
    let fresh_baseline = collateral(clients).await?;
    if fresh_baseline != baseline {
        return Err("G16 durable inventory, bank, or prey state changed".into());
    }
    let capacity = capacity_at_admission(&fresh, clients, &fresh_baseline).await?;
    let checked = verdict::observe(verify(&mut fresh, clients, &data, false)).await;
    let closed = verdict::observe(close_and_check(&mut fresh, clients.url, capacity)).await;
    let persisted = checked?;
    closed?;
    if fresh.join_snapshot().game_session_id == session_id
        || persisted != claimed
        || collateral(clients).await? != baseline
    {
        return Err("step=relog observed=session-not-fresh-or-reward-state-changed".into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn catalogue_rejects_extra_shrine_bounty_tokens_and_nonempty_padding() -> TestResult {
        let mut table = details::Details::empty(1);
        table.days[..GLOBAL_CYCLE.len()].copy_from_slice(&GLOBAL_CYCLE);
        verify_catalogue(&table)?;

        table.days[0].free.bounty_tokens = 1;
        assert!(verify_catalogue(&table).is_err());
        table.days[0].free.bounty_tokens = 0;

        table.days[6].premium.xp_percent = 25;
        assert!(verify_catalogue(&table).is_err());
        table.days[6].premium.xp_percent = 50;

        table.days[7] = table.days[0];
        assert!(verify_catalogue(&table).is_err());
        Ok(())
    }

    #[test]
    fn first_free_claim_requires_both_balances_and_the_free_receipt() {
        let lines = expected_lines(FREE_TIER);
        assert!(matches_free_delivery(&lines, false, (2, 0)));
        assert!(!matches_free_delivery(&lines, false, (2, 1)));
        assert!(!matches_free_delivery(&lines, false, (0, 0)));
        assert!(!matches_free_delivery(&lines, false, (2, 2)));
        assert!(!matches_free_delivery(&lines, true, (2, 0)));
        let premium = expected_lines(details::Tier {
            cosmetic_tokens: 4,
            ..FREE_TIER
        });
        assert!(!matches_free_delivery(&premium, true, (4, 0)));
        assert!(!matches_free_delivery(&[], false, (2, 0)));
    }

    #[test]
    fn compact_is_one_bounded_token() {
        assert_eq!(
            compact("step=a  observed=b\nneeded=c"),
            "step=a-observed=b-needed=c"
        );
        assert!(!compact(&"x ".repeat(500)).contains(' '));
        assert!(compact(&"y".repeat(900)).len() <= 400);
    }

    #[test]
    fn claim_result_uses_tagged_shared_payload_and_transaction_provenance() -> TestResult {
        let mut id = [1; 16];
        id[6] = 0x70;
        id[8] = 0x80;
        let claimed = daily::DailyRewardResult {
            disposition: 1,
            transaction_id: Some(id),
        };
        let payload = claimed
            .encode()
            .map_err(|error| format!("claim encode: {error:?}"))?;
        assert_eq!(payload.first(), Some(&0x08));
        assert_eq!(claim_result(&payload)?, claimed);
        let duplicate = daily::DailyRewardResult {
            disposition: 2,
            transaction_id: None,
        };
        let payload = duplicate
            .encode()
            .map_err(|error| format!("duplicate encode: {error:?}"))?;
        assert_eq!(claim_result(&payload)?, duplicate);
        assert!(claim_result(&[1]).is_err());
        assert!(claim_result(&[0x08, 1]).is_err());
        Ok(())
    }
}
