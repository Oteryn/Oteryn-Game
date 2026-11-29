//! W01b — Monster spawn/respawn, derived from the matrix, Crystal reaudit, and
//! `world_respawns.rs`/the spawn owner named by those records.
//!
//! 1. Admit the provisioned node-boot character, load the exact served bundle, walk with native
//!    STEP commands to the authored `oteryn:creature.rat` point, and require its live entity.
//! 2. Send ATTACK_TARGET for that rat; require an accepted/Ok reply, health update(s), removal of
//!    that actor, and the corpse entity at its last position.
//! 3. Remain in player interest through the authored respawn interval. Require no early
//!    replacement, then a new Rat at the authored point during the non-blockable respawn.
//! 4. Walk outside interest with native STEP commands, wait the next authored interval, return,
//!    and require the same replacement generation at the authored point.
//! 5. Send LOGOUT and require Accepted, make a fresh admission, walk back to the point, and
//!    re-check the session-independent World state: the replacement remains live and the killed
//!    actor generation has not returned. Finish with another accepted LOGOUT.
use super::*;
use oteryn_dev_client::{
    DevClientSession, EntityDetail, EntityKind, EntityRef, SessionEvent, WorldSpatialEntity,
};

const ROW: &str = "W01b";
pub(super) const SPAWN: TilePos = TilePos {
    x: 32491,
    y: 32169,
    floor: -7,
};

pub(super) const HUNTER_ENTRY: TilePos = TilePos {
    x: 32467,
    y: 32169,
    floor: -7,
};

// TibiaWiki Rat confirms an unblockable spawn. Crystal 201189f8 provides the
// exact cell interval (data-global/world/world-monster.xml:40449) and corpse
// item (data-global/monster/mammals/rat.lua:36).
pub(super) const RESPAWN_INTERVAL_MS: u32 = 90_000;
pub(super) const RAT_CORPSE_ID: u32 = 5964;

struct Progress {
    step: &'static str,
    started: std::time::Instant,
}

impl Progress {
    fn new() -> Self {
        Self {
            step: "world-bundle",
            started: std::time::Instant::now(),
        }
    }

    fn begin(&mut self, step: &'static str) {
        self.step = step;
        verdict::Harness::global().progress(step);
    }

    fn pass(&mut self, step: &'static str, observed: impl std::fmt::Debug) {
        evidence(&format!(
            "W01B_CHECK step={step} status=PASS observed={observed:?}"
        ));
    }

    fn finish(self, result: &TestResult) {
        let status = if result.is_ok() { "PASS" } else { "FAIL" };
        if let Err(error) = result {
            evidence(&format!(
                "W01B_GAP step={} observed={error} need=server_reply_or_state_delta_for_this_step",
                self.step
            ));
        }
        evidence(&format!(
            "e2e_all scenario={ROW}.full status={status} seconds={:.3}",
            self.started.elapsed().as_secs_f64()
        ));
    }
}

pub(super) async fn run_packet(clients: &SeamClients<'_>) {
    let mut progress = Progress::new();
    progress.begin("world-bundle");
    let result =
        match verdict::indexed_timeout(Duration::from_secs(660), journey(clients, &mut progress))
            .await
        {
            Ok(result) => result,
            Err(_) => Err(format!("timeout while executing step={}", progress.step).into()),
        };
    progress.finish(&result);
}

fn distance(a: TilePos, b: TilePos) -> u16 {
    if a.floor == b.floor {
        a.x.abs_diff(b.x).max(a.y.abs_diff(b.y))
    } else {
        u16::MAX
    }
}

pub(super) fn rat_points<'a>(
    spawns: &'a oteryn_world_bundle::spawn::Table,
) -> impl Iterator<Item = (TilePos, u32)> + 'a {
    spawns.sources.iter().flat_map(move |source| {
        source.points.iter().filter_map(move |point| {
            spawns
                .creatures
                .get(point.creature as usize)
                .filter(|creature| creature.key == "oteryn:creature.rat")
                .map(|_| {
                    (
                        TilePos {
                            x: point.x,
                            y: point.y,
                            floor: source.floor,
                        },
                        point.respawn_ms,
                    )
                })
        })
    })
}

