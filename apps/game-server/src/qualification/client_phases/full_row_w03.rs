//! W03 player scenario, derived from the W03 audit/matrix row and the native
//! `boss_rewards`/`kill_reward` owners:
//!
//! 1. Through ordinary movement and combat, participate in and defeat an eligible boss; expect
//!    its death to produce a private reward-chest group with a seven-day expiry.
//! 2. Send BOSS_REWARD_OPEN and page the chest; expect the boss/death identity, expiry and item
//!    count supplied by the server, then BROWSE that death and assert its item rows.
//! 3. At a reachable authored reward chest, send COLLECT_ALL for that death; expect an accepted
//!    `Ok` reply, positive moved count, zero remaining count and matching inventory deltas.
//! 4. Repeat COLLECT_ALL for the same death; expect the refusal path (`Empty`) with zero moved and
//!    no inventory delta. An expired group must instead return `Expired` and mint nothing.
//! 5. Log out, obtain a fresh admission, and repeat OPEN/BROWSE; expect the collected death to be
//!    absent (and any uncollected, unexpired groups and inventory rewards to remain durable).
//!
//! The node journey never manufactures a death, reward, clock or item. It sends the native
//! commands even when the provisioned character has no boss entitlement, and reports that
//! observed server state rather than turning a source audit into a verdict.
use super::*;
use oteryn_dev_client::DevClientSession;
use oteryn_dev_client::client_runtime::{boss_encounter, boss_rewards};
use oteryn_protocol_oteryn::boss_rewards::{BossRewardStatus, BrowseRequest, CollectAllRequest};
use std::collections::BTreeMap;

const ACTIONS: &[&str] = &[
    "open-after-player-boss-kill",
    "browse-server-items-and-expiry",
    "collect-all-inventory-delta",
    "repeat-collect-refusal",
    "fresh-admission-durable-state",
];

struct Row {
    passed: std::collections::BTreeSet<&'static str>,
    started: std::time::Instant,
}

impl Row {
    fn new() -> Self {
        Self {
            passed: std::collections::BTreeSet::new(),
            started: std::time::Instant::now(),
        }
    }

    fn pass(&mut self, action: &'static str, observed: impl std::fmt::Debug) {
        if ACTIONS.contains(&action) && self.passed.insert(action) {
            evidence(&format!(
                "W03_CHECK step={action} status=PASS observed={observed:?}"
            ));
        }
    }

    fn finish(self, result: TestResult) {
        for action in ACTIONS {
            if !self.passed.contains(action) {
                evidence(&format!(
                    "W03_CHECK step={action} status=FAIL observed=not-proven"
                ));
            }
        }
        if let Err(error) = &result {
            evidence(&format!("W03_OBSERVED status=FAIL detail={error}"));
            evidence(&format!("W03_GAP {error}"));
        }
        evidence(&format!(
            "e2e_all scenario=W03.full status={} seconds={:.3} evidence=runtime-native-boss-reward-commands",
            if result.is_ok() && self.passed.len() == ACTIONS.len() {
                "PASS"
            } else {
                "FAIL"
            },
            self.started.elapsed().as_secs_f64(),
        ));
    }
}

pub(super) async fn run_packet(clients: &SeamClients<'_>) {
    let mut row = Row::new();
    let result = verdict::indexed_timeout(
        Duration::from_secs(420),
        verdict::observe(oteryn_dev_client::native_session::QUALIFICATION_WIRE.scope(
            std::cell::RefCell::new(Vec::new()),
            journey(&mut row, clients),
        )),
    )
    .await;
    row.finish(match result {
        Ok(result) => result,
        Err(_) => Err(
            "step=journey observed=timeout need=reachable-eligible-boss-and-reward-chest".into(),
        ),
    });
}

pub(super) async fn open(client: &mut DevClientSession) -> TestResult<boss_encounter::RewardChest> {
    let reply = client
        .session_mut()
        .gated_command(
            boss_encounter::CAPABILITY_BOSS_ENCOUNTER_V1,
            boss_encounter::COMMAND_TYPE_BOSS_REWARD_OPEN,
            &boss_encounter::encode_reward_chest_query(None)
                .map_err(|error| format!("reward OPEN encode: {error:?}"))?,
        )
        .await?;
    if reply.status != CommandStatus::Accepted {
        return Err(format!("step=open observed=status:{:?}", reply.status).into());
    }
    boss_encounter::decode_rewards(&reply.payload)
        .ok_or_else(|| "step=open observed=missing-or-malformed-reward-chest-frame".into())
}

fn earned_group<'a>(
    prior: &boss_encounter::RewardChest,
    opened: &'a boss_encounter::RewardChest,
) -> Option<&'a oteryn_protocol_oteryn::boss_encounter::BossRewardChestEntry> {
    opened.entries.iter().find(|group| {
        group.boss_key == super::full_row_w02::BOSS
            && group.minted_at_unix_ms >= prior.now
            && group.item_count > 0
            && !prior.entries.iter().any(|old| old.death == group.death)
    })
}

