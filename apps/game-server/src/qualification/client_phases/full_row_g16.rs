//! G16: daily reward details and one-click shrine claim (commands 738 and 354).
//! Shrine collection and duplicate refusal follow Crystal 201189f8:
//! data/modules/scripts/daily_reward/daily_reward.lua:407-428.
//! Oteryn's current contract resolves reward quantities on the server.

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
) -> TestResult<(CommandStatus, Vec<u8>)> {
    gate(client, capability)?;
    // A busy durability holder refuses without executing; the player presses again.
    let deadline = tokio::time::Instant::now() + Duration::from_secs(10);
    let reply = loop {
        let reply = client
            .session_mut()
            .gated_command(capability, command, payload)
            .await?;
        if reply.status != CommandStatus::Rejected
            || reply.payload != oteryn_protocol_oteryn::COMMAND_BUSY_REFUSAL
            || tokio::time::Instant::now() >= deadline
        {
            break reply;
        }
        client.service_liveness(Duration::from_millis(50)).await?;
    };
    client.service_liveness(Duration::from_millis(50)).await?;
    Ok((reply.status, reply.payload))
}

async fn accepted(
    client: &mut DevClientSession,
    capability: u32,
    command: u32,
    payload: &[u8],
) -> TestResult<Vec<u8>> {
    let (status, payload) = send(client, capability, command, payload).await?;
    if status != CommandStatus::Accepted {
        return Err(format!(
            "step=command-{command} observed=status:{status:?},payload:{payload:?} needed=accepted-reply"
        )
        .into());
    }
    Ok(payload)
}

async fn finish(client: &mut DevClientSession) -> TestResult {
    if client.session_mut().logout().await?.result
        != Some(oteryn_protocol_oteryn::logout::LogoutResult::Accepted)
    {
        return Err("step=logout observed=refused".into());
    }
    Ok(())
}

const CAPABILITY: u32 = daily::CAPABILITY_DAILY_REWARD_V2;

async fn wall(client: &mut DevClientSession) -> TestResult<daily::DailyRewardWall> {
    use oteryn_dev_client::client_runtime::daily_reward::{
        DailyRewardCommand, DailyRewardReply, decode_reply,
    };
    let payload = accepted(
        client,
        CAPABILITY,
        daily::COMMAND_TYPE_DAILY_REWARD_QUERY,
        &[],
    )
    .await?;
    match decode_reply(DailyRewardCommand::Query, &payload)? {
        DailyRewardReply::Wall(value) => Ok(value),
        observed => Err(format!("step=wall observed={observed:?}").into()),
    }
}

type RewardLine = (String, i32, Option<i16>);

struct ClaimEvidence {
    transaction: [u8; 16],
    epoch: u64,
    day: u8,
    lines: Vec<RewardLine>,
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
    .map(|(kind, quantity, percent)| (kind.to_owned(), i32::from(quantity), percent))
    .collect()
}

async fn claim_count(clients: &SeamClients<'_>, epoch: u64) -> TestResult<i64> {
    let mut connection = sqlx::PgConnection::connect(clients.url).await?;
    Ok(sqlx::query_scalar(
        "SELECT count(*) FROM game_character_daily_reward_claims WHERE character_id=encode($1,'hex')::uuid AND world_id=encode($2,'hex')::uuid AND reset_epoch=$3::text::numeric",
    ).bind(clients.characters[0].as_slice()).bind(clients.world.as_slice())
        .bind(epoch.to_string()).fetch_one(&mut connection).await?)
}

async fn delivery(clients: &SeamClients<'_>, data: &ClaimEvidence) -> TestResult<Vec<RewardLine>> {
    let mut connection = sqlx::PgConnection::connect(clients.url).await?;
    Ok(sqlx::query_as(
        "SELECT l.kind, l.quantity, CASE WHEN l.kind = 'XP_BOOST' THEN l.xp_boost_percent END
         FROM game_character_daily_reward_claims c
         JOIN game_character_daily_reward_lines l ON l.claim_id=c.transaction_id
         WHERE c.character_id=encode($1,'hex')::uuid AND c.world_id=encode($2,'hex')::uuid
           AND c.reset_epoch=$3::text::numeric AND c.transaction_id=encode($4,'hex')::uuid
           AND c.lane_day=$5 AND l.status='DELIVERED' AND l.delivering_transaction_id=c.transaction_id
         ORDER BY l.kind LIMIT 6",
    ).bind(clients.characters[0].as_slice()).bind(clients.world.as_slice())
        .bind(data.epoch.to_string()).bind(data.transaction.as_slice()).bind(i16::from(data.day))
        .fetch_all(&mut connection).await?)
}

