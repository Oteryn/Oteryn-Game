//! I06/I07 use the served spawn table for travel and the live client for all assertions.
use super::*;
use oteryn_dev_client::{DevClientSession, EntityDetail, EntityKind, SessionEvent};
use oteryn_protocol_oteryn::{
    attack::{AttackIntentDisposition, ChaseMode, FightModes},
    item_view::{ItemEntry, ItemHandle, ItemMoveOutcome},
    logout::LogoutResult,
    quick_loot::{self as loot, QuickLootAction as Action, QuickLootFilterMode as Filter},
    world_object::UseDisposition,
    world_spatial_entities::{EntityRef, WorldSpatialEntity},
};
use std::collections::BTreeSet;
use tokio::time::Instant;

const I06: &str = "I06";
const I07: &str = "I07";
pub(super) const COVERED_ROWS: &[&str] = &[I06, I07];

const WOLF_TILE: TilePos = TilePos {
    x: 32427,
    y: 32158,
    floor: -7,
};
const RAT: &str = "oteryn:creature.rat";
/// Harmless, always drops its leg, and its corpse has one decay stage of 90 seconds. A rat corpse
/// passes four stages in 670 seconds.
const COCKROACH: &str = "oteryn:creature.cockroach";

pub(in crate::qualification) struct Hunt<'a> {
    pub(in crate::qualification) world: &'static BundleWorld,
    pub(in crate::qualification) spawns: &'a oteryn_world_bundle::spawn::Table,
}

pub(super) struct Corpse {
    entity: WorldSpatialEntity,
    handle: ItemHandle,
    pub(super) entries: Vec<ItemEntry>,
}

fn nearby(a: TilePos, b: TilePos) -> bool {
    a.floor == b.floor && a.x.abs_diff(b.x).max(a.y.abs_diff(b.y)) <= 1
}

fn hunt_landing_available(at: TilePos, occupied: &BTreeSet<TilePos>) -> bool {
    route_available(at) && at != WOLF_TILE && !occupied.contains(&at)
}

async fn spawn_route(
    client: &mut DevClientSession,
    world: &'static BundleWorld,
    from: TilePos,
    approaches: &BTreeSet<TilePos>,
) -> TestResult<Result<Vec<TownAction>, usize>> {
    let occupied = occupied_tiles(client);
    let approaches = approaches.clone();
    off_session_task(client, move || {
        let goal = |at: TilePos| approaches.contains(&at) && hunt_landing_available(at, &occupied);
        // A player takes the sewer grate or ladder: the rats by the temple are under it.
        if let Some(path) = travel_path(world, from, goal, &occupied) {
            return Ok(path);
        }
        find_route(from, goal, |at, step| {
            destination(world, at, step).filter(|next| hunt_landing_available(*next, &occupied))
        })
        .map(|path| path.into_iter().map(TownAction::Step).collect())
    })
    .await
}

/// Walk to one of the approaches, detouring around bodies on the way. No detour exists to a
/// body standing on the chosen approach itself, so another approach is then planned.
/// `Err` carries the searched cell count when no route exists.
async fn walk_to_approach(
    client: &mut DevClientSession,
    world: &'static BundleWorld,
    approaches: &BTreeSet<TilePos>,
    sources: &BTreeSet<&str>,
    deadline: Instant,
) -> TestResult<Result<(), usize>> {
    let closed_until = deadline.min(Instant::now() + Duration::from_secs(30));
    loop {
        let from = tile(client.world_spatial().actor_position)?;
        let path = match spawn_route(client, world, from, approaches).await? {
            Ok(path) => path,
            // Bodies can close the only way out for a moment; they move on.
            Err(_) if Instant::now() < closed_until && !occupied_tiles(client).is_empty() => {
                client.service_liveness(Duration::from_millis(500)).await?;
                client.take_events();
                continue;
            }
            Err(visited) => return Ok(Err(visited)),
        };
        let goal = path.iter().try_fold(from, |at, action| match *action {
            TownAction::Step(step) => destination(world, at, step),
            TownAction::OpenDoor { key, .. } => {
                crate::map::view::placement_of(key).map(|(at, _)| at)
            }
            TownAction::ChangeFloor { landing, .. } => Some(landing),
        });
        let walked =
            town_actions::walk_town_actions_observed(client, world, &path, Some(deadline), |_| {})
                .await;
        let Err(error) = walked else {
            return Ok(Ok(()));
        };
        if Instant::now() >= deadline {
            return Err(format!(
                "hunt budget expired en route to {sources:?} from {from:?}: {error}"
            )
            .into());
        }
        if !goal.is_some_and(|goal| occupied_tiles(client).contains(&goal)) {
            return Err(error);
        }
    }
}

fn travel_path(
    world: &BundleWorld,
    from: TilePos,
    goal: impl Fn(TilePos) -> bool,
    occupied: &BTreeSet<TilePos>,
) -> Option<Vec<TownAction>> {
    town_actions::town_action_route_avoiding(world, from, goal, true, |at| {
        hunt_landing_available(at, occupied)
    })
}

async fn travel(
    client: &mut DevClientSession,
    world: &'static BundleWorld,
    goal: impl Fn(TilePos) -> bool + Send + 'static,
) -> TestResult {
    let from = tile(client.world_spatial().actor_position)?;
    let occupied = occupied_tiles(client);
    let path = off_session_task(client, move || {
        // A body in a narrow passage closes every way around it. It moves on, and the walk
        // waits for it, so take the way through it then.
        travel_path(world, from, &goal, &occupied)
            .or_else(|| travel_path(world, from, &goal, &BTreeSet::new()))
    })
    .await?
    .ok_or_else(|| format!("no served route from {from:?} avoiding {WOLF_TILE:?}"))?;
    town_actions::walk_town_actions(client, world, &path).await
}

#[test]
fn qualification_e2ef3_can_leave_the_rat_cellar() -> TestResult {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| -> Result<(), String> {
            let (world, _, _) = compiled_town_bundle().map_err(|error| error.to_string())?;
            let cellar = TilePos { x: 32369, y: 32212, floor: -8 };
            let path = travel_path(&world, cellar, |at| at == TOWN, &BTreeSet::new())
                .ok_or("no served return from the I07 rat cellar")?;
            assert!(path.iter().any(|action| {
                matches!(action, TownAction::ChangeFloor { landing, .. } if landing.floor == TOWN.floor)
            }));
            let arrival = path.into_iter().try_fold(cellar, |from, action| match action {
                TownAction::Step(step) => destination(&world, from, step),
                TownAction::OpenDoor { key, .. } => {
                    crate::map::view::placement_of(key).map(|(tile, _)| tile)
                }
                TownAction::ChangeFloor { landing, .. } => Some(landing),
            });
            assert_eq!(arrival, Some(TOWN));
            Ok(())
        })?
        .join()
        .map_err(|_| "I07 cellar return check panicked")??;
    Ok(())
}

pub(super) fn near_vendor_placement(actor: TilePos, placement: TilePos) -> bool {
    actor.floor == placement.floor
        && actor
            .x
            .abs_diff(placement.x)
            .max(actor.y.abs_diff(placement.y))
            <= 2
}

pub(super) async fn approach_vendor(
    client: &mut DevClientSession,
    world: &'static BundleWorld,
    name: &str,
    near_placement: impl Fn(TilePos) -> bool,
) -> TestResult<oteryn_dev_client::EntityRef> {
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        let here = tile(client.world_spatial().actor_position)?;
        let actor = client
            .world_entities()
            .into_iter()
            .flat_map(|entities| entities.others())
            .filter(|entry| entry.kind == EntityKind::Npc)
            .filter(|entry| {
                entry.display_name.is_some_and(|seen| {
                    seen.as_str()
                        .is_ok_and(|seen| seen.eq_ignore_ascii_case(name))
                })
            })
            .filter_map(|entry| {
                let at = tile(entry.position).ok()?;
                (at.floor == here.floor && near_placement(at)).then_some((at, entry.entity))
            })
            .min_by_key(|(at, _)| at.x.abs_diff(here.x).max(at.y.abs_diff(here.y)));
        if let Some((at, entity)) = actor {
            if here.x.abs_diff(at.x).max(here.y.abs_diff(at.y)) <= 3 {
                return Ok(entity);
            }
            travel(client, world, move |cell| {
                cell.floor == at.floor
                    && cell != at
                    && cell.x.abs_diff(at.x).max(cell.y.abs_diff(at.y)) <= 2
            })
            .await?;
        }
        if Instant::now() >= deadline {
            return Err(format!(
                "vendor {name} not talkable within two tiles of compiled placement from {here:?}"
            )
            .into());
        }
        client.service_liveness(Duration::from_millis(50)).await?;
        client.take_events();
    }
}

