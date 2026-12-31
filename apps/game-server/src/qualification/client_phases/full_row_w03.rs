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
//!    no inventory delta.
//! 5. Log out, obtain a fresh admission, and repeat OPEN/BROWSE; expect the collected death to be
//!    absent (and any uncollected, unexpired groups and inventory rewards to remain durable).
//! 6. With one uncollected group past its seven days, send OPEN, BROWSE and COLLECT_ALL; expect
//!    the group to be absent from the chest, both commands to answer `Expired` and no item.
//!
//! Steps 1 to 5 play a reward that the character earns. Seven days cannot pass in a row, so the
//! group of step 6 is a declared copy of the earned one, minted eight days ago and not collected.
use super::*;
use oteryn_dev_client::DevClientSession;
use oteryn_dev_client::client_runtime::{boss_encounter, boss_rewards};
use oteryn_protocol_oteryn::boss_rewards::{
    BossRewardStatus, BrowseRequest, CollectAllRequest,
};
use std::collections::BTreeMap;

const ACTIONS: &[&str] = &[
    "open-after-player-boss-kill",
    "browse-server-items-and-expiry",
    "collect-all-inventory-delta",
    "repeat-collect-refusal",
    "fresh-admission-durable-state",
    "expiry-refusal",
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
            evidence(&format!("W03_CHECK step={action} status=PASS observed={observed:?}"));
        }
    }

    fn finish(self, result: TestResult) {
        for action in ACTIONS {
            if !self.passed.contains(action) {
                evidence(&format!("W03_CHECK step={action} status=FAIL observed=not-proven"));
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

pub(super) async fn run_packet(row: &'static str, clients: &SeamClients<'_>) {
    character_prep::indexed_with_dedicated_character(
        row,
        clients,
        "NODE_BOOT_W03_ACCOUNT",
        async |clients, fixture| report(clients, fixture).await,
    )
    .await;
}

async fn report(clients: &SeamClients<'_>, fixture: &mut character_prep::PositionFixture) {
    character_prep::declare_seeded(
        "W03.full",
        "level-1000-knight,axe-220,royal-axe,phantasmal-axe,armour,health-and-strong-mana-potions,faceless-bane-placement,reward-chest-placement,uncollected-eight-day-old-copy-of-the-earned-reward",
        "Earn one boss reward and collect it at an authored chest within the row budget; an uncollected reward expires only after seven days",
    );
    let mut row = Row::new();
    let result = verdict::indexed_timeout(
        Duration::from_secs(1_400),
        verdict::observe(journey(&mut row, clients, fixture)),
    )
    .await;
    row.finish(match result {
        Ok(result) => result,
        Err(_) => Err("step=journey observed=timeout need=reachable-eligible-boss-and-reward-chest".into()),
    });
}

pub(super) async fn open(client: &mut DevClientSession) -> TestResult<boss_encounter::RewardChest> {
    let reply = client
        .session_mut()
        .settled_reply(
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

pub(super) fn earned_group<'a>(
    prior: &boss_encounter::RewardChest,
    opened: &'a boss_encounter::RewardChest,
) -> Option<&'a oteryn_protocol_oteryn::boss_encounter::BossRewardChestEntry> {
    opened.entries.iter().find(|group| {
        group.boss_key == super::full_row_w02::CREATURE
            && group.minted_at_unix_ms >= prior.now
            && !prior.entries.iter().any(|old| old.death == group.death)
    })
}

/// The knight comes from the fight with a backpack full of potion stacks. A player drops some of
/// them before opening the chest; the reward has at most ten things.
async fn make_room(client: &mut DevClientSession) -> TestResult {
    use oteryn_protocol_oteryn::item_view::{ItemMoveOutcome, WorldTilePosition};
    const KEPT_STACKS: usize = 6;
    let at = client.world_spatial().actor_position;
    let stacks: Vec<_> = client
        .inventory()
        .ok_or("step=make-room observed=no-inventory")?
        .entries
        .iter()
        .skip(KEPT_STACKS)
        .map(|entry| entry.handle)
        .collect();
    for source in &stacks {
        let intent = oteryn_dev_client::ItemMoveIntent {
            source: *source,
            destination: oteryn_dev_client::ItemMoveDestination::Ground(WorldTilePosition {
                x: at.x,
                y: at.y,
                floor: at.floor,
            }),
        };
        let (moved, ..) = character_prep::move_item_unless_busy(client, &intent).await?;
        if moved.outcome != ItemMoveOutcome::Moved {
            return Err(format!("step=make-room observed={moved:?}").into());
        }
        client.take_events();
    }
    evidence(&format!("W03_ROOM dropped={}", stacks.len()));
    Ok(())
}

pub(super) async fn approach_chest(
    clients: &SeamClients<'_>,
    fixture: &mut character_prep::PositionFixture,
    client: &mut DevClientSession,
    world: &BundleWorld,
) -> TestResult {
    const CHEST: &str = "oteryn:item.tibia.i19250";
    const OWNER: &str = "crates/gameplay/dispatch-quests/src/gameplay_transport/boss_rewards/physical.rs:12";
    let bytes = std::fs::read(required("NODE_BOOT_WORLD_BUNDLE")?)?;
    let placements = crate::qualification::client_world::walk_off_session(client, &bytes, |bytes| {
        let mut placements = Vec::new();
        oteryn_world_bundle::bundle::visit(bytes, |manifest, sector| {
            for tile in sector.tiles {
                if tile.items.iter().any(|item| {
                    item.depth == 0 && manifest.palette[item.palette as usize].key == CHEST
                }) {
                    placements.push(TilePos { x: tile.x, y: tile.y, floor: sector.floor });
                }
            }
            Ok(())
        })?;
        Ok(placements)
    })
    .await?;
    let beside = |at: TilePos| {
        placements.iter().any(|chest| {
            at.floor == chest.floor && at.x.abs_diff(chest.x).max(at.y.abs_diff(chest.y)) <= 1
        })
    };
    let start = placements
        .iter()
        .find_map(|&chest| character_prep::placement_start(world, chest, beside))
        .ok_or_else(|| format!("step=walk-to-reward-chest observed=no-fixture-approach authored={} need={CHEST} source={OWNER}", placements.len()))?;
    fixture.relocate(clients, client, start, "reward-chest").await?;
    walk_to(client, world, beside).await
}

async fn walk_to(
    client: &mut DevClientSession,
    world: &BundleWorld,
    goal: impl Fn(TilePos) -> bool,
) -> TestResult {
    let mut blocked = std::collections::BTreeSet::new();
    loop {
        client.take_events();
        let here = tile(client.world_spatial().actor_position)?;
        if goal(here) {
            return Ok(());
        }
        let occupied = visible_blocking_tiles(client);
        let path = route_avoiding(world, here, &goal, |at| {
            !blocked.contains(&at) && !occupied.contains(&at)
        })
        .ok_or_else(|| {
            format!("reward chest route unavailable from {here:?} blocked={blocked:?}")
        })?;
        let direction = *path.first().ok_or("empty reward chest route")?;
        let expected = destination(world, here, direction).ok_or("missing chest route landing")?;
        let reply = client.step_retrying(direction).await?;
        let actual = tile(client.world_spatial().actor_position)?;
        if reply.disposition == StepDisposition::Blocked && actual == here {
            blocked.insert(expected);
            continue;
        }
        harness_support::route_step_reply(&reply, here, expected, actual, || Ok(Vec::new()))?;
        client.take_events();
        client
            .session_mut()
            .service_liveness_discarding_events(Duration::from_millis(u64::from(
                reply.step_wait_ms,
            )))
            .await?;
    }
}

/// Reward chests stand in no-logout zones: walk to the nearest tile outside and log out there.
/// Returns the tile at the chest.
pub(super) async fn logout_outside_zone(
    client: &mut DevClientSession,
    world: &BundleWorld,
) -> TestResult<TilePos> {
    let at = tile(client.world_spatial().actor_position)?;
    walk_to(client, world, |goal| {
        world
            .base()
            .tile(goal.x, goal.y, goal.floor)
            .is_some_and(|tile| !tile.no_logout())
    })
    .await?;
    full_row_p05::logout_after_combat(client).await?;
    Ok(at)
}

pub(super) async fn return_to_chest(
    client: &mut DevClientSession,
    world: &BundleWorld,
    chest: TilePos,
) -> TestResult {
    walk_to(client, world, |goal| goal == chest).await
}

/// Copy one earned reward of a released character as an uncollected group minted eight days ago,
/// and return the death of the copy. The commands on it are played.
async fn seed_expired_copy(
    clients: &SeamClients<'_>,
    index: usize,
    death: [u8; 16],
) -> TestResult<[u8; 16]> {
    // The changed fields that a table does not have are ignored.
    macro_rules! copy_sql {
        ($table:literal, $owner:literal) => {
            concat!(
                "INSERT INTO ",
                $table,
                " SELECT (jsonb_populate_record(r, to_jsonb(r) || jsonb_build_object(
                    'death_id', encode($1,'hex')::uuid, 'minted_at', $2::bigint,
                    'expires_at', $2::bigint + $3::bigint,
                    'expired', false, 'collected_transaction_id', NULL))).*
                  FROM ",
                $table,
                " r WHERE r.death_id=encode($4,'hex')::uuid AND r.world_id=encode($5,'hex')::uuid AND ",
                $owner
            )
        };
    }
    const DAY_MS: i64 = 86_400_000;
    wait_character_released(clients, index).await?;
    let character = clients.characters[index].as_slice();
    let mut db = sqlx::PgConnection::connect(clients.url).await?;
    let mut tx = db.begin().await?;
    sqlx::query("SET LOCAL session_replication_role=replica")
        .execute(&mut *tx)
        .await?;
    let (copy, minted): (Vec<u8>, i64) = sqlx::query_as(
        "SELECT uuid_send(game_character_uuid_v7()),
                floor(extract(epoch FROM clock_timestamp())*1000)::bigint - $1",
    )
    .bind(8 * DAY_MS)
    .fetch_one(&mut *tx)
    .await?;
    for (statement, single) in [
        // The world's death row has no character; the parameter still needs its type.
        (
            copy_sql!("game_boss_reward_deaths", "$6::bytea IS NOT NULL"),
            true,
        ),
        (
            copy_sql!(
                "game_boss_reward_contributors",
                "r.character_id=encode($6,'hex')::uuid"
            ),
            true,
        ),
        (
            copy_sql!(
                "game_boss_reward_items",
                "r.character_id=encode($6,'hex')::uuid"
            ),
            false,
        ),
        (
            copy_sql!(
                "game_character_boss_reward_chests",
                "r.character_id=encode($6,'hex')::uuid"
            ),
            true,
        ),
    ] {
        let copied = sqlx::query(statement)
            .bind(copy.as_slice())
            .bind(minted)
            .bind(7 * DAY_MS)
            .bind(death.as_slice())
            .bind(clients.world.as_slice())
            .bind(character)
            .execute(&mut *tx)
            .await?
            .rows_affected();
        if copied == 0 || (single && copied != 1) {
            return Err(
                format!("step=expiry-seed observed=rows:{copied} statement={statement}").into(),
            );
        }
    }
    // The collected original counts no live item any more; the copy has all of them.
    sqlx::query(
        "UPDATE game_character_boss_reward_chests p
         SET item_count=(SELECT count(*) FROM game_boss_reward_items i
                         WHERE (i.character_id,i.world_id,i.death_id)=(p.character_id,p.world_id,p.death_id))
         WHERE p.death_id=encode($1,'hex')::uuid AND p.character_id=encode($2,'hex')::uuid",
    )
    .bind(copy.as_slice())
    .bind(character)
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(copy.as_slice().try_into()?)
}