fn rat_at(
    mut entities: impl Iterator<Item = WorldSpatialEntity>,
    at: TilePos,
) -> Option<EntityRef> {
    entities
        .find(|entity| is_rat(entity) && tile(entity.position).ok() == Some(at))
        .map(|entity| entity.entity)
}

pub(super) fn is_rat(entity: &WorldSpatialEntity) -> bool {
    entity.kind == EntityKind::Creature
        && entity
            .display_name
            .is_some_and(|name| name.as_str() == Ok("Rat"))
}

fn visible_rat_at(client: &DevClientSession, at: TilePos) -> Option<EntityRef> {
    client
        .world_entities()
        .and_then(|entities| rat_at(entities.iter().copied(), at))
}

fn entered_rat_at(events: Vec<SessionEvent>, at: TilePos) -> Option<EntityRef> {
    events.into_iter().find_map(|event| {
        let SessionEvent::WorldSpatialEntities(delta) = event else {
            return None;
        };
        rat_at(delta.value.enter.into_iter(), at)
    })
}

pub(super) fn take_hunt_events(client: &mut DevClientSession) -> TestResult<Vec<SessionEvent>> {
    let duplicates = client.session_mut().take_duplicate_outcomes();
    if !duplicates.is_empty() {
        return Err(format!("W01b unexpected duplicate command results: {duplicates:?}").into());
    }
    let events = client.take_events();
    for event in &events {
        if matches!(
            event,
            SessionEvent::Inventory(_)
                | SessionEvent::ContainerViews(_)
                | SessionEvent::OpenContainer(_)
        ) {
            return Err(
                format!("W01b unexpected inventory or container publication: {event:?}").into(),
            );
        }
    }
    Ok(events)
}

async fn pump(client: &mut DevClientSession) -> TestResult<Vec<SessionEvent>> {
    client.service_liveness(Duration::from_millis(100)).await?;
    take_hunt_events(client)
}

async fn wait_until(
    client: &mut DevClientSession,
    deadline: tokio::time::Instant,
    mut predicate: impl FnMut(&DevClientSession) -> bool,
) -> TestResult {
    while !predicate(client) {
        if tokio::time::Instant::now() >= deadline {
            return Err("state delta deadline expired".into());
        }
        pump(client).await?;
    }
    Ok(())
}

fn occupied_by_actor(entity: &WorldSpatialEntity) -> bool {
    matches!(
        entity.kind,
        EntityKind::Creature | EntityKind::Player | EntityKind::Npc
    )
}

fn plan_hunt_route(
    client: &DevClientSession,
    world: &BundleWorld,
    from: TilePos,
    goal: impl Fn(TilePos) -> bool,
    available: impl Fn(TilePos) -> bool,
) -> TestResult<Vec<StepDirection>> {
    // Snapshot occupants once for the planned route. A new occupant on a
    // later STEP is still a failure, so the journey never replans after refusal.
    let occupied = client
        .world_entities()
        .ok_or("W01b route needs the admitted entity view")?
        .iter()
        .filter(|entity| occupied_by_actor(entity))
        .map(|entity| tile(entity.position))
        .collect::<TestResult<std::collections::BTreeSet<_>>>()?;
    route_avoiding(world, from, goal, |at| {
        available(at) && !occupied.contains(&at)
    })
    .ok_or_else(|| format!("W01b no route from {from:?} avoiding visible actors").into())
}

pub(super) async fn walk_first_attempt(
    client: &mut DevClientSession,
    world: &BundleWorld,
    path: &[StepDirection],
) -> TestResult {
    walk_hunt_route(client, world, path).await?;
    Ok(())
}