async fn settle(
    client: &mut DevClientSession,
    mut observe: impl FnMut(&mut DevClientSession) -> TestResult<bool>,
) -> TestResult {
    let deadline = Instant::now() + Duration::from_secs(5);
    while !observe(client)? {
        if Instant::now() >= deadline {
            return Err(format!(
                "delta deadline;inventory={:?};open-corpse={:?}",
                client.inventory(),
                client.open_container()
            )
            .into());
        }
        client.service_liveness(Duration::from_millis(50)).await?;
        client.take_events();
    }
    Ok(())
}

impl Hunt<'_> {
    pub(in crate::qualification) async fn kill(
        &self,
        client: &mut DevClientSession,
        deadline: Instant,
        sources: &BTreeSet<&str>,
    ) -> TestResult<(WorldSpatialEntity, ItemHandle)> {
        let names: Vec<_> = sources
            .iter()
            .filter_map(|key| key.strip_prefix("oteryn:creature."))
            .map(|name| name.replace('_', " "))
            .collect();
        if Instant::now() >= deadline {
            return Err(format!("hunt budget expired before routing to {sources:?}").into());
        }
        let world = self.world;
        let outside_pz = move |at: TilePos| {
            world
                .base()
                .tile(at.x, at.y, at.floor)
                .is_some_and(|ground| !ground.protection_zone())
        };
        let mut approaches = BTreeSet::new();
        for (point, _) in ordinary_spawn_points(self.spawns)
            .filter(|(at, key)| sources.contains(key) && outside_pz(*at))
        {
            for dx in -1..=1 {
                for dy in -1..=1 {
                    if let (Some(x), Some(y)) = (
                        point.x.checked_add_signed(dx),
                        point.y.checked_add_signed(dy),
                    ) {
                        let at = TilePos { x, y, ..point };
                        if at != point && outside_pz(at) {
                            approaches.insert(at);
                        }
                    }
                }
            }
        }
        if approaches.is_empty() {
            return Err(format!("no compiled non-protection approach to {sources:?}").into());
        }
        let from = tile(client.world_spatial().actor_position)?;
        walk_to_approach(client, self.world, &approaches, sources, deadline)
            .await?
            .map_err(|visited| {
                format!("no served route to {sources:?} from {from:?} after {visited} cells")
            })?;
        // A previous row may have depleted this spawn. Give its live
        // projection time to appear, then try a distinct approach.
        let mut search_again = Instant::now() + Duration::from_secs(5);
        let target = loop {
            let here = tile(client.world_spatial().actor_position)?;
            let candidate = client
                .world_entities()
                .into_iter()
                .flat_map(|entities| entities.others())
                .filter(|entry| entry.kind == EntityKind::Creature)
                .filter(|entry| {
                    entry.display_name.is_some_and(|name| {
                        name.as_str().is_ok_and(|name| {
                            names.iter().any(|wanted| name.eq_ignore_ascii_case(wanted))
                        })
                    })
                })
                .filter_map(|entry| {
                    let at = tile(entry.position).ok()?;
                    (here.floor == at.floor && outside_pz(at)).then_some((
                        *entry,
                        at,
                        here.x.abs_diff(at.x).max(here.y.abs_diff(at.y)),
                    ))
                })
                .min_by_key(|(_, _, distance)| *distance);
            if let Some((creature, at, _)) = candidate {
                if nearby(here, at) {
                    break creature;
                }
                travel(client, self.world, move |cell| {
                    outside_pz(cell) && nearby(cell, at) && cell != at
                })
                .await?;
            } else if Instant::now() >= search_again {
                approaches.retain(|cell| {
                    cell.floor != here.floor
                        || cell.x.abs_diff(here.x).max(cell.y.abs_diff(here.y)) > 8
                });
                if !approaches.is_empty() {
                    // With no route the current cell is watched for another interval.
                    let _ = walk_to_approach(client, self.world, &approaches, sources, deadline)
                        .await?;
                }
                search_again = Instant::now() + Duration::from_secs(5);
            }
            if Instant::now() >= deadline {
                return Err(format!("spawn depleted or no attackable {sources:?} reached at {here:?} by hunt deadline").into());
            }
            client.service_liveness(Duration::from_millis(100)).await?;
            client.take_events();
        };
        self.kill_target(client, deadline, sources, target).await
    }

    async fn kill_target(
        &self,
        client: &mut DevClientSession,
        deadline: Instant,
        sources: &BTreeSet<&str>,
        target: WorldSpatialEntity,
    ) -> TestResult<(WorldSpatialEntity, ItemHandle)> {
        let prior_modes = client
            .session_mut()
            .combat_state()
            .map_or(FightModes::DEFAULT, |state| state.modes);
        let modes = FightModes {
            chase: ChaseMode::Chase,
            ..prior_modes
        };
        let reply = client.session_mut().set_fight_modes(&modes).await?;
        if reply.status != CommandStatus::Accepted
            || reply.disposition != AttackIntentDisposition::Ok
        {
            return Err(format!("hunt chase mode refused: {reply:?}").into());
        }
        let mut position = target.position;
        let mut removed_at: Option<Instant> = None;
        let mut corpses = Vec::new();
        client.take_events();
        // The target can have moved since it was chosen, and the cleared events held that move.
        if let Some(entity) = client
            .world_entities()
            .and_then(|entities| entities.get(&target.entity))
        {
            position = entity.position;
        }
        let attack = client
            .session_mut()
            .attack_target(Some(&target.entity))
            .await?;
        if attack.status != CommandStatus::Accepted
            || attack.disposition != AttackIntentDisposition::Ok
        {
            let restored = client.session_mut().set_fight_modes(&prior_modes).await?;
            return Err(format!(
                "ATTACK target={:?} reply={attack:?}; restore={restored:?}",
                target.entity
            )
            .into());
        }
        verdict::Harness::global().bounded_wait(deadline, "bounded-observation");
        loop {
            for event in client.take_events() {
                if let SessionEvent::WorldSpatialEntities(delta) = event {
                    if let Some(updated) = delta
                        .value
                        .update
                        .iter()
                        .find(|entity| entity.entity == target.entity)
                    {
                        position = updated.position;
                    }
                    if delta.value.leave.contains(&target.entity) {
                        removed_at.get_or_insert_with(Instant::now);
                    }
                    corpses.extend(
                        delta
                            .value
                            .enter
                            .into_iter()
                            .filter(|entity| entity.kind == EntityKind::Corpse),
                    );
                }
            }
            // The last step of a dying target can arrive with its removal only. When a second
            // brought no corpse on its known tile, the one corpse of this fight one tile away
            // is its corpse.
            let stepped = matches!(corpses.as_slice(), [only]
                if removed_at.is_some_and(|at| at.elapsed() >= Duration::from_secs(1))
                    && only.position.floor == position.floor
                    && only.position.x.abs_diff(position.x).max(only.position.y.abs_diff(position.y)) <= 1);
            if removed_at.is_some()
                && let Some((corpse, handle)) = corpses
                    .iter()
                    .filter(|corpse| corpse.position == position || stepped)
                    .find_map(|entered| {
                        let corpse = *client.world_entities()?.get(&entered.entity)?;
                        match corpse.detail {
                            EntityDetail::Object { item_handle, .. }
                            | EntityDetail::ObjectWithAppearance { item_handle, .. } => {
                                item_handle.map(|handle| (corpse, handle))
                            }
                            _ => None,
                        }
                    })
            {
                let restored = client.session_mut().set_fight_modes(&prior_modes).await?;
                if restored.status != CommandStatus::Accepted
                    || restored.disposition != AttackIntentDisposition::Ok
                {
                    return Err(format!("restore fight mode after kill: {restored:?}").into());
                }
                verdict::Harness::global().progress("kill");
                return Ok((corpse, handle));
            }
            if Instant::now() >= deadline {
                let stop = client.session_mut().attack_target(None).await?;
                let restore = client.session_mut().set_fight_modes(&prior_modes).await?;
                let missing = if removed_at.is_some() {
                    "bound-corpse-item-handle"
                } else {
                    "target-removal"
                };
                return Err(format!("attack deadline;missing={missing};sources={sources:?};target={:?};position={position:?};corpses={corpses:?};own={:?};vitals={:?};stop={stop:?};restore={restore:?}", target.entity, client.world_spatial().actor_position, client.actor_vitals()).into());
            }
            client.service_liveness(Duration::from_millis(100)).await?;
        }
    }

    async fn lootable(
        &self,
        client: &mut DevClientSession,
        step: &mut &'static str,
        kill_step: &'static str,
        open_step: &'static str,
        deadline: Instant,
    ) -> TestResult<Corpse> {
        // Rat drops are random. Another real kill is the ordinary route after an empty roll.
        for _ in 0..5 {
            *step = kill_step;
            let killed = self.kill(client, deadline, &BTreeSet::from([RAT])).await?;
            *step = open_step;
            let corpse = self.open(client, killed).await?;
            if !corpse.entries.is_empty() {
                return Ok(corpse);
            }
        }
        Err("five rat corpse USE replies opened empty loot views".into())
    }
    pub(super) async fn hunt_sources(
        &self,
        client: &mut DevClientSession,
        deadline: Instant,
        sources: &BTreeSet<&str>,
    ) -> TestResult<Corpse> {
        let killed = self.kill(client, deadline, sources).await?;
        self.open(client, killed).await
    }

    async fn open(
        &self,
        client: &mut DevClientSession,
        (entity, handle): (WorldSpatialEntity, ItemHandle),
    ) -> TestResult<Corpse> {
        let limit = Duration::from_secs(5);
        let (mut used, mut disposition, _) =
            character_prep::use_item_unless_busy(client, handle, limit).await?;
        if disposition == UseDisposition::TooFar {
            // The target can die a tile away from the chasing player: step beside its corpse.
            let at = tile(entity.position)?;
            travel(client, self.world, move |cell| nearby(cell, at)).await?;
            (used, disposition, _) =
                character_prep::use_item_unless_busy(client, handle, limit).await?;
        }
        if used.status != CommandStatus::Accepted || disposition != UseDisposition::Committed {
            return Err(format!("corpse USE reply={used:?};corpse={entity:?}").into());
        }
        settle(client, |client| {
            Ok(client
                .open_container()
                .is_some_and(|view| view.container_handle == Some(handle)))
        })
        .await?;
        let entries = client
            .open_container()
            .ok_or("corpse view absent")?
            .entries
            .clone();
        Ok(Corpse {
            entity,
            handle,
            entries,
        })
    }
}

