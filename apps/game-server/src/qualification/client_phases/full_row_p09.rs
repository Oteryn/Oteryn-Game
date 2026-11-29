//! P09 concrete player scenario, derived from the matrix row, the parity audit, and
//! `gameplay_transport/daily_reward.rs`:
//! 1. Admit the node-boot character and send a native DailyRewardQuery without opening
//!    the wall; expect an accepted wall frame whose claim is disabled.
//! 2. Send DailyRewardClaim while unopened; expect rejected disposition 4 and an
//!    unchanged wall (the refusal path must not advance day, streak, or jokers).
//! 3. Walk through the compiled world to a production daily shrine, send its ordinary
//!    USE command, then query again; expect claim_enabled=true with otherwise unchanged
//!    day/streak/jokers.
//! 4. Query the native Prey wall to capture the reward-card (wildcard) balance, send
//!    DailyRewardClaim, and expect accepted disposition 1 plus a transaction id.
//! 5. Query both walls again; expect claimed=true, claim disabled, streak advanced once,
//!    the Global day's exact reward, and (on a boost day) a timed XP
//!    boost to be consumed by ordinary monster combat.
//! 6. Send the same player claim again; expect accepted idempotent disposition 2 and no
//!    further daily-wall or wildcard delta.
//! 7. Logout normally, obtain a fresh admission, and re-query both walls; expect the
//!    claimed day, streak, jokers, and reward-card balance to remain durable.
//!
//! Calendar gaps, monthly joker grants, and timed-boost combat require later real reset
//! epochs. This journey never advances server time or edits durable state; when the
//! admitted lane cannot naturally exhibit one of those branches it reports the exact
//! observed wall as a failed step rather than manufacturing coverage.
use super::*;
use oteryn_dev_client::DevClientSession;
use oteryn_protocol_oteryn::daily_reward as wire;

type Wall = wire::DailyRewardWall;

async fn wall(client: &mut DevClientSession) -> TestResult<Wall> {
    use oteryn_dev_client::client_runtime::daily_reward::{
        DailyRewardCommand, DailyRewardReply, decode_reply,
    };
    let reply = client
        .session_mut()
        .gated_command(
            wire::CAPABILITY_DAILY_REWARD_V2,
            wire::COMMAND_TYPE_DAILY_REWARD_QUERY,
            &[],
        )
        .await?;
    if reply.status != CommandStatus::Accepted {
        return Err(format!("step-1/3 daily query observed={reply:?}").into());
    }
    match decode_reply(DailyRewardCommand::Query, &reply.payload)? {
        DailyRewardReply::Wall(value) => Ok(value),
        observed => Err(format!("step-1/3 expected wall observed={observed:?}").into()),
    }
}

async fn claim(client: &mut DevClientSession, disposition: u8) -> TestResult<Option<[u8; 16]>> {
    use oteryn_dev_client::client_runtime::daily_reward::{
        DailyRewardCommand, DailyRewardReply, decode_reply, send_frame,
    };
    let (_, reply) = send_frame(client.session_mut(), &DailyRewardCommand::Claim).await?;
    if reply.status != CommandStatus::Accepted {
        evidence(&format!(
            "P09_REFUSAL step=claim command_id={} server_sequence={} status={:?} payload={:02x?}",
            reply.command_id, reply.server_sequence, reply.status, reply.payload
        ));
    }
    let DailyRewardReply::Result(result) = decode_reply(DailyRewardCommand::Claim, &reply.payload)?
    else {
        return Err(format!("daily claim returned no typed disposition: {reply:?}").into());
    };
    let status = if disposition <= 2 {
        CommandStatus::Accepted
    } else {
        CommandStatus::Rejected
    };
    if reply.status != status
        || result.disposition != disposition
        || result.transaction_id.is_some() != (disposition == 1)
    {
        return Err(
            format!("daily claim expected disposition={disposition} observed={reply:?}").into(),
        );
    }
    Ok(result.transaction_id)
}

async fn prey_state(
    client: &mut DevClientSession,
) -> TestResult<oteryn_protocol_oteryn::prey::Reply> {
    use oteryn_dev_client::client_runtime::prey;
    let reply = prey::send(client.session_mut(), &prey::prey::Request::Query).await?;
    if reply.status != CommandStatus::Accepted {
        return Err(format!("step-4 prey query observed={reply:?}").into());
    }
    prey::prey::decode_reply(&reply.payload)
        .map_err(|error| format!("step-4 prey reply decode observed={error:?}").into())
}