/// The owner answers `Expired` for both commands on the seeded group and gives nothing.
async fn expired_group_is_refused(
    client: &mut DevClientSession,
    death: [u8; 16],
    opened: &boss_encounter::RewardChest,
) -> TestResult<String> {
    if opened.entries.iter().any(|group| group.death == death) {
        return Err("step=expiry-refusal observed=expired-group-still-listed-in-the-chest".into());
    }
    let before = inventory_quantities(client)?;
    let browse = boss_rewards::send(
        client.session_mut(),
        &boss_rewards::BossRewardsCommand::Browse(BrowseRequest {
            death,
            after_ordinal: 0,
        }),
    )
    .await?;
    let expired_at = match browse.reply {
        Some(boss_rewards::BossRewardsReply::Browse(reply))
            if reply.status == BossRewardStatus::Expired
                && reply.rows.is_empty()
                && reply.expires_at_unix_ms <= opened.now =>
        {
            reply.expires_at_unix_ms
        }
        observed => {
            return Err(format!(
                "step=expiry-refusal observed=browse-status:{:?},reply:{observed:?}",
                browse.status
            )
            .into());
        }
    };
    let collect = boss_rewards::send(
        client.session_mut(),
        &boss_rewards::BossRewardsCommand::CollectAll(CollectAllRequest { death: Some(death) }),
    )
    .await?;
    match collect.reply {
        Some(boss_rewards::BossRewardsReply::Collect(reply))
            if reply.status == BossRewardStatus::Expired
                && reply.moved == 0
                && reply.remaining == 0 => {}
        observed => {
            return Err(format!(
                "step=expiry-refusal observed=collect-status:{:?},reply:{observed:?}",
                collect.status
            )
            .into());
        }
    }
    // An item that was minted all the same would reach the client with the next events.
    client.service_liveness(Duration::from_secs(1)).await?;
    client.take_events();
    if inventory_quantities(client)? != before {
        return Err("step=expiry-refusal observed=inventory-changed-by-an-expired-reward".into());
    }
    Ok(format!("expired-at:{expired_at},server-now:{}", opened.now))
}