async fn relog(
    client: &mut Option<DevClientSession>,
    clients: &SeamClients<'_>,
    tag: u8,
) -> TestResult {
    let live = client.as_mut().ok_or("connection closed")?;
    let old = live.join_snapshot().game_session_id;
    let deadline = Instant::now() + Duration::from_secs(65);
    verdict::Harness::global().bounded_wait(deadline, "bounded-observation");
    loop {
        let (result, reply, ..) = logout_once(live).await?;
        match result {
            Some(LogoutResult::Accepted) => break,
            Some(LogoutResult::InFight { retry_after_ms })
                if Instant::now() + Duration::from_millis(u64::from(retry_after_ms)) < deadline =>
            {
                live.service_liveness(Duration::from_millis(u64::from(retry_after_ms)))
                    .await?;
                live.take_events();
            }
            _ => return Err(format!("logout result={reply}").into()),
        }
    }
    drop(client.take());
    *client = Some(connect_world(clients, tag).await?);
    if client
        .as_ref()
        .is_some_and(|fresh| fresh.join_snapshot().game_session_id == old)
    {
        return Err(format!("fresh admission reused session {old:?}").into());
    }
    Ok(())
}

fn loot_deadline() -> Instant {
    let deadline = Instant::now() + Duration::from_secs(120);
    verdict::Harness::global().bounded_wait(deadline, "rat-hunt-budget");
    deadline
}

/// How long a cockroach corpse lies (item 7763 in 3328_crystal_ordinary_corpse_registry.sql).
const CORPSE_LIFETIME_MS: i64 = 90_000;
/// The kill reply, the fight-mode restore and the client's poll come before the client's clock
/// starts, so by that clock the corpse can seem to leave this much early.
const CORPSE_SEEN_LAG_MS: i64 = 2_000;
/// The server looks for due corpses once a second and hides them in that round; the rest is the
/// push to this client and its own 100 ms poll. The same grace as the Energy Ring's retirement.
const CORPSE_LEAVE_GRACE_MS: i64 = 5_000;

/// Database-clock milliseconds of one corpse. The spatial deltas carry no server time.
#[derive(Debug, Clone, Copy)]
struct CorpseTiming {
    materialized_at: i64,
    /// Read right after the leave delta.
    left_at: i64,
    /// `(deadline, committed_at)` of the corpse's own retirement receipt.
    retired: Option<(i64, i64)>,
}

fn verify_corpse_retirement_timing(
    step: &mut &'static str,
    leave_sequence: u64,
    stale_use: UseDisposition,
    seen_ms: i64,
    timing: Option<CorpseTiming>,
) -> TestResult {
    *step = "verify-server-corpse-retirement-timing";
    let context =
        format!("leave-sequence={leave_sequence}; stale-use={stale_use:?}; seen={seen_ms}ms");
    if !(CORPSE_LIFETIME_MS - CORPSE_SEEN_LAG_MS..=CORPSE_LIFETIME_MS + CORPSE_LEAVE_GRACE_MS)
        .contains(&seen_ms)
    {
        return Err(format!(
            "the client saw the corpse for {seen_ms}ms of its {CORPSE_LIFETIME_MS}ms lifetime; {context}"
        )
        .into());
    }
    // The server keeps a corpse nobody took from in memory alone (channel_journal
    // `hold_kill_corpse`): it has no row and no receipt, and the client's clock is the measure.
    let Some(timing) = timing else {
        evidence(&format!(
            "E2EF3_OBSERVATION {I06} corpse=in-memory-only; {context}"
        ));
        return Ok(());
    };
    let deadline = timing.materialized_at + CORPSE_LIFETIME_MS;
    if !(deadline..=deadline + CORPSE_LEAVE_GRACE_MS).contains(&timing.left_at) {
        return Err(format!(
            "corpse left {}ms after its {CORPSE_LIFETIME_MS}ms lifetime; {timing:?}; {context}",
            timing.left_at - deadline
        )
        .into());
    }
    if timing
        .retired
        .is_none_or(|(receipt, committed_at)| receipt != deadline || committed_at < deadline)
    {
        return Err(format!(
            "corpse has no retirement receipt for deadline={deadline}; {timing:?}; {context}"
        )
        .into());
    }
    Ok(())
}

/// The corpse Item stored on `at` since `since`, with its materialization time. `None` while the
/// server holds the corpse in memory alone.
async fn committed_corpse(
    clients: &SeamClients<'_>,
    at: oteryn_protocol_oteryn::world_spatial::ActorPosition,
    since: i64,
) -> TestResult<Option<(Vec<u8>, i64)>> {
    use sqlx::Connection as _;
    let mut cell = at.x.to_be_bytes().to_vec();
    cell.extend_from_slice(&at.y.to_be_bytes());
    let mut database = sqlx::PgConnection::connect(clients.url).await?;
    let corpse = sqlx::query_as(
        "SELECT decode(replace(m.item_instance_id::text,'-',''),'hex'), m.materialized_at
         FROM game_item_mint_receipts m JOIN game_item_ground_locations g USING (item_instance_id)
         WHERE m.death_world_id=encode($1,'hex')::uuid AND m.death_channel_id=encode($2,'hex')::uuid
         AND m.loot_purpose_key='CORPSE_MATERIALIZATION' AND m.draw_ordinal=0
         AND m.materialized_at >= $4 AND substring(g.spatial_position FROM 1 FOR 8)=$3
         ORDER BY m.materialized_at DESC LIMIT 1",
    )
    .bind(clients.world.as_slice())
    .bind(clients.channel.as_slice())
    .bind(cell)
    .bind(since)
    .fetch_optional(&mut database)
    .await?;
    database.close().await?;
    Ok(corpse)
}