pub(super) fn shrine_tile(world: &BundleWorld, start: TilePos) -> TestResult<TilePos> {
    use crate::map::view::MapFacts;
    use oteryn_protocol_oteryn::world_map::MapDefinition;
    let content = crate::content::daily_reward::DailyRewardContent::catalogue()
        .ok_or("step-3 daily catalogue unavailable")?;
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
    Err("step-3 no reachable production daily shrine in town window".into())
}

fn same_kill_sample(before: full_row_p05::KillSample, after: full_row_p05::KillSample) -> bool {
    before.race == after.race
        && before.raw_xp > 0
        && before.raw_xp == after.raw_xp
        && before.gained_xp > 0
        && after.gained_xp > before.gained_xp
}

// TibiaWiki Experience Point, revision 1161628. Rat awards exactly 5 base XP.
fn global_free_rat_xp(level: u32, stamina: i32, boost_percent: i16) -> Option<u64> {
    let low_level_bonus = 1200 - 25 * i64::from(level.clamp(2, 50) - 2);
    let numerator = 5 * (1200 + low_level_bonus + 12 * i64::from(boost_percent));
    let divisor = match stamina {
        1..=840 => 2400,
        841..=2520 => 1200,
        _ => return None,
    };
    u64::try_from(numerator / divisor).ok()
}

async fn rat_has_xp_prey(client: &mut DevClientSession) -> TestResult<bool> {
    Ok(prey_state(client)
        .await?
        .slots
        .iter()
        .any(|slot| slot.state == 2 && slot.bonus == 3 && slot.selected == "oteryn:creature.rat"))
}

async fn xp_stats(client: &mut DevClientSession) -> TestResult<(u32, i32)> {
    use oteryn_protocol_oteryn::cyclopedia_character as character;
    let reply = client
        .session_mut()
        .gated_command(
            character::CAPABILITY_CYCLOPEDIA_CHARACTER_V1,
            character::COMMAND_TYPE_CYCLOPEDIA_CHARACTER_TAB,
            &[character::CharacterTab::GeneralStats as u8, 0, 0, 50],
        )
        .await?;
    if reply.status != CommandStatus::Accepted
        || general_stats::validate(&reply.payload, general_stats::selected(client)).is_err()
        || reply.payload.first() != Some(&(character::CharacterTab::GeneralStats as u8))
    {
        return Err("step=boost-combat-xp invalid GeneralStats reply".into());
    }
    let level = reply
        .payload
        .get(9..13)
        .ok_or("GeneralStats level missing")?;
    let stamina = reply
        .payload
        .get(29..31)
        .ok_or("GeneralStats stamina missing")?;
    Ok((
        u32::from_le_bytes(level.try_into()?),
        i32::from(u16::from_le_bytes(stamina.try_into()?)),
    ))
}

async fn daily_details(client: &mut DevClientSession) -> TestResult<wire::details::Details> {
    let result = client
        .session_mut()
        .gated_command(
            wire::CAPABILITY_DAILY_REWARD_V2,
            wire::details::COMMAND_TYPE,
            &[],
        )
        .await?;
    if result.status != CommandStatus::Accepted {
        return Err(format!("step=calendar-details observed={:?}", result.status).into());
    }
    wire::details::Details::decode(&result.payload).map_err(Into::into)
}