async fn walk_hunt_route(
    client: &mut DevClientSession,
    world: &BundleWorld,
    path: &[StepDirection],
) -> TestResult<Vec<SessionEvent>> {
    let mut events = Vec::new();
    for &direction in path {
        let from = tile(client.world_spatial().actor_position)?;
        let expected = destination(world, from, direction)
            .filter(|to| *to != from)
            .ok_or("W01b route step has no distinct authored landing")?;
        let occupant_at_landing = |client: &DevClientSession| {
            client.world_entities().and_then(|view| {
                view.iter()
                    .find(|entity| {
                        occupied_by_actor(entity) && tile(entity.position).ok() == Some(expected)
                    })
                    .map(|entity| entity.entity)
            })
        };
        let before = occupant_at_landing(client);
        let outcome = client.step(direction).await?;
        if outcome.disposition == StepDisposition::Blocked {
            let stationary = tile(client.world_spatial().actor_position)? == from
                && outcome.world_spatial_delta.is_none();
            let occupant = harness_support::route_occupant(
                stationary,
                before.filter(|id| occupant_at_landing(client) == Some(*id)),
            );
            return Err(format!(
                "W01b first STEP blocked from={from:?} expected={expected:?} occupant={occupant:?} reply={outcome:?}"
            ).into());
        }
        let observed = tile(client.world_spatial().actor_position)?;
        if outcome.status != CommandStatus::Accepted
            || outcome.disposition != StepDisposition::Moved
            || outcome.world_spatial_delta.is_none()
            || observed != expected
        {
            let occupant = client.world_entities().and_then(|entities| {
                entities
                    .iter()
                    .find(|entity| tile(entity.position).ok() == Some(expected))
            });
            return Err(format!(
                "W01b first STEP {direction:?} from={from:?} expected={expected:?} observed={observed:?} occupant={occupant:?} reply={outcome:?}"
            )
            .into());
        }
        verdict::Harness::global().progress("walk");
        client
            .service_liveness(Duration::from_millis(u64::from(outcome.step_wait_ms)))
            .await?;
        events.extend(take_hunt_events(client)?);
    }
    Ok(events)
}

pub(super) async fn assert_saved_position(
    clients: &SeamClients<'_>,
    position: TilePos,
) -> TestResult {
    use sqlx::Connection as _;
    let mut db = sqlx::PgConnection::connect(clients.url).await?;
    let saved = sqlx::query_as::<_, (i32, i32, i16)>(
        "SELECT tile_x, tile_y, tile_floor
         FROM game_character_last_positions
         WHERE world_id=encode($1,'hex')::uuid AND character_id=encode($2,'hex')::uuid",
    )
    .bind(clients.world.as_slice())
    .bind(clients.characters[0].as_slice())
    .fetch_one(&mut db)
    .await?;
    let expected = (
        i32::from(position.x),
        i32::from(position.y),
        -i16::from(position.floor),
    );
    if saved != expected {
        return Err(format!("W01b durable position={saved:?} expected={expected:?}").into());
    }
    Ok(())
}

pub(super) async fn logout(
    client: &mut DevClientSession,
    clients: &SeamClients<'_>,
) -> TestResult<oteryn_dev_client::native_session::LogoutOutcome> {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(60);
    while client
        .session_mut()
        .combat_state()
        .ok_or("W01b combat state absent")?
        .in_fight
    {
        if tokio::time::Instant::now() >= deadline {
            return Err("W01b combat lock did not clear in its 60-second interval".into());
        }
        pump(client).await?;
    }
    let reply = harness_support::asserted_logout(client, clients.url).await?;
    take_hunt_events(client)?;
    Ok(reply)
}

pub(super) fn rat_corpse(
    entered: &[WorldSpatialEntity],
    position: ActorPosition,
    prior: &[EntityRef],
    definition: u32,
) -> TestResult<WorldSpatialEntity> {
    let mut corpses = entered.iter().filter(|entry| {
        entry.kind == EntityKind::Corpse
            && entry.position == position
            && !prior.contains(&entry.entity)
    });
    let corpse = corpses.next().ok_or_else(|| {
        format!("W01b Rat removal lacked a new corpse at {position:?}: {entered:?}")
    })?;
    if corpses.next().is_some()
        || !matches!(
            corpse.detail,
            EntityDetail::Object { item_definition_ref, quantity: 1, .. }
                | EntityDetail::ObjectWithAppearance { item_definition_ref, quantity: 1, .. }
                if item_definition_ref == definition
        )
    {
        return Err(
            format!("W01b duplicate or wrong Rat corpse at {position:?}: {entered:?}").into(),
        );
    }
    Ok(*corpse)
}