/// The corpse Item that this Channel stored since `since` and retired again after the corpse's
/// own lifetime: it can come and go between two looks of `committed_corpse`. No other creature
/// here leaves a corpse of that lifetime.
async fn retired_corpse(
    clients: &SeamClients<'_>,
    since: i64,
) -> TestResult<Option<(Vec<u8>, i64)>> {
    use sqlx::Connection as _;
    let mut database = sqlx::PgConnection::connect(clients.url).await?;
    let corpse = sqlx::query_as(
        "SELECT decode(replace(m.item_instance_id::text,'-',''),'hex'), m.materialized_at
         FROM game_item_mint_receipts m
         JOIN game_item_decay_retire_receipts r USING (item_instance_id)
         WHERE m.death_world_id=encode($1,'hex')::uuid AND m.death_channel_id=encode($2,'hex')::uuid
         AND m.loot_purpose_key='CORPSE_MATERIALIZATION' AND m.draw_ordinal=0
         AND m.materialized_at >= $3 AND r.corpse_item_instance_id=r.item_instance_id
         AND r.deadline=m.materialized_at+$4
         ORDER BY m.materialized_at LIMIT 1",
    )
    .bind(clients.world.as_slice())
    .bind(clients.channel.as_slice())
    .bind(since)
    .bind(CORPSE_LIFETIME_MS)
    .fetch_optional(&mut database)
    .await?;
    database.close().await?;
    Ok(corpse)
}

async fn database_time_ms(clients: &SeamClients<'_>) -> TestResult<i64> {
    use sqlx::Connection as _;
    let mut database = sqlx::PgConnection::connect(clients.url).await?;
    let now =
        sqlx::query_scalar("SELECT floor(extract(epoch FROM clock_timestamp()) * 1000)::bigint")
            .fetch_one(&mut database)
            .await?;
    database.close().await?;
    Ok(now)
}

async fn corpse_retirement(
    clients: &SeamClients<'_>,
    corpse: &[u8],
) -> TestResult<Option<(i64, i64)>> {
    use sqlx::Connection as _;
    let mut database = sqlx::PgConnection::connect(clients.url).await?;
    let receipt = sqlx::query_as(
        "SELECT deadline, committed_at FROM game_item_decay_retire_receipts
         WHERE item_instance_id=encode($1,'hex')::uuid
         AND corpse_item_instance_id=item_instance_id",
    )
    .bind(corpse)
    .fetch_optional(&mut database)
    .await?;
    database.close().await?;
    Ok(receipt)
}

/// Puts a cockroach beside the player on open ground, kills it and opens its corpse. Answers when
/// this client first had the corpse, too.
async fn cockroach_corpse(
    live: &mut DevClientSession,
    hunt: &Hunt<'_>,
    step: &mut &'static str,
) -> TestResult<(Corpse, Instant)> {
    let deadline = loot_deadline();
    creature_sweep::leave_protection_zone(live, hunt.world).await?;
    let session = crate::node::uuid_text(live.join_snapshot().game_session_id.as_bytes());
    let answer = request_spawn(session, COCKROACH.to_owned())
        .await
        .map_err(|reason| format!("cockroach spawn refused: {reason}"))?;
    let expected = parse_spawned_entity(&answer)?;
    let target = loop {
        if let Some(entity) = live
            .world_entities()
            .and_then(|entities| entities.get(&expected))
        {
            break *entity;
        }
        if Instant::now() >= deadline {
            return Err(format!("{answer}: the cockroach is not visible").into());
        }
        live.service_liveness(Duration::from_millis(100)).await?;
        live.take_events();
    };
    let killed = hunt
        .kill_target(live, deadline, &BTreeSet::from([COCKROACH]), target)
        .await?;
    let seen = Instant::now();
    *step = "leave-loot";
    let corpse = hunt.open(live, killed).await?;
    if corpse.entries.is_empty() {
        return Err("the cockroach corpse holds no leg, which drops every time".into());
    }
    Ok((corpse, seen))
}

/// Fights the rats next to the standing player, who otherwise dies beside the watched corpse.
/// The prior fight mode is Stand, so an attack never moves the player. A refused attack is
/// tried again on the next call.
async fn fight_back(client: &mut DevClientSession, foe: &mut Option<EntityRef>) -> TestResult {
    let here = tile(client.world_spatial().actor_position)?;
    let adjacent: Vec<_> = client
        .world_entities()
        .into_iter()
        .flat_map(|entities| entities.others())
        .filter(|entity| {
            entity.kind == EntityKind::Creature
                && entity.display_name.is_some_and(|name| {
                    name.as_str()
                        .is_ok_and(|name| name.eq_ignore_ascii_case("rat"))
                })
                && tile(entity.position).is_ok_and(|at| nearby(here, at))
        })
        .map(|entity| entity.entity)
        .collect();
    if foe.is_some_and(|current| adjacent.contains(&current)) {
        return Ok(());
    }
    *foe = None;
    if let Some(next) = adjacent.first() {
        let reply = client.session_mut().attack_target(Some(next)).await?;
        if reply.status == CommandStatus::Accepted
            && reply.disposition == AttackIntentDisposition::Ok
        {
            *foe = Some(*next);
        }
    }
    Ok(())
}

async fn decay(
    client: &mut Option<DevClientSession>,
    clients: &SeamClients<'_>,
    hunt: &Hunt<'_>,
    step: &mut &'static str,
    town: TilePos,
) -> TestResult {
    let live = client.as_mut().ok_or("connection closed")?;
    let since = database_time_ms(clients).await?;
    let (corpse, seen) = cockroach_corpse(live, hunt, step).await?;
    let before = quantities(live)?;
    let at = tile(corpse.entity.position)?;
    let stationary = live.world_spatial().actor_position;
    let mut committed = None;
    let mut look_again = Instant::now();
    *step = "observe-decay";
    let deadline = Instant::now() + Duration::from_secs(105);
    verdict::Harness::global().bounded_wait(deadline, "bounded-observation");
    let mut foe = None;
    let leave_sequence = loop {
        let position = live.world_spatial().actor_position;
        if position != stationary {
            return Err(format!("actor left the decay observation cell;expected={stationary:?};observed={position:?}").into());
        }
        if let Some(sequence) = live
            .take_events()
            .into_iter()
            .find_map(|event| match event {
                SessionEvent::WorldSpatialEntities(delta)
                    if delta.value.leave.contains(&corpse.entity.entity) =>
                {
                    Some(delta.server_sequence)
                }
                _ => None,
            })
        {
            break sequence;
        }
        if Instant::now() >= deadline {
            let visible = live
                .world_entities()
                .is_some_and(|entities| entities.get(&corpse.entity.entity).is_some());
            return Err(format!(
                "no leave delta at {at:?};corpse={:?};loot={:?};still-visible={visible};created={:?};now={}",
                corpse.entity.entity,
                corpse.entries,
                committed.as_ref().map(|(_, created)| created),
                database_time_ms(clients).await?
            )
            .into());
        }
        // A corpse can be stored late; its row goes when it is retired, so look while it lies.
        if committed.is_none() && Instant::now() >= look_again {
            committed = committed_corpse(clients, corpse.entity.position, since).await?;
            look_again = Instant::now() + Duration::from_secs(5);
        }
        fight_back(live, &mut foe).await?;
        live.service_liveness(Duration::from_millis(100)).await?;
    };
    let seen_ms = i64::try_from(seen.elapsed().as_millis())?;
    let left_at = database_time_ms(clients).await?;
    if foe.is_some() {
        live.session_mut().attack_target(None).await?;
    }
    *step = "retired-loot-unavailable";
    let stale_use = live.use_item(corpse.handle).await?;
    if stale_use.status != CommandStatus::Accepted
        || stale_use.disposition != UseDisposition::StaleState
    {
        return Err(format!("retired corpse USE reply={stale_use:?}").into());
    }
    for item in &corpse.entries {
        let reply = live
            .move_item(&oteryn_dev_client::ItemMoveIntent {
                source: item.handle,
                destination: oteryn_dev_client::ItemMoveDestination::MainBackpack,
            })
            .await?;
        if reply.outcome != ItemMoveOutcome::Stale {
            return Err(format!("retired loot MOVE handle={} reply={reply:?}", item.handle).into());
        }
    }
    if quantities(live)? != before {
        return Err(format!(
            "retired loot changed inventory;before={before:?};after={:?}",
            quantities(live)?
        )
        .into());
    }
    *step = "relogin-retirement";
    travel(live, hunt.world, move |cell| cell == town).await?;
    relog(client, clients, 0xc6).await?;
    let fresh = client.as_mut().ok_or("fresh connection absent")?;
    travel(fresh, hunt.world, move |cell| nearby(cell, at)).await?;
    if fresh
        .world_entities()
        .ok_or("fresh spatial projection absent")?
        .iter()
        .any(|entity| {
            entity.kind == EntityKind::Corpse
                && entity.entity.identity == corpse.entity.entity.identity
        })
        || quantities(fresh)? != before
    {
        return Err(format!(
            "fresh admission restored corpse or loot;cell={at:?};inventory={:?}",
            quantities(fresh)?
        )
        .into());
    }
    if committed.is_none() {
        committed = retired_corpse(clients, since).await?;
    }
    let timing = match committed {
        Some((instance, materialized_at)) => Some(CorpseTiming {
            materialized_at,
            left_at,
            retired: corpse_retirement(clients, &instance).await?,
        }),
        None => None,
    };
    verify_corpse_retirement_timing(step, leave_sequence, stale_use.disposition, seen_ms, timing)
}