/// The Global Reward Chest object (Tibia Fandom), resolved to authored map identities.
const CHEST: &str = "oteryn:item.tibia.i19250";

fn chest_placements(bytes: &[u8]) -> TestResult<Vec<(TilePos, u64)>> {
    let mut placements = Vec::new();
    oteryn_world_bundle::bundle::visit(bytes, |manifest, sector| {
        for tile in sector.tiles {
            let at = TilePos {
                x: tile.x,
                y: tile.y,
                floor: sector.floor,
            };
            for (ordinal, item) in tile.items.iter().filter(|item| item.depth == 0).enumerate() {
                if manifest.palette[item.palette as usize].key == CHEST
                    && let Ok(ordinal) = u8::try_from(ordinal)
                    && let Some(placement) = crate::map::view::placement_key(at, ordinal)
                {
                    placements.push((at, placement));
                }
            }
        }
        Ok(())
    })?;
    Ok(placements)
}

fn chest_at(placements: &[(TilePos, u64)], at: TilePos) -> Option<u64> {
    placements
        .iter()
        .filter_map(|(pos, placement)| {
            let distance = at.x.abs_diff(pos.x).max(at.y.abs_diff(pos.y));
            (at.floor == pos.floor && distance <= 1).then_some((distance, *placement))
        })
        .min()
        .map(|(_, placement)| placement)
}

pub(super) fn assert_away_from_chest(client: &DevClientSession) -> TestResult {
    let bytes = std::fs::read(required("NODE_BOOT_WORLD_BUNDLE")?)?;
    let at = tile(client.world_spatial().actor_position)?;
    if chest_at(&chest_placements(&bytes)?, at).is_some() {
        return Err(format!("remote collection position {at:?} is within chest reach").into());
    }
    Ok(())
}

pub(super) async fn approach_chest(
    client: &mut DevClientSession,
    clients: &SeamClients<'_>,
) -> TestResult<u64> {
    let bytes = std::fs::read(required("NODE_BOOT_WORLD_BUNDLE")?)?;
    let placements = chest_placements(&bytes)?;
    let pin = serde_json::from_slice(&std::fs::read(required("NODE_BOOT_WORLD_PIN")?)?)?;
    let world = load_world(
        bytes,
        &pin,
        WorldId::decode(&clients.world)?,
        ChannelId::decode(&clients.channel)?,
    )?;
    let from = tile(client.world_spatial().actor_position)?;
    let path = route(world, from, |at| chest_at(&placements, at).is_some()).ok_or_else(|| {
        format!(
            "step=walk-to-reward-chest observed=no-route from={from:?} authored={} need={CHEST}",
            placements.len()
        )
    })?;
    let at = harness_support::walk_exact(client, world, &path).await?;
    let placement =
        chest_at(&placements, at).ok_or("planned route did not reach a reward chest")?;
    evidence(&format!("W03_CHEST placement={placement} use_from={at:?}"));
    Ok(placement)
}

pub(super) async fn wait_until_out_of_fight(client: &mut DevClientSession) -> TestResult {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(65);
    loop {
        if client
            .session_mut()
            .combat_state()
            .is_some_and(|state| !state.in_fight && state.target.is_none())
        {
            evidence(&format!(
                "W03_COMBAT_CLEAR server_sequence={}",
                client.last_server_sequence()
            ));
            return Ok(());
        }
        if tokio::time::Instant::now() >= deadline {
            return Err("W03 expected published combat lock clearance before logout".into());
        }
        client.service_liveness(Duration::from_millis(25)).await?;
        client.take_events();
    }
}