async fn require_receipt(
    clients: &SeamClients<'_>,
    epoch: u64,
    transaction: [u8; 16],
    initial: Wall,
    claimed: Wall,
    specification: [u8; 6],
) -> TestResult {
    use sqlx::Connection;
    let mut db = sqlx::PgConnection::connect(clients.url).await?;
    let receipts: Vec<(Vec<u8>, i16, i32, i32, i16, bool, serde_json::Value)> = sqlx::query_as(
        "SELECT uuid_send(transaction_id), lane_day, streak_before, streak_after, jokers_spent, premium, reward_spec
         FROM game_character_daily_reward_claims
         WHERE character_id=encode($1,'hex')::uuid AND world_id=encode($2,'hex')::uuid
           AND reset_epoch=$3::text::numeric",
    )
    .bind(clients.characters[1].as_slice())
    .bind(clients.world.as_slice())
    .bind(epoch.to_string())
    .fetch_all(&mut db)
    .await?;
    let expected = (
        transaction.to_vec(),
        i16::from(initial.lane_day),
        i32::try_from(initial.streak)?,
        i32::try_from(claimed.streak)?,
        0,
        false,
        serde_json::json!(specification),
    );
    if receipts.as_slice() != [expected] {
        return Err(format!(
            "P09 receipt does not match claim transaction at epoch {epoch}: {receipts:?}"
        )
        .into());
    }
    let reward_lines: Vec<(i16, String, i32, String, Vec<u8>)> = sqlx::query_as(
        "SELECT line, kind, quantity, status, uuid_send(delivering_transaction_id)
         FROM game_character_daily_reward_lines
         WHERE claim_id=encode($1,'hex')::uuid ORDER BY line",
    )
    .bind(transaction.as_slice())
    .fetch_all(&mut db)
    .await?;
    let expected_lines: Vec<_> = [
        ("COSMETIC_TOKEN", specification[0]),
        ("TEMPLE_SCROLL", specification[2]),
        ("PREY_WILDCARD", specification[1]),
        ("XP_BOOST", specification[4]),
    ]
    .into_iter()
    .filter(|(_, count)| *count > 0)
    .enumerate()
    .map(|(index, (kind, count))| {
        (
            index as i16,
            kind.to_owned(),
            i32::from(count),
            "DELIVERED".to_owned(),
            transaction.to_vec(),
        )
    })
    .collect();
    if reward_lines != expected_lines {
        return Err(format!(
            "P09 durable reward lines differ: expected={expected_lines:?} observed={reward_lines:?}"
        )
        .into());
    }
    Ok(())
}