fn request(action: Action) -> loot::QuickLootRequest {
    loot::QuickLootRequest {
        action,
        corpse: None,
        category: None,
        recipient: None,
        recipient_id: None,
        fallback_to_main: false,
        filter_mode: None,
        filter_definition_ref: None,
    }
}

async fn quick(
    client: &mut DevClientSession,
    request: loot::QuickLootRequest,
) -> TestResult<(CommandStatus, loot::QuickLootResult)> {
    let payload = loot::encode_quick_loot_request(&request)
        .map_err(|error| format!("quick loot encode: {error:?}"))?;
    quick_payload(client, &payload).await
}

async fn quick_payload(
    client: &mut DevClientSession,
    payload: &[u8],
) -> TestResult<(CommandStatus, loot::QuickLootResult)> {
    let response = client
        .session_mut()
        .settled_reply(
            loot::CAPABILITY_QUICK_LOOT_V1,
            loot::COMMAND_TYPE_QUICK_LOOT,
            payload,
        )
        .await?;
    let result = loot::decode_quick_loot_result(&response.payload)
        .map_err(|error| format!("quick loot decode: {error:?}"))?;
    Ok((response.status, result))
}

async fn filter(
    client: &mut DevClientSession,
    action: Action,
    mode: Filter,
    reference: Option<u32>,
) -> TestResult {
    let (status, result) = quick(
        client,
        loot::QuickLootRequest {
            filter_mode: Some(mode),
            filter_definition_ref: reference,
            ..request(action)
        },
    )
    .await?;
    if status != CommandStatus::Accepted || !result.items.is_empty() {
        return Err(
            format!("filter {action:?}/{mode:?}/{reference:?}: {status:?} {result:?}").into(),
        );
    }
    Ok(())
}

async fn loot_all(
    client: &mut DevClientSession,
    corpse: &mut Corpse,
    admits: impl Fn(&ItemEntry) -> bool,
) -> TestResult {
    let mut expected = backpack(client).await?;
    let taking = corpse.entries.iter().filter(|entry| admits(entry)).count();
    for entry in corpse.entries.iter().filter(|entry| admits(entry)) {
        *expected.entry(entry.item_definition_ref.get()).or_default() +=
            u64::from(entry.count.get());
    }
    let (status, result) = quick(client, request(Action::LootAll)).await?;
    let unique = result
        .items
        .iter()
        .map(|entry| entry.item)
        .collect::<std::collections::BTreeSet<_>>();
    // LootAll also reports the corpses of other rats killed beside this one. Their items count
    // as refused here: the number of picked items and the backpack below must match exactly.
    if status != CommandStatus::Accepted
        || result.items.len() < corpse.entries.len()
        || unique.len() != result.items.len()
        || result.items.iter().filter(|entry| entry.accepted).count() != taking
    {
        return Err(format!(
            "LootAll {status:?} {result:?};expected picked={taking};corpse={:?}",
            corpse.entries
        )
        .into());
    }
    corpse.entries.retain(|entry| !admits(entry));
    refresh_corpse(client, corpse).await?;
    let observed = backpack(client).await?;
    if observed != expected {
        return Err(format!("LootAll backpack expected={expected:?};observed={observed:?}").into());
    }
    Ok(())
}

async fn refresh_corpse(client: &mut DevClientSession, corpse: &Corpse) -> TestResult {
    // Explicitly reopen to refresh the corpse even when a command's delta only carries inventory.
    let used = client.use_item(corpse.handle).await?;
    if used.status != CommandStatus::Accepted || used.disposition != UseDisposition::Committed {
        return Err(format!("corpse refresh USE reply={used:?}").into());
    }
    settle(client, |client| {
        Ok(client.open_container().is_some_and(|open| {
            open.container_handle == Some(corpse.handle) && open.entries == corpse.entries
        }))
    })
    .await
}

async fn view_command(
    client: &mut DevClientSession,
    intent: tree::ContainerViewIntent,
    expected: tree::ContainerViewOutcome,
) -> TestResult {
    let payload = tree::encode_container_view_intent(&intent)
        .map_err(|error| format!("container intent: {error:?}"))?;
    let reply = client
        .session_mut()
        .settled_reply(
            tree::CAPABILITY_CONTAINER_TREE_V1,
            tree::COMMAND_TYPE_CONTAINER_VIEW_INTENT,
            &payload,
        )
        .await?;
    let outcome = tree::decode_container_view_result(&reply.payload)
        .map_err(|error| format!("container reply: {error:?}"))?;
    if reply.status != CommandStatus::Accepted || outcome != expected {
        return Err(format!(
            "container intent={intent:?} status={:?} outcome={outcome:?};expected={expected:?}",
            reply.status
        )
        .into());
    }
    Ok(())
}

fn visible_container(
    client: &mut DevClientSession,
    handle: ItemHandle,
) -> Option<&tree::ContainerView> {
    client
        .session_mut()
        .container_views()?
        .views
        .iter()
        .find(|view| view.container_handle == handle)
}

async fn container(
    client: &mut DevClientSession,
    handle: ItemHandle,
) -> TestResult<Vec<ItemEntry>> {
    if let Some(view_id) = visible_container(client, handle).map(|view| view.view_id) {
        view_command(
            client,
            tree::ContainerViewIntent::Close { view_id },
            tree::ContainerViewOutcome::Closed,
        )
        .await?;
        settle(client, |client| {
            Ok(visible_container(client, handle).is_none())
        })
        .await?;
    }
    view_command(
        client,
        tree::ContainerViewIntent::Open {
            handle,
            replace_view: None,
        },
        tree::ContainerViewOutcome::Opened,
    )
    .await?;
    settle(client, |client| {
        Ok(visible_container(client, handle).is_some())
    })
    .await?;
    Ok(visible_container(client, handle)
        .ok_or("opened container view absent")?
        .entries
        .clone())
}

fn totals(entries: &[ItemEntry]) -> BTreeMap<u32, u64> {
    let mut totals = BTreeMap::new();
    for entry in entries {
        *totals.entry(entry.item_definition_ref.get()).or_default() += u64::from(entry.count.get());
    }
    totals
}

async fn backpack(client: &mut DevClientSession) -> TestResult<BTreeMap<u32, u64>> {
    let handle = client
        .inventory()
        .and_then(|inventory| inventory.main_backpack)
        .ok_or("backpack absent")?
        .handle;
    Ok(totals(&container(client, handle).await?))
}

fn click_item_payload(handle: ItemHandle) -> TestResult<Vec<u8>> {
    loot::encode_quick_loot_view_request(&request(Action::Click), handle)
        .map_err(|error| format!("quick loot handle encode: {error:?}").into())
}

/// A click on the corpse itself quick loots all of it.
async fn click_whole_corpse(client: &mut DevClientSession, corpse: &mut Corpse) -> TestResult {
    let mut expected = backpack(client).await?;
    for entry in &corpse.entries {
        *expected.entry(entry.item_definition_ref.get()).or_default() +=
            u64::from(entry.count.get());
    }
    let (status, reply) = quick(
        client,
        loot::QuickLootRequest {
            corpse: Some(corpse.entity.entity.identity),
            ..request(Action::Click)
        },
    )
    .await?;
    if status != CommandStatus::Accepted
        || reply.items.len() != corpse.entries.len()
        || reply.items.iter().any(|item| !item.accepted)
    {
        return Err(format!(
            "corpse Click did not loot {:?}: {status:?}/{reply:?}",
            corpse.entries
        )
        .into());
    }
    corpse.entries.clear();
    refresh_corpse(client, corpse).await?;
    let observed = backpack(client).await?;
    if observed != expected {
        return Err(
            format!("corpse Click backpack expected={expected:?};observed={observed:?}").into(),
        );
    }
    evidence(&format!(
        "I07 whole-corpse-click={:?} status={status:?} reply={reply:?}",
        corpse.entity.entity.identity
    ));
    Ok(())
}