async fn journey(
    row: &mut Row,
    clients: &SeamClients<'_>,
    fixture: &mut character_prep::PositionFixture,
) -> TestResult {
    let mut client = super::full_row_w02::supplied_knight(clients).await?;
    let world = super::full_row_w02::lever_world(clients)?;
    let prior = open(&mut client).await?;
    super::full_row_w02::defeat_faceless_bane(clients, fixture, &mut client, world).await?;
    let before = open(&mut client).await?;
    let mut repeated_collection = None;
    let group = earned_group(&prior, &before).ok_or_else(|| format!(
        "step=open-after-player-boss-kill observed=no-new-Faceless-Bane-reward-group count={} need=personal-reward-for-this-defeat source=crates/gameplay/dispatch/src/gameplay_transport/kill_reward.rs",
        before.entries.len()
    ))?;
    let death = group.death;
    approach_chest(clients, fixture, &mut client, world).await?;
    {
        row.pass("open-after-player-boss-kill", (&group.boss_key, group.death));
        if group.expires_at_unix_ms.saturating_sub(group.minted_at_unix_ms)
            != boss_encounter::BOSS_REWARD_EXPIRY_MS
            || group.expires_at_unix_ms <= before.now
        {
            return Err(format!("step=expiry observed=invalid-group:{group:?}").into());
        }
        let browse = boss_rewards::send(
            client.session_mut(),
            &boss_rewards::BossRewardsCommand::Browse(BrowseRequest {
                death: group.death,
                after_ordinal: 0,
            }),
        )
        .await?;
        match browse.reply {
            Some(boss_rewards::BossRewardsReply::Browse(reply))
                if reply.status == BossRewardStatus::Ok
                    && reply.death == group.death
                    && reply.expires_at_unix_ms == group.expires_at_unix_ms
                    && !reply.rows.is_empty() =>
            {
                row.pass(
                    "browse-server-items-and-expiry",
                    (reply.rows.len(), reply.expires_at_unix_ms),
                );
            }
            observed => {
                return Err(format!(
                    "step=browse-server-items-and-expiry observed=status:{:?},reply:{observed:?}",
                    browse.status
                )
                .into());
            }
        }
    }

    // A concrete unknown death exercises the private-handle refusal through the same native
    // BROWSE route. This is sent even when OPEN proves that node boot has no earned group.
    let unknown = [0x57; 16];
    let refused = boss_rewards::send(
        client.session_mut(),
        &boss_rewards::BossRewardsCommand::Browse(BrowseRequest {
            death: unknown,
            after_ordinal: 0,
        }),
    )
    .await?;
    let refused_status = match refused.reply {
        Some(boss_rewards::BossRewardsReply::Browse(reply)) => reply.status,
        _ => {
            return Err(format!(
                "step=unknown-death-refusal observed=status:{:?},missing-browse-frame",
                refused.status
            )
            .into());
        }
    };
    if !matches!(
        refused_status,
        BossRewardStatus::OutOfReach | BossRewardStatus::Rejected | BossRewardStatus::Empty
    ) {
        return Err(format!(
            "step=unknown-death-refusal observed=reward-status:{refused_status:?}"
        )
        .into());
    }

    // COLLECT_ALL is also a real mechanic attempt, not a source-derived probe. With no nearby
    // physical chest the expected runtime observation is OutOfReach and no mint.
    make_room(&mut client).await?;
    let inventory_before = inventory_quantities(&client)?;
    let collect = boss_rewards::send(
        client.session_mut(),
        &boss_rewards::BossRewardsCommand::CollectAll(CollectAllRequest { death: Some(death) }),
    )
    .await?;
    let collect_reply = match collect.reply {
        Some(boss_rewards::BossRewardsReply::Collect(reply)) => reply,
        _ => {
            return Err(format!(
                "step=collect-all observed=status:{:?},missing-collect-frame",
                collect.status
            )
            .into());
        }
    };
    evidence(&format!(
        "W03_ATTEMPT command=COLLECT_ALL reply={collect_reply:?} groups={}",
        before.entries.len()
    ));

    if collect_reply.status == BossRewardStatus::Ok
        && collect_reply.moved > 0
        && collect_reply.remaining == 0
        && inventory_quantities(&client)? != inventory_before
    {
        row.pass("collect-all-inventory-delta", collect_reply);
        let inventory_after = inventory_quantities(&client)?;
        let repeated = boss_rewards::send(
            client.session_mut(),
            &boss_rewards::BossRewardsCommand::CollectAll(CollectAllRequest {
                death: Some(death),
            }),
        )
        .await?;
        match repeated.reply {
            Some(boss_rewards::BossRewardsReply::Collect(reply))
                if reply.status == BossRewardStatus::Empty
                    && reply.moved == 0
                    && reply.remaining == 0
                    && inventory_quantities(&client)? == inventory_after =>
            {
                row.pass("repeat-collect-refusal", reply);
                repeated_collection = Some(reply);
            }
            observed => {
                return Err(format!(
                    "step=repeat-collect-refusal observed=status:{:?},reply:{observed:?}",
                    repeated.status
                )
                .into());
            }
        }
    }

    let chest = logout_outside_zone(&mut client, world).await?;
    drop(client);
    let expired = match repeated_collection {
        Some(_) => Some(seed_expired_copy(clients, 1, death).await?),
        None => None,
    };
    let mut fresh = connect_world(clients, 0xf9).await?;
    let after = open(&mut fresh).await?;
    if repeated_collection.is_some() && !after.entries.iter().eq(before.entries.iter().filter(|group| group.death != death)) {
        return Err("step=fresh-admission observed=collected-death-retained-or-uncollected-group-changed".into());
    }
    if repeated_collection.is_none() && !same_chest(&before, &after) {
        return Err("step=fresh-admission observed=reward-chest-snapshot-changed-without-accepted-collection".into());
    }
    row.pass("fresh-admission-durable-state", after.entries.len());
    return_to_chest(&mut fresh, world, chest).await?;
    let refusal = match expired {
        Some(expired) => Some(expired_group_is_refused(&mut fresh, expired, &after).await),
        None => None,
    };
    logout_outside_zone(&mut fresh, world).await?;

    if let Some(refusal) = refusal {
        row.pass("expiry-refusal", refusal?);
        return Ok(());
    }
    Err(format!(
        "step=collect-all-inventory-delta observed={collect_reply:?};need=reward-collected-at-authored-reward-chest"
    )
    .into())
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

fn same_chest(
    left: &boss_encounter::RewardChest,
    right: &boss_encounter::RewardChest,
) -> bool {
    left.entries == right.entries
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn boss_reward_must_be_new_and_belong_to_the_fought_boss() {
        let reward = oteryn_protocol_oteryn::boss_encounter::BossRewardChestEntry {
            death: v7(7, 1),
            boss_key: "oteryn:creature.faceless_bane".into(),
            minted_at_unix_ms: 9,
            expires_at_unix_ms: 9 + boss_encounter::BOSS_REWARD_EXPIRY_MS,
            item_count: 1,
        };
        let prior = boss_encounter::RewardChest { now: 10, entries: vec![reward.clone()] };
        let mut other = reward.clone();
        other.death = v7(7, 2);
        other.boss_key = "oteryn:creature.the_primal_menace".into();
        let mut opened = boss_encounter::RewardChest { now: 11, entries: vec![reward.clone(), other] };
        assert_eq!(earned_group(&prior, &opened), None);
        let mut new = reward;
        new.death = v7(7, 3);
        new.minted_at_unix_ms = 11;
        new.expires_at_unix_ms = 11 + boss_encounter::BOSS_REWARD_EXPIRY_MS;
        opened.entries.push(new.clone());
        assert_eq!(earned_group(&prior, &opened), Some(&new));
    }

    #[test]
    fn durable_comparison_ignores_only_server_observation_time() {
        let left = boss_encounter::RewardChest {
            now: 10,
            entries: Vec::new(),
        };
        let right = boss_encounter::RewardChest {
            now: 11,
            entries: Vec::new(),
        };
        assert!(same_chest(&left, &right));
    }
}