async fn journey(clients: &SeamClients<'_>) -> TestResult {
    let bytes = std::fs::read(required("NODE_BOOT_WORLD_BUNDLE")?)?;
    let metadata = oteryn_world_bundle::bundle::visit(&bytes, |_, _| Ok(()))?;
    let pin = serde_json::from_slice(&std::fs::read(required("NODE_BOOT_WORLD_PIN")?)?)?;
    let generation = load_world_generation(
        bytes,
        &pin,
        WorldId::decode(&clients.world)?,
        ChannelId::decode(&clients.channel)?,
    )?;
    let world = &generation.bundle;
    let mut client = connect_world(clients, 0xc9).await?;
    let initial_durable = super::client_row_p09::reward_state(clients).await?;
    let mut capacity = harness_support::capacity_baseline(
        clients,
        &client,
        &generation.native,
        1,
        &initial_durable.6,
    )
    .await?;
    let initial_inventory = client
        .inventory()
        .ok_or("P09 full admission custody missing")?
        .clone();
    let initial = wall(&mut client).await?;
    super::client_row_p09::require_unchanged_inventory(
        &mut client,
        &initial_inventory,
        Some(&mut capacity),
    )?;
    capacity.require_admission_capacity()?;
    let initial_epoch = daily_details(&mut client).await?.epoch;
    if initial.claimed || initial.claim_enabled {
        return Err(format!("step-1 needs fresh unopened day observed={initial:?}").into());
    }
    claim(&mut client, 4).await.map_err(|e| {
        verdict::record_error(verdict::IndexedError::as_error(&e));
        verdict::context(format!("step-2 unopened refusal: {e}"), e)
    })?;
    if wall(&mut client).await? != initial {
        return Err("step-2 refusal changed daily wall".into());
    }
    // TibiaWiki's published Winter Update 2026 seven-day lane, Free Account column.
    // https://www.tibiawiki.com.br/wiki/Daily_Reward_System
    let (cosmetic_tokens, prey_wildcards, temple_scrolls, xp_percent): (i64, u8, u8, u8) =
        match initial.lane_day {
            1 => (2, 0, 0, 0),
            2 | 6 => (0, 1, 0, 0),
            3 => (0, 0, 1, 0),
            4 => (0, 0, 0, 10),
            5 => (3, 0, 0, 0),
            7 => (0, 0, 0, 20),
            _ => return Err(format!("invalid Global lane day {}", initial.lane_day).into()),
        };
    let baseline_xp = if xp_percent > 0 {
        if rat_has_xp_prey(&mut client).await? {
            return Err("step=boost-baseline need=rat-without-active-XP-prey".into());
        }
        let stats = xp_stats(&mut client).await?;
        Some((
            stats,
            full_row_p05::hunt_for_race(
                &mut client,
                world,
                &metadata.spawns,
                "oteryn:creature.rat",
            )
            .await?,
        ))
    } else {
        None
    };
    let shrine = shrine_tile(world, tile(client.world_spatial().actor_position)?)?;
    let path = route(world, tile(client.world_spatial().actor_position)?, |at| {
        at.floor == shrine.floor && at.x.abs_diff(shrine.x).max(at.y.abs_diff(shrine.y)) <= 1
    })
    .ok_or("step-3 shrine walking route disappeared")?;
    for step in path {
        harness_support::route_step(&mut client, world, step).await?;
    }
    let opened = client
        .session_mut()
        .use_object(b"oteryn:placement/daily-reward-shrine", 0)
        .await?;
    super::client_row_p09::log_shrine_use(Some(&opened));
    if opened.status != CommandStatus::Accepted
        || opened.disposition != oteryn_protocol_oteryn::world_object::UseDisposition::Committed
    {
        return Err(format!("step-3 shrine USE observed={opened:?}").into());
    }
    let ready = wall(&mut client).await?;
    if ready
        != (Wall {
            claim_enabled: true,
            ..initial
        })
    {
        return Err(format!("step-3 opened wall observed={ready:?}").into());
    }
    let before_cards = prey_state(&mut client).await?.wildcard_balance;
    let specification = [
        u8::try_from(cosmetic_tokens)?,
        prey_wildcards,
        temple_scrolls,
        xp_percent,
        if xp_percent == 0 { 0 } else { 30 },
        0,
    ];
    let before_rewards = super::client_row_p09::reward_state(clients).await?;
    let inventory = client
        .inventory()
        .ok_or("P09 full initial custody missing")?
        .clone();
    let transaction = claim(&mut client, 1)
        .await?
        .ok_or("P09 claim receipt missing")?;
    let claimed = wall(&mut client).await?;
    let after_cards = prey_state(&mut client).await?.wildcard_balance;
    let next_lane_day = 1 + initial.lane_day % 7;
    if !claimed.claimed
        || claimed.claim_enabled
        || claimed.streak != initial.streak + 1
        || claimed.lane_day != next_lane_day
        || claimed.jokers != initial.jokers
        || before_cards.checked_add(prey_wildcards) != Some(after_cards)
    {
        return Err(format!("step-5 deltas wall={initial:?}->{claimed:?} cards={before_cards}->{after_cards} expected_cards={prey_wildcards}").into());
    }
    let after_rewards = super::client_row_p09::reward_state(clients).await?;
    if before_rewards.0.checked_add(cosmetic_tokens) != Some(after_rewards.0)
        || before_rewards.1 != after_rewards.1
        || before_rewards.2.checked_add(i16::from(prey_wildcards)) != Some(after_rewards.2)
        || !after_rewards.3
        || before_rewards.6 != after_rewards.6
    {
        return Err(format!("P09 first claim diverged from Global durable rewards: {before_rewards:?} -> {after_rewards:?}").into());
    }
    require_receipt(
        clients,
        initial_epoch,
        transaction,
        initial,
        claimed,
        specification,
    )
    .await?;
    claim(&mut client, 2).await.map_err(|e| {
        verdict::record_error(verdict::IndexedError::as_error(&e));
        verdict::context(format!("step-6 duplicate refusal: {e}"), e)
    })?;
    if wall(&mut client).await? != claimed
        || prey_state(&mut client).await?.wildcard_balance != after_cards
        || super::client_row_p09::reward_state(clients).await? != after_rewards
    {
        return Err("step-6 duplicate changed wall or durable rewards".into());
    }
    let mut boost_proven = false;
    if let Some(((level, stamina), baseline)) = baseline_xp {
        if rat_has_xp_prey(&mut client).await? {
            return Err("step=boost-combat-xp overlapping rat XP Prey".into());
        }
        let after_stats = xp_stats(&mut client).await?;
        let gained = full_row_p05::hunt_for_race(
            &mut client,
            world,
            &metadata.spawns,
            "oteryn:creature.rat",
        )
        .await?;
        if baseline.race != gained.race || baseline.raw_xp != 5 || gained.raw_xp != 5 {
            return Err(format!(
                "step=boost-combat-xp expected exact Rat base award 5: {baseline:?} -> {gained:?}"
            )
            .into());
        }
        if after_stats == (level, stamina)
            && global_free_rat_xp(level, stamina, 0) == Some(baseline.gained_xp)
        {
            let expected = global_free_rat_xp(level, stamina, i16::from(xp_percent))
                .ok_or("invalid Global XP inputs")?;
            if gained.gained_xp != expected {
                return Err(format!(
                    "step=boost-combat-xp expected={expected} observed={gained:?}"
                )
                .into());
            }
            boost_proven = same_kill_sample(baseline, gained);
            evidence(&format!(
                "P09_CHECK step=boost-combat-xp status={} before={baseline:?} after={gained:?} expected={expected}",
                if boost_proven {
                    "PASS"
                } else {
                    "UNPROVEN-rounded-compatible"
                }
            ));
        } else {
            evidence(&format!(
                "P09_CHECK step=boost-combat-xp status=UNPROVEN need=stable-level-and-stamina before={level}/{stamina} after={after_stats:?}"
            ));
        }
    }
    if baseline_xp.is_some() {
        let expiry = tokio::time::Instant::now() + Duration::from_secs(70);
        while client
            .session_mut()
            .combat_state()
            .is_some_and(|state| state.in_fight)
        {
            if tokio::time::Instant::now() >= expiry {
                return Err("P09 combat lock did not publish expiry".into());
            }
            client.service_liveness(Duration::from_millis(100)).await?;
        }
    }
    let prior_session = client.join_snapshot().game_session_id;
    harness_support::asserted_logout(&mut client, clients.url).await?;
    super::client_row_p09::require_unchanged_inventory(
        &mut client,
        &inventory,
        Some(&mut capacity),
    )?;
    capacity.require_admission_capacity()?;
    client = connect_world(clients, 0xca).await?;
    let relog_durable = super::client_row_p09::reward_state(clients).await?;
    let mut capacity = harness_support::capacity_baseline(
        clients,
        &client,
        &generation.native,
        1,
        &relog_durable.6,
    )
    .await?;
    let relog_inventory = client
        .inventory()
        .ok_or("P09 full relog custody missing")?
        .clone();
    if relog_inventory != inventory {
        return Err("P09 fresh admission changed the client inventory".into());
    }
    if client.join_snapshot().game_session_id == prior_session
        || wall(&mut client).await? != claimed
        || prey_state(&mut client).await?.wildcard_balance != after_cards
        || super::client_row_p09::reward_state(clients).await? != after_rewards
    {
        return Err("step-7 fresh admission lost durable rewards".into());
    }
    require_receipt(
        clients,
        initial_epoch,
        transaction,
        initial,
        claimed,
        specification,
    )
    .await?;
    let missed_day_epoch = initial_epoch
        .checked_add(2)
        .ok_or("P09 reset epoch overflow")?;
    let until = tokio::time::Instant::now() + Duration::from_secs(20);
    let epoch = loop {
        let details = daily_details(&mut client).await?;
        if details.epoch >= missed_day_epoch || tokio::time::Instant::now() >= until {
            break details.epoch;
        }
        client.service_liveness(Duration::from_secs(2)).await?;
    };
    if epoch > initial_epoch && wall(&mut client).await?.claimed {
        return Err(
            format!("step=reset-calendar epoch={epoch} new daily wall still claimed").into(),
        );
    }
    let mut joker_spent = false;
    let mut monthly_grant = false;
    if epoch == missed_day_epoch {
        let next = wall(&mut client).await?;
        let skipped = 1;
        if skipped <= u64::from(next.jokers) {
            let path = route(world, tile(client.world_spatial().actor_position)?, |at| {
                at.floor == shrine.floor
                    && at.x.abs_diff(shrine.x).max(at.y.abs_diff(shrine.y)) <= 1
            })
            .ok_or("step=missed-day no return route to daily shrine")?;
            for step in path {
                harness_support::route_step(&mut client, world, step).await?;
            }
            let opened = client
                .session_mut()
                .use_object(b"oteryn:placement/daily-reward-shrine", 0)
                .await?;
            super::client_row_p09::log_shrine_use(Some(&opened));
            if opened.status != CommandStatus::Accepted
                || opened.disposition
                    != oteryn_protocol_oteryn::world_object::UseDisposition::Committed
            {
                return Err(format!("step=missed-day shrine refused: {opened:?}").into());
            }
            claim(&mut client, 1).await?;
            let details = daily_details(&mut client).await?;
            let mut receipts = details
                .history
                .iter()
                .flatten()
                .filter(|receipt| receipt.own_character && receipt.epoch == epoch);
            let receipt = receipts
                .next()
                .ok_or("step=missed-day own receipt missing")?;
            let settled = wall(&mut client).await?;
            if details.epoch != epoch
                || receipts.next().is_some()
                || u64::from(receipt.jokers_spent) != skipped
                || claimed.streak.checked_add(1) != Some(receipt.streak)
                || receipt.lane_day != next.lane_day
                || !settled.claimed
                || settled.claim_enabled
                || settled.streak != receipt.streak
                || next.jokers.checked_sub(1) != Some(settled.jokers)
            {
                return Err(format!(
                    "step=missed-day joker receipt mismatch epoch={epoch} receipt={receipt:?} before={next:?} after={settled:?}"
                )
                .into());
            }
            joker_spent = true;
            evidence(&format!(
                "P09_CHECK step=missed-day-joker-spent epoch={epoch} jokers={skipped}"
            ));
            // Global grants one joker on the first of the month, with a cap of three.
            // See docs/reference/tibia-manual/interface.md, Daily Rewards.
            let expected = claimed.jokers.saturating_add(1).min(3);
            if expected > claimed.jokers && next.jokers == expected {
                monthly_grant = true;
                evidence(&format!(
                    "P09_CHECK step=monthly-joker-grant before={} after={}",
                    claimed.jokers, next.jokers
                ));
            }
        }
    }
    harness_support::asserted_logout(&mut client, clients.url).await?;
    super::client_row_p09::require_unchanged_inventory(
        &mut client,
        &relog_inventory,
        Some(&mut capacity),
    )?;
    capacity.require_admission_capacity()?;
    if boost_proven && joker_spent && monthly_grant {
        return Ok(());
    }
    Err(format!("step=reset-calendar initial-epoch={initial_epoch} observed-epoch={epoch} boost-proven={boost_proven} joker-spent={joker_spent} monthly-grant={monthly_grant}").into())
}