async fn click_corpse_item(client: &mut DevClientSession, corpse: &mut Corpse) -> TestResult {
    let selected = *corpse
        .entries
        .first()
        .ok_or("corpse has no item to click")?;
    let mut expected = backpack(client).await?;
    *expected
        .entry(selected.item_definition_ref.get())
        .or_default() += u64::from(selected.count.get());
    let (status, reply) = quick_payload(client, &click_item_payload(selected.handle)?).await?;
    if status != CommandStatus::Accepted
        || !matches!(reply.items.as_slice(), [item] if item.accepted)
    {
        return Err(format!("Click of {selected:?} refused: {status:?}/{reply:?}").into());
    }
    corpse.entries.remove(0);
    refresh_corpse(client, corpse).await?;
    let observed = backpack(client).await?;
    if observed != expected {
        return Err(format!("Click backpack expected={expected:?};observed={observed:?}").into());
    }
    evidence("I07 manual-click=verified-selected-stack-and-untouched-siblings");
    Ok(())
}

async fn loot_policy(
    client: &mut Option<DevClientSession>,
    clients: &SeamClients<'_>,
    hunt: &Hunt<'_>,
    step: &mut &'static str,
    town: TilePos,
) -> TestResult {
    let live = client.as_mut().ok_or("connection closed")?;
    // I06 stands among the rats for up to 105 seconds.
    creature_sweep::restore_fixture_health(live).await?;
    let deadline = loot_deadline();
    let mut corpse = hunt
        .lootable(live, step, "loot-all", "loot-all", deadline)
        .await?;
    *step = "manual-click";
    click_whole_corpse(live, &mut corpse).await?;
    corpse = hunt
        .lootable(live, step, "loot-all", "loot-all", deadline)
        .await?;
    *step = "manual-click";
    click_corpse_item(live, &mut corpse).await?;
    // LootAll also takes from the other corpses beside the player: empty them, so that only the
    // next rat has loot for the filters.
    filter(live, Action::FilterClear, Filter::Skip, None).await?;
    let (status, taken) = quick(live, request(Action::LootAll)).await?;
    evidence(&format!(
        "I07 clear-corpses status={status:?} result={taken:?}"
    ));
    corpse = hunt
        .lootable(live, step, "loot-all", "loot-all", deadline)
        .await?;
    *step = "accept-skip-filters";
    let refs: std::collections::BTreeSet<_> = corpse
        .entries
        .iter()
        .map(|item| item.item_definition_ref.get())
        .collect();
    for reference in refs {
        filter(live, Action::FilterAdd, Filter::Skip, Some(reference)).await?;
    }
    loot_all(live, &mut corpse, |_| false).await?;
    filter(live, Action::FilterClear, Filter::Accept, None).await?;
    loot_all(live, &mut corpse, |_| false).await?;
    let reference = corpse
        .entries
        .first()
        .ok_or("corpse lost its filtered loot")?
        .item_definition_ref
        .get();
    filter(live, Action::FilterAdd, Filter::Accept, Some(reference)).await?;
    *step = "loot-all";
    loot_all(live, &mut corpse, |entry| {
        entry.item_definition_ref.get() == reference
    })
    .await?;
    // Leave an empty active accept list. Prove the mode by attempting real loot
    // after admission without first sending any policy writes on that session.
    *step = "relogin-policy-custody";
    filter(live, Action::FilterClear, Filter::Accept, None).await?;
    filter(live, Action::FilterClear, Filter::Skip, None).await?;
    if !corpse.entries.is_empty() {
        loot_all(live, &mut corpse, |_| true).await?;
    }
    filter(live, Action::FilterSelect, Filter::Accept, None).await?;
    let saved = backpack(live).await?;
    travel(live, hunt.world, move |at| at == town).await?;
    relog(client, clients, 0xc7).await?;
    let fresh = client.as_mut().ok_or("fresh connection absent")?;
    if quantities(fresh)? != saved {
        return Err(format!(
            "fresh inventory differs;expected={saved:?};observed={:?}",
            quantities(fresh)?
        )
        .into());
    }
    let mut corpse = hunt
        .lootable(
            fresh,
            step,
            "relogin-policy-custody",
            "relogin-policy-custody",
            loot_deadline(),
        )
        .await?;
    loot_all(fresh, &mut corpse, |_| false).await?;
    filter(fresh, Action::FilterSelect, Filter::Skip, None).await?;
    loot_all(fresh, &mut corpse, |_| true).await?;
    Ok(())
}

async fn assign_gold_to_backpack(client: &mut Option<DevClientSession>) -> TestResult {
    let live = client.as_mut().ok_or("connection closed")?;
    let (status, reply) = quick(
        live,
        loot::QuickLootRequest {
            category: Some(loot::QuickLootCategory::Gold),
            recipient: Some(loot::QuickLootRecipient::MainContainer),
            ..request(Action::Assign)
        },
    )
    .await?;
    if status != CommandStatus::Accepted || !reply.items.is_empty() {
        return Err(format!("Gold/MainContainer assignment refused: {status:?} {reply:?}").into());
    }
    Ok(())
}

async fn shop_quiver(
    client: &mut DevClientSession,
    world: &'static BundleWorld,
    npcs: &oteryn_world_bundle::npc::Table,
    refs: [std::num::NonZeroU32; 2],
) -> TestResult {
    use oteryn_dev_client::client_runtime::npc_shop as shop;
    use oteryn_protocol_oteryn::npc_service as wire;
    // Both offers occur in these Crystal merchant catalogues. Confirm the
    // selected merchant's current window and prices over the wire before buying.
    let catalogues: serde_json::Value = crate::qualification::authored_trade_catalogue()?;
    let sellers: std::collections::BTreeSet<_> = catalogues["records"]
        .as_array()
        .ok_or("authored trade catalogues absent")?
        .iter()
        .filter_map(|record| {
            let declaration = &record["declaration"];
            let offers = declaration["offers"].as_array()?;
            ["oteryn:item.tibia.i35562", "oteryn:item.tibia.i3447"]
                .into_iter()
                .all(|key| {
                    offers.iter().any(|offer| {
                        offer["direction"] == "SellToPlayer" && offer["item"]["key"] == key
                    })
                })
                .then(|| declaration["identity"]["key"].as_str())?
                .and_then(|key| {
                    key.strip_prefix("oteryn:service.trade.")
                        .map(|name| format!("oteryn:npc.{name}"))
                })
        })
        .collect();
    let here = tile(client.world_spatial().actor_position)?;
    let sellers: Vec<_> = npcs
        .npcs
        .iter()
        .filter(|npc| sellers.contains(&npc.key))
        .collect();
    let stands: Vec<TilePos> = sellers
        .iter()
        .flat_map(|npc| &npc.placements)
        .map(|p| TilePos {
            x: p.x,
            y: p.y,
            floor: p.floor,
        })
        .collect();
    let in_reach = |at: TilePos, p: TilePos| {
        at.floor == p.floor && at.x.abs_diff(p.x).max(at.y.abs_diff(p.y)) <= 3
    };
    // The hunt before this step can end below the town, so the way may use ladders and stairs.
    // The search can outlast the server's liveness wait, so it runs beside the session.
    let goals = stands.clone();
    let path = off_session_task(client, move || {
        town_actions::town_action_route_avoiding(
            world,
            here,
            |at| goals.iter().any(|p| in_reach(at, *p)),
            true,
            |at| route_available(at) && at != WOLF_TILE && !goals.contains(&at),
        )
    })
    .await?
    .ok_or_else(|| {
        format!(
            "NPC trade route from {here:?} to {stands:?} unreachable for quiver 35562 / arrow 3447"
        )
    })?;
    town_actions::walk_town_actions(client, world, &path).await?;
    let arrived = tile(client.world_spatial().actor_position)?;
    let npc = sellers
        .into_iter()
        .find(|npc| {
            npc.placements.iter().any(|p| {
                let stand = TilePos {
                    x: p.x,
                    y: p.y,
                    floor: p.floor,
                };
                in_reach(arrived, stand)
            })
        })
        .ok_or("no quiver seller at the end of the route")?;
    let name = npc
        .key
        .strip_prefix("oteryn:npc.")
        .ok_or("quiver NPC key prefix")?
        .replace('_', " ");
    let actor = approach_vendor(client, world, &name, |at| {
        npc.placements.iter().any(|p| {
            near_vendor_placement(
                at,
                TilePos {
                    x: p.x,
                    y: p.y,
                    floor: p.floor,
                },
            )
        })
    })
    .await?;
    for text in ["hi", "trade"] {
        let reply = shop::talk(
            client.session_mut(),
            &wire::NpcTalkIntent {
                npc_actor: actor,
                text: text.into(),
            },
        )
        .await?;
        if reply != wire::NpcIntentDisposition::Ok {
            return Err(format!("seller {} {text} reply={reply:?}", npc.key).into());
        }
    }
    let delta = tokio::time::timeout(
        std::time::Duration::from_secs(30),
        client
            .session_mut()
            .read_gated_delta(wire::STATE_DOMAIN_NPC_TRADE_WINDOW, 1),
    )
    .await??;
    let window = qualification_npc_trade_window(&delta.payload, client.selected_capabilities())
        .map_err(|error| format!("trade window: {error:?}"))?;
    let (_, revision) = window.open.ok_or("live trade window closed")?;
    for reference in refs {
        let (i, offer) = window
            .offers
            .iter()
            .enumerate()
            .find(|(_, offer)| {
                offer.side == wire::NpcTradeSide::Buy
                    && offer.item_definition_ref == reference.get()
            })
            .ok_or_else(|| {
                format!(
                    "seller {} has no live buy offer definition={reference}",
                    npc.key
                )
            })?;
        let before = quantities(client)?
            .get(&reference.get())
            .copied()
            .unwrap_or(0);
        let reply = shop::buy(
            client.session_mut(),
            &wire::NpcTradeIntent {
                npc_actor: actor,
                catalogue_revision: revision,
                offer_index: u32::try_from(i)?,
                side: offer.side,
                quantity: 1,
                expected_unit_price: offer.unit_price,
            },
        )
        .await?;
        if reply != wire::NpcIntentDisposition::Ok {
            return Err(format!(
                "seller {} buy definition={reference} price={} reply={reply:?}",
                npc.key, offer.unit_price
            )
            .into());
        }
        settle(client, |client| {
            Ok(quantities(client)?.get(&reference.get()).copied()
                == Some(before + u64::from(offer.count)))
        })
        .await?;
    }
    Ok(())
}