/// Establish the offline starting position for W03, then walk the final authored step.
pub(super) async fn connect_at_boss_approach(
    clients: &SeamClients<'_>,
    character_index: usize,
    tag: u8,
) -> TestResult<DevClientSession> {
    use sqlx::Connection as _;

    const APPROACH: TilePos = TilePos {
        x: 33638,
        y: 32561,
        floor: -13,
    };
    const LEVER: TilePos = TilePos {
        x: 33638,
        y: 32562,
        floor: -13,
    };
    let mut initial = connect_character(clients, tag, character_index).await?;
    harness_support::asserted_logout(&mut initial, clients.url).await?;

    let character = &clients.characters[character_index];
    let mut database = sqlx::PgConnection::connect(clients.url).await?;
    let updated = sqlx::query(
        "UPDATE game_character_last_positions AS p
         SET tile_x=$3, tile_y=$4, tile_floor=$5, write_sequence=write_sequence+1
         WHERE p.character_id=encode($1,'hex')::uuid AND p.world_id=encode($2,'hex')::uuid
           AND NOT EXISTS (
               SELECT 1 FROM game_durability_reconnect_sessions AS s
               WHERE s.character_id=p.character_id AND s.world_id=p.world_id AND s.session_state<>3
           )",
    )
    .bind(character.as_slice())
    .bind(clients.world.as_slice())
    .bind(i32::from(APPROACH.x))
    .bind(i32::from(APPROACH.y))
    .bind(i16::from(APPROACH.floor.unsigned_abs()))
    .execute(&mut database)
    .await?;
    if updated.rows_affected() != 1 {
        return Err("W03 requires exactly one saved offline world position".into());
    }
    evidence(&format!(
        "FIXTURE_PLACEMENT row=W03 character={} position={APPROACH:?} reason=faceless-bane-approach",
        super::uuid_text(character)
    ));
    database.close().await?;

    let mut client = connect_character(clients, tag, character_index).await?;
    if tile(client.world_spatial().actor_position)? != APPROACH {
        return Err("W03 admission did not restore the authored approach position".into());
    }
    harness_support::route_step_expected(&mut client, StepDirection::South, LEVER).await?;
    Ok(client)
}

async fn journey(row: &mut Row, clients: &SeamClients<'_>) -> TestResult {
    let mut client = connect_at_boss_approach(clients, 0, 0xf8).await?;
    let prior = open(&mut client).await?;
    super::full_row_w02::defeat_faceless_bane(&mut client, clients, true).await?;
    let before = open(&mut client).await?;
    if !prior.entries.is_empty() || before.entries.len() != 1 {
        return Err("W03 expected exactly one reward group from the one live kill".into());
    }
    let group = earned_group(&prior, &before).ok_or_else(|| format!(
        "step=open-after-player-boss-kill observed=no-new-Faceless-Bane-reward-group count={} need=personal-reward-for-this-defeat source=crates/gameplay/dispatch/src/gameplay_transport/kill_reward.rs",
        before.entries.len()
    ))?;
    let death = group.death;
    let placement = approach_chest(&mut client, clients).await?;
    use super::client_row_w03::{
        assert_collection_custody, assert_item_publications, durable_items, wire_cursor,
    };
    use sqlx::Connection as _;
    let mut database = sqlx::PgConnection::connect(clients.url).await?;
    let character = &clients.characters[0];
    let durable_before = durable_items(&mut database, character).await?;
    let collect_wire = wire_cursor()?;
    row.pass(
        "open-after-player-boss-kill",
        (&group.boss_key, death, placement),
    );
    if group
        .expires_at_unix_ms
        .checked_sub(group.minted_at_unix_ms)
        != Some(super::client_row_w03::REWARD_LIFETIME_MS)
        || group.expires_at_unix_ms <= before.now
    {
        return Err(format!("step=expiry observed=invalid-group:{group:?}").into());
    }
    let browse = boss_rewards::send(
        client.session_mut(),
        &boss_rewards::BossRewardsCommand::Browse(BrowseRequest {
            death,
            after_ordinal: 0,
        }),
    )
    .await?;
    let rows = match browse.reply {
        Some(boss_rewards::BossRewardsReply::Browse(reply))
            if browse.status == CommandStatus::Accepted
                && reply.status == BossRewardStatus::Ok
                && reply.death == death
                && reply.expires_at_unix_ms == group.expires_at_unix_ms
                && !reply.more
                && !reply.rows.is_empty()
                && reply.rows.len() == usize::try_from(group.item_count)?
                && reply
                    .rows
                    .windows(2)
                    .all(|pair| pair[0].ordinal < pair[1].ordinal) =>
        {
            reply.rows
        }
        observed => {
            return Err(format!(
                "step=browse observed={observed:?} status={:?}",
                browse.status
            )
            .into());
        }
    };
    row.pass(
        "browse-server-items-and-expiry",
        (&rows, group.expires_at_unix_ms),
    );

    let mut expected_inventory = inventory_quantities(&client)?;
    for item in &rows {
        *expected_inventory
            .entry(item.definition_reference)
            .or_default() += u64::from(item.quantity);
    }
    let collect =
        boss_rewards::BossRewardsCommand::CollectAll(CollectAllRequest { death: Some(death) });
    let collect_id = client.session_mut().next_command_id();
    let result = boss_rewards::send(client.session_mut(), &collect).await?;
    let collect_sequence = client.last_server_sequence();
    let collected = match result.reply {
        Some(boss_rewards::BossRewardsReply::Collect(reply))
            if result.status == CommandStatus::Accepted
                && reply.status == BossRewardStatus::Ok
                && usize::from(reply.moved) == rows.len()
                && reply.remaining == 0 =>
        {
            reply
        }
        observed => {
            return Err(format!(
                "step=collect observed={observed:?} status={:?}",
                result.status
            )
            .into());
        }
    };
    let deadline = tokio::time::Instant::now() + Duration::from_secs(3);
    while inventory_quantities(&client)? != expected_inventory
        && tokio::time::Instant::now() < deadline
    {
        client.service_liveness(Duration::from_millis(25)).await?;
    }
    if inventory_quantities(&client)? != expected_inventory {
        return Err("step=collect observed=incorrect-inventory".into());
    }
    row.pass("collect-all-inventory-delta", collected);
    let delivered = client
        .inventory()
        .cloned()
        .ok_or("missing delivered inventory")?;
    let repeat_id = client.session_mut().next_command_id();
    let repeated = boss_rewards::send(client.session_mut(), &collect).await?;
    evidence(&format!(
        "W03_REFUSAL step=repeat-collect command_id={repeat_id} server_sequence={} response={repeated:?}",
        client.last_server_sequence(),
    ));
    match repeated.reply {
        Some(boss_rewards::BossRewardsReply::Collect(reply))
            if repeated.status == CommandStatus::Accepted
                && reply.status == BossRewardStatus::Empty
                && reply.moved == 0
                && reply.remaining == 0
                && client.inventory() == Some(&delivered) =>
        {
            row.pass("repeat-collect-refusal", reply)
        }
        observed => {
            return Err(format!(
                "step=repeat-collect observed={observed:?} status={:?}",
                repeated.status
            )
            .into());
        }
    }
    let session = client.join_snapshot().game_session_id;
    wait_until_out_of_fight(&mut client).await?;
    harness_support::asserted_logout(&mut client, clients.url).await?;
    assert_item_publications(collect_wire, Some(collect_sequence))?;
    let durable_after = durable_items(&mut database, character).await?;
    if !durable_before
        .iter()
        .all(|entry| durable_after.binary_search(entry).is_ok())
        || durable_after.len() != durable_before.len() + 2 * rows.len()
    {
        return Err("step=collect observed=unexpected-durable-inventory-custody".into());
    }
    let mut fresh = connect_character(clients, 0xf9, 0).await?;
    let after = open(&mut fresh).await?;
    if fresh.join_snapshot().game_session_id == session
        || !after
            .entries
            .iter()
            .eq(before.entries.iter().filter(|group| group.death != death))
        || !fresh.inventory().is_some_and(|inventory| {
            super::client_row_w03::same_inventory_contents(&delivered, inventory)
        })
    {
        return Err("step=fresh-admission observed=inventory-or-reward-chest-changed".into());
    }
    if durable_items(&mut database, character).await? != durable_after {
        return Err("step=fresh-admission observed=unexpected-durable-inventory-custody".into());
    }
    assert_collection_custody(
        &mut database,
        character,
        session.as_bytes(),
        collect_id,
        &death,
        placement,
        &rows,
    )
    .await?;
    harness_support::asserted_logout(&mut fresh, clients.url).await?;
    row.pass("fresh-admission-durable-state", after.entries.len());

    Err(format!("step=expiry-refusal observed=fresh-server-now:{} need=separate-uncollected-player-earned-death-past-seven-day-expiry source=crates/gameplay/durability/src/durability/reward_claim_mint/boss_reward/store.rs:21", after.now).into())
}