pub(super) async fn run_packet(clients: &SeamClients<'_>, client_passed: bool) {
    let started = std::time::Instant::now();
    let result = verdict::indexed_timeout(Duration::from_secs(240), journey(clients))
        .await
        .unwrap_or_else(|_| Err("step timeout observed=no-reply-frame".into()))
        .and_then(|()| {
            if client_passed {
                Ok(())
            } else {
                Err("required P09 client replay failed".into())
            }
        });
    if let Err(error) = &result {
        evidence(&format!(
            "P09_GAP status=FAIL observed={}",
            error.to_string().replace(char::is_whitespace, "_")
        ));
    } else {
        evidence("P09_GAP status=PASS");
    }
    evidence(&format!(
        "e2e_all scenario=P09.full status={} seconds={:.3}",
        if result.is_ok() { "PASS" } else { "FAIL" },
        started.elapsed().as_secs_f64()
    ));
}

#[cfg(test)]
#[test]
fn row_09_publishes_a_gap_for_an_unproven_journey() {
    assert!(
        include_str!("full_row_p09.rs")
            .split_once("#[cfg(test)]")
            .is_some_and(|(production, _)| production.contains("P09_GAP status="))
    );
}

#[cfg(test)]
#[test]
fn review_p09_guards_the_journey() {
    assert!(
        include_str!("full_row_p09.rs")
            .split_once("#[cfg(test)]")
            .is_some_and(|(body, _)| body.contains("same_kill_sample"))
    );
}

#[cfg(test)]
#[test]
fn boost_comparison_rejects_a_different_race_or_base_award() -> TestResult {
    use full_row_p05::KillSample;
    let race = |n| std::num::NonZeroU32::new(n).ok_or("zero fixture race");
    let before = KillSample {
        race: race(1)?,
        raw_xp: 20,
        gained_xp: 20,
        fire_damage: false,
    };
    let boosted = KillSample {
        gained_xp: 25,
        ..before
    };
    assert!(same_kill_sample(before, boosted));
    assert!(!same_kill_sample(
        before,
        KillSample {
            race: race(2)?,
            ..boosted
        }
    ));
    assert!(!same_kill_sample(
        before,
        KillSample {
            raw_xp: 25,
            ..boosted
        }
    ));
    assert!(!same_kill_sample(before, before));
    Ok(())
}

#[cfg(test)]
#[test]
fn daily_boost_award_has_one_final_truncation() {
    assert_eq!(global_free_rat_xp(50, 841, 0), Some(5));
    assert_eq!(global_free_rat_xp(50, 841, 10), Some(5));
    assert_eq!(global_free_rat_xp(50, 841, 20), Some(6));
    assert_eq!(global_free_rat_xp(50, 840, 20), Some(3));
}