async fn claim_tier(clients: &SeamClients<'_>, transaction: &[u8; 16]) -> TestResult<bool> {
    let mut connection = sqlx::PgConnection::connect(clients.url).await?;
    Ok(sqlx::query_scalar(
        "SELECT premium FROM game_character_daily_reward_claims WHERE transaction_id=encode($1,'hex')::uuid",
    ).bind(transaction.as_slice()).fetch_one(&mut connection).await?)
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

fn shrine_tile(world: &BundleWorld, start: TilePos) -> TestResult<TilePos> {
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
        let shrine = tile_data.ids().iter().zip(tile_data.depths())
            .filter(|(_, depth)| **depth == 0).enumerate().any(|(ordinal, (id, _))| {
                u8::try_from(ordinal).ok().and_then(|n| facts.base_entry(at, n, *id))
                    .is_some_and(|entry| matches!(entry.definition, MapDefinition::Item(reference) if refs.contains(&reference)))
            });
        if shrine
            && route(world, start, |candidate| {
                candidate.floor == at.floor
                    && candidate.x.abs_diff(at.x).max(candidate.y.abs_diff(at.y)) <= 1
            })
            .is_some()
        {
            return Ok(at);
        }
    }
    Err("step=shrine observed=no-reachable-daily-shrine-in-town-window".into())
}

async fn body(
    client: &mut DevClientSession,
    clients: &SeamClients<'_>,
    world: &BundleWorld,
) -> TestResult<ClaimEvidence> {
    let table = accepted(client, CAPABILITY, details::COMMAND_TYPE, &[]).await?;
    let table = details::Details::decode(&table)?;
    let initial = wall(client).await?;
    if initial.claimed || initial.claim_enabled {
        return Err(format!(
            "step=wall observed={initial:?}-epoch:{} needed=unclaimed-unopened-day",
            table.epoch
        )
        .into());
    }
    let start = tile(client.world_spatial().actor_position)?;
    let shrine = shrine_tile(world, start)?;
    let path = route(world, start, |at| {
        at.floor == shrine.floor && at.x.abs_diff(shrine.x).max(at.y.abs_diff(shrine.y)) <= 1
    })
    .ok_or("step=shrine observed=walking-route-disappeared")?;
    walk(client, world, &path).await?;
    let opened = client
        .session_mut()
        .use_object(b"oteryn:placement/daily-reward-shrine", 0)
        .await?;
    if opened.disposition != oteryn_protocol_oteryn::world_object::UseDisposition::Committed {
        return Err(format!("step=shrine observed={opened:?}").into());
    }
    let ready = wall(client).await?;
    if !ready.claim_enabled || ready.claimed {
        return Err(format!("step=shrine observed=wall:{ready:?}").into());
    }
    if claim_count(clients, table.epoch).await? != 0 {
        return Err("step=claim observed=preexisting-epoch-receipt".into());
    }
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
    let day = ready.lane_day;
    let tiers = table
        .days
        .get(
            usize::from(day)
                .checked_sub(1)
                .ok_or("step=claim observed=day-zero")?,
        )
        .ok_or("step=claim observed=day-outside-catalogue")?;
    let tier = if claim_tier(clients, &transaction).await? {
        tiers.premium
    } else {
        tiers.free
    };
    let data = ClaimEvidence {
        transaction,
        epoch: table.epoch,
        day,
        lines: expected_lines(tier),
    };
    verify(client, clients, &data).await?;
    let reply = accepted(
        client,
        CAPABILITY,
        daily::COMMAND_TYPE_DAILY_REWARD_CLAIM,
        &[],
    )
    .await?;
    let duplicate = claim_result(&reply)?;
    if duplicate.disposition != 2 || duplicate.transaction_id.is_some() {
        return Err(format!("step=duplicate observed={duplicate:?}").into());
    }
    verify(client, clients, &data).await?;
    Ok(data)
}

async fn verify(
    client: &mut DevClientSession,
    clients: &SeamClients<'_>,
    data: &ClaimEvidence,
) -> TestResult {
    let wall = wall(client).await?;
    let table =
        details::Details::decode(&accepted(client, CAPABILITY, details::COMMAND_TYPE, &[]).await?)?;
    let history_matches = table
        .history
        .iter()
        .flatten()
        .filter(|receipt| {
            receipt.epoch == data.epoch && receipt.lane_day == data.day && receipt.own_character
        })
        .count()
        == 1;
    let lines = delivery(clients, data).await?;
    if claim_count(clients, data.epoch).await? != 1
        || !history_matches
        || !wall.claimed
        || wall.claim_enabled
        || data.lines.is_empty()
        || lines != data.lines
    {
        return Err(format!("step=verify observed=wall:{wall:?},history:{history_matches},lines:{lines:?} needed={:?}", data.lines).into());
    }
    Ok(())
}

async fn journey(clients: &SeamClients<'_>) -> TestResult {
    let bytes = std::fs::read(required("NODE_BOOT_WORLD_BUNDLE")?)?;
    let pin = serde_json::from_slice(&std::fs::read(required("NODE_BOOT_WORLD_PIN")?)?)?;
    let world = load_world(
        bytes,
        &pin,
        WorldId::decode(&clients.world)?,
        ChannelId::decode(&clients.channel)?,
    )?;
    let mut client = connect_character(clients, 0x7a, 0).await?;
    let outcome = verdict::observe(body(&mut client, clients, world)).await;
    let closed = verdict::observe(finish(&mut client)).await;
    let data = outcome?;
    closed?;
    let mut fresh = connect_character(clients, 0x7b, 0).await?;
    let checked = verdict::observe(verify(&mut fresh, clients, &data)).await;
    let closed = verdict::observe(finish(&mut fresh)).await;
    checked?;
    closed
}

#[cfg(test)]
mod tests {
    use super::*;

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