pub(super) fn authored_spawn_cells(
    spawns: &oteryn_world_bundle::spawn::Table,
) -> std::collections::BTreeSet<TilePos> {
    spawns
        .sources
        .iter()
        .flat_map(|source| {
            source.points.iter().map(|point| TilePos {
                x: point.x,
                y: point.y,
                floor: source.floor,
            })
        })
        .collect()
}

// Stage only the dedicated hunter's initial position in the disposable node-boot database.
// The two real admissions and the final saved position still come from Game.
pub(super) async fn seed_hunter_placement(
    row: &str,
    clients: &SeamClients<'_>,
    world: &BundleWorld,
    entry: TilePos,
) -> TestResult {
    use sqlx::Connection as _;

    let frame_digest = world.frame_binding_digest(WorldId::decode(&clients.world)?);
    let map_digest = world.map_revision_digest();
    let mut database = sqlx::PgConnection::connect(clients.url).await?;
    let seeded = sqlx::query(
        "INSERT INTO game_character_last_positions (
             character_id, world_id, tile_x, tile_y, tile_floor, coordinate_frame_digest,
             map_revision_digest, server_artifact_digest, character_lease_generation, write_sequence
         )
         SELECT r.character_id, r.world_id, $4, $5, $6, $7, $8,
                a.server_artifact_digest, 1, 1
         FROM game_character_roots r
         CROSS JOIN LATERAL (
             SELECT server_artifact_digest
             FROM game_content_activations
             WHERE world_id = r.world_id AND channel_id = encode($3, 'hex')::uuid
             ORDER BY activation_sequence DESC LIMIT 1
         ) a
         WHERE r.character_id = encode($1, 'hex')::uuid
           AND r.world_id = encode($2, 'hex')::uuid
           AND r.account_id = $9::uuid
           AND NOT EXISTS (
               SELECT 1 FROM game_durability_reconnect_sessions previous
               WHERE previous.character_id = r.character_id
           )",
    )
    .bind(clients.characters[0].as_slice())
    .bind(clients.world.as_slice())
    .bind(clients.channel.as_slice())
    .bind(i32::from(entry.x))
    .bind(i32::from(entry.y))
    .bind(-i16::from(entry.floor))
    .bind(frame_digest.as_slice())
    .bind(map_digest.as_slice())
    .bind(&clients.accounts[0])
    .execute(&mut database)
    .await?;
    if seeded.rows_affected() != 1 {
        return Err("W01b fixture did not place the dedicated hunter exactly once".into());
    }
    evidence(&format!("FIXTURE_PLACEMENT row={row} position={entry:?}"));
    Ok(())
}