pub(super) fn inventory_quantities(client: &DevClientSession) -> TestResult<BTreeMap<u32, u64>> {
    let mut quantities = BTreeMap::new();
    for entry in &client
        .inventory()
        .ok_or("step=inventory-delta observed=missing-inventory-frame")?
        .entries
    {
        *quantities
            .entry(entry.item_definition_ref.get())
            .or_default() += u64::from(entry.count.get());
    }
    Ok(quantities)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn boss_reward_must_be_new_and_belong_to_the_fought_boss() {
        let reward = oteryn_protocol_oteryn::boss_encounter::BossRewardChestEntry {
            death: v7(7, 1),
            boss_key: "oteryn:boss.faceless_bane".into(),
            minted_at_unix_ms: 9,
            expires_at_unix_ms: 9 + super::super::client_row_w03::REWARD_LIFETIME_MS,
            item_count: 1,
        };
        let prior = boss_encounter::RewardChest {
            now: 10,
            entries: vec![reward.clone()],
        };
        let mut other = reward.clone();
        other.death = v7(7, 2);
        other.boss_key = "oteryn:boss.the_primal_menace".into();
        let mut opened = boss_encounter::RewardChest {
            now: 11,
            entries: vec![reward.clone(), other],
        };
        assert_eq!(earned_group(&prior, &opened), None);
        let mut new = reward;
        new.death = v7(7, 3);
        new.minted_at_unix_ms = 11;
        new.expires_at_unix_ms = 11 + super::super::client_row_w03::REWARD_LIFETIME_MS;
        opened.entries.push(new.clone());
        assert_eq!(earned_group(&prior, &opened), Some(&new));
    }
}