fn equipped_quiver(
    client: &DevClientSession,
    definition: std::num::NonZeroU32,
) -> Option<ItemHandle> {
    client
        .inventory()?
        .equipment
        .iter()
        .find(|entry| entry.item.item_definition_ref == definition)
        .map(|entry| entry.item.handle)
}

/// Only a Paladin may wear a quiver, so the dedicated Paladin plays this part while the core
/// character rests.
async fn paladin_quiver(
    client: &mut Option<DevClientSession>,
    clients: &SeamClients<'_>,
    hunt: &Hunt<'_>,
    npcs: &oteryn_world_bundle::npc::Table,
    town: TilePos,
) -> TestResult {
    let (accounts, characters) =
        character_prep::dedicated_slots(clients, &[(1, "NODE_BOOT_I17_ACCOUNT")]).await?;
    let paladin = SeamClients {
        accounts: &accounts,
        characters: &characters,
        ..*clients
    };
    character_prep::declare_seeded(
        I07,
        "500 gold in platinum coins",
        "the rat hunts of this row belong to the core character; the Paladin only shops",
    );
    if let Some(mut core) = client.take() {
        // A creature of the hunting ground would keep the fight going.
        travel(&mut core, hunt.world, move |at| at == town).await?;
        full_row_p05::logout_after_combat(&mut core).await?;
    }
    let result: TestResult = async {
        let wearer = character_prep::connect_world_with_items(&paladin, 0xc7, &[(3035, 5)]).await?;
        let mut wearer = Some(wearer);
        quiver(&mut wearer, &paladin, hunt, npcs, town).await?;
        if let Some(mut wearer) = wearer {
            full_row_p05::logout_after_combat(&mut wearer).await?;
        }
        Ok(())
    }
    .await;
    *client = Some(connect_world(clients, 0xc9).await?);
    result
}

async fn quiver(
    client: &mut Option<DevClientSession>,
    clients: &SeamClients<'_>,
    hunt: &Hunt<'_>,
    npcs: &oteryn_world_bundle::npc::Table,
    town: TilePos,
) -> TestResult {
    let index = provisioning::item_index()?;
    let quiver = provisioning::item_reference(&index, 35562)?;
    let arrow = provisioning::item_reference(&index, 3447)?;
    let live = client.as_mut().ok_or("connection closed")?;
    let coins = [
        (provisioning::item_reference(&index, 3031)?.get(), 1),
        (provisioning::item_reference(&index, 3035)?.get(), 100),
        (provisioning::item_reference(&index, 3043)?.get(), 10_000),
    ];
    let balance = |inventory: &BTreeMap<u32, u64>| {
        coins
            .iter()
            .map(|(reference, value)| inventory.get(reference).copied().unwrap_or(0) * value)
            .sum::<u64>()
    };
    let deadline = loot_deadline();
    loop {
        let gold = balance(&backpack(live).await?);
        if gold >= 403 {
            break;
        }
        if Instant::now() >= deadline {
            return Err(format!("rat-loot funding deadline;carried-gold={gold};budget=403 for quiver 35562 and arrow 3447").into());
        }
        let mut step = "quiver-ammunition";
        let corpse = hunt
            .lootable(
                live,
                &mut step,
                "quiver-ammunition",
                "quiver-ammunition",
                deadline,
            )
            .await?;
        for item in corpse.entries.iter().filter(|item| {
            coins
                .iter()
                .any(|(reference, _)| *reference == item.item_definition_ref.get())
        }) {
            let reply = live
                .move_item(&oteryn_dev_client::ItemMoveIntent {
                    source: item.handle,
                    destination: oteryn_dev_client::ItemMoveDestination::MainBackpack,
                })
                .await?;
            if reply.outcome != ItemMoveOutcome::Moved {
                return Err(format!("rat coin MOVE item={item:?} reply={reply:?}").into());
            }
        }
    }
    shop_quiver(live, hunt.world, npcs, [quiver, arrow]).await?;
    use oteryn_dev_client::client_runtime::hotkey_equip::equip_definition;
    // The key takes a worn quiver off, so one worn since admission goes first.
    if equipped_quiver(live, quiver).is_some() {
        let reply = equip_definition(live.session_mut(), quiver).await?;
        if reply != ItemMoveOutcome::Moved {
            return Err(format!("worn quiver 35562 take-off reply={reply:?}").into());
        }
        settle(live, |live| Ok(equipped_quiver(live, quiver).is_none())).await?;
    }
    let reply = equip_definition(live.session_mut(), quiver).await?;
    if reply != ItemMoveOutcome::Moved {
        return Err(format!("quiver 35562 equip reply={reply:?}").into());
    }
    settle(live, |live| Ok(equipped_quiver(live, quiver).is_some())).await?;
    let handle = equipped_quiver(live, quiver).ok_or("equipped quiver absent")?;
    let before = totals(&container(live, handle).await?);
    let mut carried = quantities(live)?;
    let moved = u64::from(
        live.inventory()
            .and_then(|inventory| {
                inventory
                    .entries
                    .iter()
                    .find(|entry| entry.item_definition_ref == arrow)
            })
            .ok_or("purchased arrows absent from backpack")?
            .count
            .get(),
    );
    let remaining = carried.get_mut(&arrow.get()).ok_or("arrow total absent")?;
    *remaining -= moved;
    if *remaining == 0 {
        carried.remove(&arrow.get());
    }
    let mut expected = before;
    *expected.entry(arrow.get()).or_default() += moved;
    let reply = equip_definition(live.session_mut(), arrow).await?;
    if reply != ItemMoveOutcome::Moved {
        return Err(format!("arrow 3447 into equipped quiver reply={reply:?}").into());
    }
    settle(live, |live| Ok(quantities(live)? == carried)).await?;
    let observed = totals(&container(live, handle).await?);
    if observed != expected {
        return Err(format!("quiver credit expected={expected:?};observed={observed:?}").into());
    }
    travel(live, hunt.world, move |at| at == town).await?;
    relog(client, clients, 0xc8).await?;
    let fresh = client.as_mut().ok_or("fresh connection absent")?;
    let handle = equipped_quiver(fresh, quiver).ok_or("quiver absent after admission")?;
    let actual = totals(&container(fresh, handle).await?);
    if actual != expected || quantities(fresh)? != carried {
        return Err(format!(
            "fresh quiver credit expected={expected:?};observed={actual:?};backpack={:?}",
            quantities(fresh)?
        )
        .into());
    }
    Ok(())
}