async fn journey(clients: &SeamClients<'_>, progress: &mut Progress) -> TestResult {
    let bytes = std::fs::read(required("NODE_BOOT_WORLD_BUNDLE")?)?;
    let metadata = oteryn_world_bundle::bundle::visit(&bytes, |_, _| Ok(()))?;
    let pin = serde_json::from_slice(&std::fs::read(required("NODE_BOOT_WORLD_PIN")?)?)?;
    let world = load_world(
        bytes,
        &pin,
        WorldId::decode(&clients.world)?,
        ChannelId::decode(&clients.channel)?,
    )?;
    progress.begin("admission");
    let dedicated = character_prep::dedicated_character(clients, "NODE_BOOT_W01B_ACCOUNT").await?;
    let clients = &dedicated.clients(clients);
    let spawn = SPAWN;
    let mut authored = rat_points(&metadata.spawns).filter(|(point, _)| *point == spawn);
    let (_, respawn_ms) = authored
        .next()
        .ok_or("W01b authored Rat point is missing")?;
    if authored.next().is_some() || respawn_ms != RESPAWN_INTERVAL_MS {
        return Err(format!("W01b expected one 90-second Rat spawn at {spawn:?}").into());
    }
    // A spawn cell can already be occupied when the map itself permits walking.
    // Compute each route once with these authored cells excluded before sending STEP.
    let spawn_cells = authored_spawn_cells(&metadata.spawns);
    let available = |at| !spawn_cells.contains(&at);
    let entry = HUNTER_ENTRY;
    if distance(entry, spawn) < 20
        || !available(entry)
        || !world
            .base()
            .tile(entry.x, entry.y, entry.floor)
            .is_some_and(|cell| cell.walkable())
    {
        return Err("W01b initial fixture cell is not walkable ground outside spawn sight".into());
    }
    seed_hunter_placement("W01b.full", clients, world, entry).await?;
    let mut client = character_prep::w01b_rat_hunter("W01b.full", clients, 0xb1).await?;
    if tile(client.world_spatial().actor_position)? != entry {
        return Err(format!("W01b fixture admission did not restore {entry:?}").into());
    }
    progress.begin("initial-spawn");
    let path = plan_hunt_route(
        &client,
        world,
        entry,
        |at| {
            distance(at, spawn) == 1
                && world
                    .base()
                    .tile(at.x, at.y, at.floor)
                    .is_some_and(|cell| !cell.protection_zone())
        },
        available,
    )?;
    if path.is_empty() {
        return Err("W01b has no distinct route from admission to its authored point".into());
    }
    walk_first_attempt(&mut client, world, &path).await?;
    let target = visible_rat_at(&client, spawn).ok_or("no live Rat on the authored spawn cell")?;
    let view = client
        .world_entities()
        .ok_or("W01b entity view absent before attack")?;
    let pre_attack = view
        .get(&target)
        .ok_or("W01b target missing before attack")?;
    if !matches!(
        pre_attack.detail,
        EntityDetail::Actor {
            health_percent: 100,
            ..
        }
    ) {
        return Err(format!("W01b Rat must start at full health: {pre_attack:?}").into());
    }
    let corpse_reference =
        provisioning::item_reference(&provisioning::item_index()?, RAT_CORPSE_ID)?.get();
    let prior_corpses: Vec<_> = view
        .iter()
        .filter(|entity| entity.kind == EntityKind::Corpse)
        .map(|entity| entity.entity)
        .collect();
    let initial_rat_position = pre_attack.position;
    progress.pass("initial-spawn", (spawn, respawn_ms, target));

    progress.begin("kill-command");
    take_hunt_events(&mut client)?;
    let attack = client.session_mut().attack_target(Some(&target)).await?;
    if attack.status != CommandStatus::Accepted
        || attack.disposition != oteryn_protocol_oteryn::attack::AttackIntentDisposition::Ok
    {
        return Err(format!("ATTACK_TARGET reply={attack:?}").into());
    }
    progress.pass("kill-command", attack);
    progress.begin("kill-deltas");
    let deadline = tokio::time::Instant::now() + Duration::from_secs(120);
    verdict::Harness::global().bounded_wait(deadline, "bounded-observation");
    let mut damaged = false;
    let mut removed = false;
    let mut last = initial_rat_position;
    let mut corpse = None;
    let corpse = loop {
        for event in pump(&mut client).await? {
            let SessionEvent::WorldSpatialEntities(delta) = event else {
                continue;
            };
            if delta.server_sequence <= attack.result_server_sequence {
                continue;
            }
            if let Some(updated) = delta
                .value
                .update
                .iter()
                .find(|entry| entry.entity == target)
            {
                last = updated.position;
                damaged |= matches!(updated.detail,
                    EntityDetail::Actor { health_percent, .. }
                    | EntityDetail::ActorWithIcons { health_percent, .. }
                    if (1..100).contains(&health_percent));
            }
            if delta.value.leave.contains(&target) {
                if removed {
                    return Err("W01b duplicate removal of the killed Rat".into());
                }
                removed = true;
                corpse = Some(
                    rat_corpse(&delta.value.enter, last, &prior_corpses, corpse_reference)
                        .map_err(|error| {
                            format!(
                                "W01b command={} removal_sequence={}: {error}",
                                attack.command_id, delta.server_sequence
                            )
                        })?
                        .entity,
                );
            }
        }
        let view = client
            .world_entities()
            .ok_or("W01b entity view absent after attack")?;
        if damaged
            && removed
            && view.get(&target).is_none()
            && let Some(new_corpse) = corpse
            && view.get(&new_corpse).is_some()
        {
            break new_corpse;
        }
        if tokio::time::Instant::now() >= deadline {
            return Err(format!(
                "ATTACK_TARGET accepted but corpse/removal delta timed out: damaged={damaged} removed={removed} corpse={corpse:?} last={last:?} target={:?} attacker={:?}",
                view.get(&target),
                client.world_spatial().actor_position
            )
            .into());
        }
    };
    let kill_observed = tokio::time::Instant::now();
    progress.pass("kill-deltas", (target, corpse, last));

    // Observe from the west approach corridor so the replacement cannot
    // close the single-tile exit next to its spawn while we wait.
    progress.begin("observer-position");
    let observer = TilePos { x: 32480, ..spawn };
    let from = tile(client.world_spatial().actor_position)?;
    let to_observer = plan_hunt_route(&client, world, from, |at| at == observer, available)?;
    let events = walk_hunt_route(&mut client, world, &to_observer).await?;
    if entered_rat_at(events, spawn).is_some() {
        return Err("W01b replacement entered during the pre-respawn observer approach".into());
    }
    let nearby = tile(client.world_spatial().actor_position)?;
    if nearby != observer {
        return Err(format!("W01b observer landed at {nearby:?}, expected {observer:?}").into());
    }
    progress.begin("no-early-respawn");
    if nearby == spawn {
        return Err("W01b respawn observer occupies the spawn cell".into());
    }
    let no_early_respawn_until =
        kill_observed + Duration::from_millis(u64::from(respawn_ms) + 1_000);
    verdict::Harness::global().bounded_wait(no_early_respawn_until, "bounded-observation");
    while tokio::time::Instant::now() < no_early_respawn_until {
        let events = pump(&mut client).await?;
        if entered_rat_at(events, spawn).is_some() || visible_rat_at(&client, spawn).is_some() {
            return Err(
                "a replacement appeared before the non-blockable Rat warning elapsed".into(),
            );
        }
    }
    progress.pass("no-early-respawn", (spawn, nearby, respawn_ms));

    progress.begin("nearby-replacement");
    let deadline = no_early_respawn_until + Duration::from_secs(10);
    let nearby_replacement = loop {
        let events = pump(&mut client).await?;
        if let Some(replacement) = entered_rat_at(events, spawn) {
            if replacement == target {
                return Err("killed Rat generation re-entered at the authored point".into());
            }
            break replacement;
        }
        if tokio::time::Instant::now() >= deadline {
            let observed = client.world_entities().and_then(|entities| {
                entities
                    .iter()
                    .find(|entity| tile(entity.position).ok() == Some(spawn))
            });
            return Err(format!(
                "no replacement entry at non-blockable Rat spawn={spawn:?} observer={nearby:?} authored_ms={respawn_ms} on_spawn={observed:?}"
            )
            .into());
        }
    };
    progress.pass("nearby-replacement", nearby_replacement);

    progress.begin("leave-interest");
    let from = tile(client.world_spatial().actor_position)?;
    if distance(from, spawn) >= 20 {
        return Err("W01b observer must start inside the leave-interest boundary".into());
    }
    let away = plan_hunt_route(&client, world, from, |at| at == HUNTER_ENTRY, available)?;
    walk_first_attempt(&mut client, world, &away).await?;
    let outside = tile(client.world_spatial().actor_position)?;
    if distance(outside, spawn) < 20 {
        return Err(format!("W01b STEP route never left spawn interest: {outside:?}").into());
    }
    progress.pass("leave-interest", outside);
    // Keep answering liveness while the interval runs out; a bare sleep lets
    // the server drop the session as unresponsive.
    let until = tokio::time::Instant::now() + Duration::from_millis(u64::from(respawn_ms) + 1_000);
    verdict::Harness::global().bounded_wait(until, "bounded-observation");
    while tokio::time::Instant::now() < until {
        client.service_liveness(Duration::from_millis(500)).await?;
        take_hunt_events(&mut client)?;
    }
    progress.begin("return-to-spawn");
    let from = tile(client.world_spatial().actor_position)?;
    if from != outside {
        return Err(format!("W01b observer moved while waiting outside: {from:?}").into());
    }
    let back = plan_hunt_route(
        &client,
        world,
        from,
        |at| distance(at, spawn) == 1,
        available,
    )?;
    walk_first_attempt(&mut client, world, &back).await?;
    let returned = tile(client.world_spatial().actor_position)?;
    if distance(returned, spawn) != 1 {
        return Err(format!("W01b return did not land beside the Rat spawn: {returned:?}").into());
    }
    progress.begin("replacement-delta");
    wait_until(
        &mut client,
        tokio::time::Instant::now() + Duration::from_secs(10),
        |client| visible_rat_at(client, spawn).is_some_and(|entity| entity != target),
    )
    .await?;
    let replacement = visible_rat_at(&client, spawn).ok_or("replacement disappeared")?;
    if replacement != nearby_replacement {
        return Err("return to the spawn observed a different replacement generation".into());
    }
    progress.pass("replacement-delta", replacement);

    progress.begin("logout");
    let saved = tile(client.world_spatial().actor_position)?;
    let old_session = client.join_snapshot().game_session_id;
    if saved == entry {
        return Err("W01b logout position must differ from first admission".into());
    }
    logout(&mut client, clients).await?;
    drop(client);
    progress.pass("logout", (old_session, saved));
    progress.begin("fresh-admission");
    let mut fresh = connect_character(clients, 0xb2, 0).await?;
    let restored = tile(fresh.world_spatial().actor_position)?;
    if fresh.join_snapshot().game_session_id == old_session || restored != saved {
        return Err(
            format!("W01b fresh admission position={restored:?} expected={saved:?}").into(),
        );
    }
    assert_saved_position(clients, saved).await?;
    progress.begin("fresh-admission-route");
    let path = plan_hunt_route(
        &fresh,
        world,
        restored,
        |at| distance(at, spawn) == 1,
        available,
    )?;
    walk_first_attempt(&mut fresh, world, &path).await?;
    progress.begin("fresh-admission-state");
    wait_until(
        &mut fresh,
        tokio::time::Instant::now() + Duration::from_secs(10),
        |client| visible_rat_at(client, spawn) == Some(replacement),
    )
    .await?;
    if fresh
        .world_entities()
        .is_some_and(|entities| entities.get(&target).is_some())
    {
        return Err("killed actor generation returned after fresh admission".into());
    }
    progress.pass("fresh-admission-state", replacement);
    progress.begin("final-logout");
    logout(&mut fresh, clients).await?;
    drop(fresh);
    progress.pass("final-logout", "released");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spawn_check_requires_a_rat() -> TestResult {
        use oteryn_protocol_oteryn::entity_names::EntityDisplayName;

        let decoy = WorldSpatialEntity {
            motion: None,
            display_name: Some(
                EntityDisplayName::new("Cave Rat")
                    .map_err(|error| format!("display name: {error:?}"))?,
            ),
            kind: EntityKind::Creature,
            entity: EntityRef {
                identity: v7(10, 1),
                generation: 1,
            },
            position: ActorPosition {
                x: 0,
                y: 0,
                floor: 7,
            },
            detail: EntityDetail::Actor {
                direction: StepDirection::East,
                appearance_ref: 1,
                health_percent: 100,
            },
        };
        let rat = WorldSpatialEntity {
            display_name: Some(
                EntityDisplayName::new("Rat")
                    .map_err(|error| format!("display name: {error:?}"))?,
            ),
            entity: EntityRef {
                identity: v7(10, 2),
                generation: 1,
            },
            ..decoy
        };
        let at = tile(rat.position)?;
        assert_eq!(rat_at([decoy].into_iter(), at), None);
        assert_eq!(rat_at([decoy, rat].into_iter(), at), Some(rat.entity));
        Ok(())
    }

    #[test]
    fn distance_is_floor_scoped() {
        let at = TilePos {
            x: 10,
            y: 10,
            floor: -7,
        };
        assert_eq!(
            distance(
                at,
                TilePos {
                    x: 13,
                    y: 8,
                    floor: -7
                }
            ),
            3
        );
        assert_eq!(
            distance(
                at,
                TilePos {
                    x: 10,
                    y: 10,
                    floor: -6
                }
            ),
            u16::MAX
        );
    }
}