fn result(row: &str, started: Instant, pass: &str, gap: Option<(&str, &str, &verdict::Cause)>) {
    let elapsed = started.elapsed().as_secs_f64();
    if let Some((step, observed, cause)) = gap {
        let suffix = cause.suffix(&format!("{row}/{step}"));
        evidence(&format!(
            "e2e_all scenario={row}.full status=FAIL seconds={elapsed:.3}{suffix}"
        ));
        evidence(&format!(
            "E2EF3_GAP row={row} unexecuted={step} observed={}",
            observed.replace(['\r', '\n'], " "),
        ));
    } else {
        evidence(&format!(
            "e2e_all scenario={row}.full status=PASS seconds={elapsed:.3} evidence={pass}"
        ));
    }
}

fn setup_failure(started: Instant, error: &(dyn std::error::Error + 'static)) {
    let cause = verdict::classify(error);
    let observed = error.to_string();
    for (row, step) in [(I06, "kill"), (I07, "manual-click")] {
        result(row, started, "", Some((step, &observed, &cause)));
    }
}

/// A failed I06 can leave the character in a fight, dead or at its home temple. Its verdict is
/// already recorded, so I07 starts from the entry tile again (as `restage_lost_primary` does in
/// full_e2ef4.rs).
async fn restage_after_failure(
    client: &mut Option<DevClientSession>,
    clients: &SeamClients<'_>,
) -> TestResult {
    let Some(active) = client.as_mut() else {
        *client = Some(connect_world(clients, 0xc9).await?);
        return Ok(());
    };
    evidence(&format!(
        "E2EF3_OBSERVATION {I07} restage=entry-tile from={:?} vitals={:?}",
        active.world_spatial().actor_position,
        active.actor_vitals()
    ));
    let entry = spatial_basis::current(active)?.position(TOWN);
    // The server can refuse a dead character's logout; closing the connection releases it too.
    if let Err(error) = fixture_logout_retrying_busy(active).await {
        evidence(&format!("E2EF3_OBSERVATION {I07} restage-logout: {error}"));
    }
    *client = None;
    reset_core_fixture_position(clients, entry).await?;
    *client = Some(connect_world(clients, 0xc9).await?);
    Ok(())
}

pub(super) async fn run(
    starter: TestResult<DevClientSession>,
    clients: &SeamClients<'_>,
) -> TestResult<DevClientSession> {
    let started = Instant::now();
    let live = match starter {
        Ok(client) => client,
        // The parent observation owns the session and drops it on error.
        Err(_) => match connect_world(clients, 0xc5).await {
            Ok(client) => client,
            Err(error) => {
                setup_failure(started, error.as_ref());
                return Err(error);
            }
        },
    };
    let loaded = (|| {
        let bytes = std::fs::read(required("NODE_BOOT_WORLD_BUNDLE")?)?;
        let pin = serde_json::from_slice(&std::fs::read(required("NODE_BOOT_WORLD_PIN")?)?)?;
        let metadata = crate::qualification::client_world::served_walk(&bytes)?;
        let world = load_world(
            bytes,
            &pin,
            WorldId::decode(&clients.world)?,
            ChannelId::decode(&clients.channel)?,
        )?;
        Ok::<_, Box<dyn std::error::Error>>((metadata, world))
    })();
    let (metadata, world) = match loaded {
        Ok(value) => value,
        Err(error) => {
            setup_failure(started, error.as_ref());
            return Ok(live);
        }
    };
    let town = TOWN;
    let hunt = Hunt {
        world,
        spawns: &metadata.spawns,
    };
    let mut client = Some(live);
    let mut step = "kill";
    let restage = match decay(&mut client, clients, &hunt, &mut step, town).await {
        Ok(()) => {
            result(
                I06,
                started,
                "cockroach-kill-untouched-loot-decay-stale-use-move-fresh-absence",
                None,
            );
            false
        }
        Err(error) => {
            result(
                I06,
                started,
                "",
                Some((step, &error.to_string(), &verdict::classify(error.as_ref()))),
            );
            true
        }
    };

    let started = Instant::now();
    let mut step = "loot-all";
    let restaged: TestResult = if restage {
        restage_after_failure(&mut client, clients)
            .await
            .map_err(|error| format!("restage after {I06}: {error}").into())
    } else {
        Ok(())
    };
    let policy = match restaged {
        Ok(()) => loot_policy(&mut client, clients, &hunt, &mut step, town).await,
        Err(error) => Err(error),
    };
    let mut observed = match policy {
        Err(error) => Err((step, verdict::classify(error.as_ref()), error.to_string())),
        Ok(()) => Ok(()),
    };
    if observed.is_ok() {
        observed = assign_gold_to_backpack(&mut client).await.map_err(|error| {
            (
                "gold-to-backpack",
                verdict::classify(error.as_ref()),
                error.to_string(),
            )
        });
    }
    if observed.is_ok() {
        observed = paladin_quiver(&mut client, clients, &hunt, &metadata.npcs, town)
            .await
            .map_err(|error| {
                (
                    "quiver-ammunition",
                    verdict::classify(error.as_ref()),
                    error.to_string(),
                )
            });
    }
    // A12 owns the Gold Pouch: it buys one in the Store and assigns the Gold category to it.
    result(
        I07,
        started,
        "manual-click,loot-all,accept-skip-filters,relogin-policy-custody,gold-to-backpack,quiver-ammunition",
        observed
            .as_ref()
            .err()
            .map(|(step, cause, observed)| (*step, observed.as_str(), cause)),
    );

    let mut client = client.ok_or("E2EF3 connection closed during fresh admission")?;
    travel(&mut client, world, |at| at == TOWN)
        .await
        .map_err(|error| format!("I07 return to town: {error}"))?;
    if tile(client.world_spatial().actor_position)? != TOWN {
        return Err("I07 return did not reach town".into());
    }
    Ok(client)
}

#[test]
fn manual_click_addresses_the_selected_corpse_item_handle() -> TestResult {
    let selected = ItemHandle::new(11).ok_or("selected item handle")?;
    let instance = [7; 16];
    let payload = click_item_payload(selected)?;
    let request = loot::decode_quick_loot_view_request(&payload, |handle| {
        (handle == selected).then_some(instance)
    })
    .map_err(|error| format!("{error:?}"))?;
    assert_eq!(request.action, Action::Click);
    assert_eq!(request.corpse, Some(instance));
    assert!(loot::decode_quick_loot_view_request(&payload, |_| None).is_err());
    Ok(())
}

#[test]
fn corpse_retirement_requires_the_whole_lifetime_on_the_client() -> TestResult {
    let mut step = "relogin-retirement";
    let mut check = |seen_ms| {
        verify_corpse_retirement_timing(&mut step, 17, UseDisposition::StaleState, seen_ms, None)
    };
    check(88_000)?;
    check(95_000)?;
    for seen_ms in [60_000, 87_999, 95_001] {
        assert!(check(seen_ms).is_err());
    }
    Ok(())
}

#[test]
fn stored_corpse_retirement_requires_the_lifetime_and_its_receipt() -> TestResult {
    let mut step = "relogin-retirement";
    let mut check = |left_at, retired| {
        verify_corpse_retirement_timing(
            &mut step,
            17,
            UseDisposition::StaleState,
            90_000,
            Some(CorpseTiming {
                materialized_at: 1_000,
                left_at,
                retired,
            }),
        )
    };
    check(91_000, Some((91_000, 91_040)))?;
    check(96_000, Some((91_000, 100_000)))?;
    for (left_at, retired) in [
        (90_999, Some((91_000, 91_040))),
        (96_001, Some((91_000, 91_040))),
        (91_500, None),
        (91_500, Some((101_000, 101_040))),
    ] {
        assert!(check(left_at, retired).is_err());
    }
    Ok(())
}

#[test]
fn vendor_placement_allows_two_tiles_of_wander_on_same_floor() {
    let at = TOWN;
    assert!(near_vendor_placement(
        TilePos {
            x: at.x + 2,
            y: at.y - 2,
            ..at
        },
        at
    ));
    assert!(!near_vendor_placement(TilePos { x: at.x + 3, ..at }, at));
    assert!(!near_vendor_placement(
        TilePos {
            floor: at.floor - 1,
            ..at
        },
        at
    ));
}

#[test]
fn hunt_landing_rejects_a_visible_occupant() {
    let adjacent = TilePos {
        x: TOWN.x + 1,
        ..TOWN
    };
    let occupied = BTreeSet::from([adjacent]);
    assert!(!hunt_landing_available(adjacent, &occupied));
    assert!(hunt_landing_available(TOWN, &occupied));
    assert!(!hunt_landing_available(WOLF_TILE, &BTreeSet::new()));
}
