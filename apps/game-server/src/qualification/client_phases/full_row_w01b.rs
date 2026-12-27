//! W01b — Monster spawn/respawn, derived from the matrix, Crystal reaudit, and
//! `world_respawns.rs`/the spawn owner named by those records.
//!
//! 1. Admit the provisioned node-boot character, load the exact served bundle, walk with native
//!    STEP commands to the authored `oteryn:creature.rat` point, and require its live entity.
//! 2. Send ATTACK_TARGET for that rat; require an accepted/Ok reply, damage, removal of that
//!    actor, and its corpse entity at the exact committed death position.
//! 3. Remain in player interest through the authored respawn interval. This is the refusal path:
//!    require the dead actor to stay absent and no new creature to enter at its authored point.
//! 4. Use the cave ladder to leave interest, wait the next authored interval, return, and require
//!    a new live creature generation at the authored point (the successful respawn).
//! 5. Send LOGOUT and require Accepted, make a fresh admission, walk back to the point, and
//!    re-check the session-independent World state: the replacement remains live and the killed
//!    actor generation has not returned. Finish with another accepted LOGOUT.
use super::*;
use crate::movement::interest::{VisibilityPosition, VisibilitySettings};
use oteryn_dev_client::{
    DevClientSession, EntityDetail, EntityKind, EntityRef, SessionEvent, WorldSpatialEntity,
};
use oteryn_protocol_oteryn::analyser::{AnalyserFact, AnalyserImpact};
use std::{cell::Cell, collections::BTreeSet};

const ROW: &str = "W01b";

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
        match verdict::indexed_timeout(Duration::from_secs(420), journey(clients, &mut progress))
            .await
        {
            Ok(result) => result,
            Err(_) => Err(format!("timeout while executing step={}", progress.step).into()),
        };
    progress.finish(&result);
}

pub(super) fn distance(a: TilePos, b: TilePos) -> u16 {
    if a.floor == b.floor {
        a.x.abs_diff(b.x).max(a.y.abs_diff(b.y))
    } else {
        u16::MAX
    }
}

fn rat_points<'a>(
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

fn is_rat(entity: &WorldSpatialEntity) -> bool {
    entity.kind == EntityKind::Creature
        && entity
            .display_name
            .is_some_and(|name| name.as_str() == Ok("Rat"))
}

fn visible_new_rat_at(
    client: &DevClientSession,
    at: TilePos,
    previous: &BTreeSet<EntityRef>,
) -> Option<EntityRef> {
    client.world_entities().and_then(|entities| {
        rat_at(
            entities
                .iter()
                .filter(|entity| !previous.contains(&entity.entity))
                .copied(),
            at,
        )
    })
}

/// The new Rat of this spawn point among entities that just entered the view. It starts chasing
/// before the first frame reaches the player, so it may already stand up to two tiles from its
/// authored tile; a Rat no farther from another authored point is that point's.
fn entered_from(
    entered: &[WorldSpatialEntity],
    spawn: TilePos,
    points: &[TilePos],
    previous: &BTreeSet<EntityRef>,
) -> Option<EntityRef> {
    let gap = |a: TilePos, b: TilePos| {
        (a.floor == b.floor).then(|| a.x.abs_diff(b.x).max(a.y.abs_diff(b.y)))
    };
    entered
        .iter()
        .filter(|entity| is_rat(entity) && !previous.contains(&entity.entity))
        .find(|entity| {
            tile(entity.position)
                .ok()
                .and_then(|at| Some((at, gap(at, spawn)?)))
                .is_some_and(|(at, home)| {
                    home <= 2
                        && !points.iter().any(|&other| {
                            other != spawn && gap(at, other).is_some_and(|d| d <= home)
                        })
                })
        })
        .map(|entity| entity.entity)
}

async fn pump(client: &mut DevClientSession) -> TestResult<Vec<oteryn_dev_client::SessionEvent>> {
    client.service_liveness(Duration::from_millis(100)).await?;
    Ok(client.take_events())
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

fn rest_route(client: &DevClientSession, world: &BundleWorld) -> TestResult<Vec<TownAction>> {
    let from = tile(client.world_spatial().actor_position)?;
    let blocked = visible_blocking_tiles(client);
    town_action_route_avoiding(
        world,
        from,
        |at| is_logout_rest_tile(world, at),
        true,
        |at| !blocked.contains(&at),
    )
    .ok_or_else(|| "no legitimate route to a protection zone that admits logout".into())
}

/// The server warns this long before a replacement appears (`SPAWN_WARNING_MICROS`).
const SPAWN_WARNING_MS: u64 = 4_200;

/// One occupancy retry of the server, its warning and the pulse that runs it.
const OCCUPIED_RETRY_MS: u64 =
    crate::map::boot::BUNDLE_OCCUPANCY_RETRY_MS + SPAWN_WARNING_MS + 5_000;

fn spawn_visible(observer: TilePos, spawn: TilePos) -> bool {
    let position = |at: TilePos| {
        VisibilityPosition::new(i32::from(at.x), i32::from(at.y), -i16::from(at.floor)).ok()
    };
    position(observer)
        .zip(position(spawn))
        .is_some_and(|(observer, spawn)| VisibilitySettings::REFERENCE.can_see(observer, spawn))
}

async fn logout(client: &mut DevClientSession, world: &BundleWorld) -> TestResult {
    let path = rest_route(client, world)?;
    walk_town_actions(client, world, &path).await?;
    let (result, detail, _, _) = fixture_logout_retrying_busy(client).await?;
    if result != Some(oteryn_protocol_oteryn::logout::LogoutResult::Accepted) {
        return Err(format!("logout reply={detail}").into());
    }
    Ok(())
}

async fn journey(clients: &SeamClients<'_>, progress: &mut Progress) -> TestResult {
    let bytes = std::fs::read(required("NODE_BOOT_WORLD_BUNDLE")?)?;
    let metadata = crate::qualification::client_world::served_walk(&bytes)?;
    let pin = serde_json::from_slice(&std::fs::read(required("NODE_BOOT_WORLD_PIN")?)?)?;
    let world = load_world(
        bytes,
        &pin,
        WorldId::decode(&clients.world)?,
        ChannelId::decode(&clients.channel)?,
    )?;
    progress.begin("admission");
    let mut client = connect_world(clients, 0xb1).await?;
    let encounter = spawn_journey(clients, progress, &mut client, world, &metadata.spawns).await;
    if encounter.is_ok() {
        progress.begin("logout");
    }
    let released = logout(&mut client, world).await;
    if let Err(error) = &released {
        evidence(&format!("W01B_RELEASE_GAP {error}"));
    }
    let (stand, target, replacement) = encounter?;
    released?;
    progress.pass("logout", "Accepted");
    drop(client);

    progress.begin("fresh-admission");
    let mut fresh = connect_world(clients, 0xb2).await?;
    let checked = async {
        progress.begin("fresh-admission-route");
        let path = rat_followup_route(world, tile(fresh.world_spatial().actor_position)?, |at| {
            at == stand
        })
        .ok_or("fresh admission cannot route to rat spawn")?;
        walk_town_actions(&mut fresh, world, &path).await?;
        progress.begin("fresh-admission-state");
        wait_until(
            &mut fresh,
            tokio::time::Instant::now() + Duration::from_secs(10),
            |client| {
                client
                    .world_entities()
                    .is_some_and(|entities| entities.get(&replacement).is_some())
            },
        )
        .await?;
        if fresh
            .world_entities()
            .is_some_and(|entities| entities.get(&target).is_some())
        {
            return Err("killed actor generation returned after fresh admission".into());
        }
        progress.pass("fresh-admission-state", replacement);
        TestResult::Ok(())
    }
    .await;
    if checked.is_ok() {
        progress.begin("final-logout");
    }
    let released = logout(&mut fresh, world).await;
    if let Err(error) = &released {
        evidence(&format!("W01B_RELEASE_GAP {error}"));
    }
    checked?;
    released?;
    progress.pass("final-logout", "Accepted");
    Ok(())
}

fn adjacent_tiles(at: TilePos) -> impl Iterator<Item = TilePos> {
    (-1..=1).flat_map(move |dy| (-1..=1).filter_map(move |dx| town_actions::offset(at, dx, dy)))
}

#[derive(Clone, Copy)]
struct Encounter {
    stand: TilePos,
    spawn: TilePos,
    respawn_ms: u32,
    exit: TownAction,
}

fn rat_stands(
    world: &BundleWorld,
    from: TilePos,
    spawns: &oteryn_world_bundle::spawn::Table,
) -> BTreeMap<TilePos, Encounter> {
    use super::town_actions::ladder_ascent;
    use crate::map::floor::Ground;

    let rats: BTreeMap<_, _> = rat_points(spawns)
        .filter(|(at, _)| map_journey::in_town(*at, from))
        .collect();
    let mut stands = BTreeMap::new();
    for (&spawn, &respawn_ms) in &rats {
        for stand in adjacent_tiles(spawn).filter(|at| {
            !rats.contains_key(at)
                && world.qualification_step_ground(*at) == Ground::Walkable
                && world
                    .base()
                    .tile(at.x, at.y, at.floor)
                    .is_some_and(|tile| !tile.protection_zone())
        }) {
            // Both respawn observations use this stand. A floor use can leave
            // interest even when the surviving Rats occupy nearby walking tiles.
            let exit = adjacent_tiles(stand)
                .filter_map(|at| ladder_ascent(world, at))
                .find(|(landing, _)| {
                    landing.floor == TOWN.floor && !spawn_visible(*landing, spawn)
                });
            if let Some((_, exit)) = exit {
                stands.entry(stand).or_insert(Encounter {
                    stand,
                    spawn,
                    respawn_ms,
                    exit,
                });
            }
        }
    }
    stands
}

fn plan_encounter(
    world: &BundleWorld,
    from: TilePos,
    spawns: &oteryn_world_bundle::spawn::Table,
    blocked: &BTreeSet<TilePos>,
) -> TestResult<(Encounter, Vec<TownAction>)> {
    let stands = rat_stands(world, from, spawns);
    let selected = Cell::new(None);
    let path = town_action_route_avoiding(
        world,
        from,
        |at| {
            selected.set(stands.get(&at).copied());
            selected.get().is_some()
        },
        true,
        |at| !blocked.contains(&at),
    )
    .ok_or("no route to an authored Rat beside a cave exit")?;
    Ok((
        selected
            .get()
            .ok_or("Rat encounter selected no standing tile")?,
        path,
    ))
}

async fn spawn_journey(
    clients: &SeamClients<'_>,
    progress: &mut Progress,
    client: &mut DevClientSession,
    world: &BundleWorld,
    spawns: &oteryn_world_bundle::spawn::Table,
) -> TestResult<(TilePos, EntityRef, EntityRef)> {
    progress.begin("initial-spawn");
    let from = tile(client.world_spatial().actor_position)?;
    let (
        Encounter {
            stand,
            spawn,
            respawn_ms,
            exit,
        },
        path,
    ) = plan_encounter(world, from, spawns, &visible_blocking_tiles(client))?;
    let observe_spawn = |client: &DevClientSession| {
        client
            .world_entities()
            .and_then(|entities| rat_at(entities.iter().copied(), spawn))
    };
    let mut target = observe_spawn(client);
    town_actions::walk_town_actions_observed(client, world, &path, None, |event| {
        if target.is_none()
            && let SessionEvent::WorldSpatialEntities(delta) = event
        {
            target = rat_at(
                delta.value.enter.iter().chain(&delta.value.update).copied(),
                spawn,
            );
        }
    })
    .await?;
    let target = target
        .or_else(|| observe_spawn(client))
        .filter(|target| {
            client
                .world_entities()
                .is_some_and(|entities| entities.get(target).is_some())
        })
        .ok_or("the authored Rat beside the cave exit was not visible")?;
    progress.pass("initial-spawn", (spawn, respawn_ms, target));
    let mut previous_rats: BTreeSet<_> = client
        .world_entities()
        .into_iter()
        .flat_map(|entities| {
            entities
                .iter()
                .filter(|entity| is_rat(entity))
                .map(|entity| entity.entity)
        })
        .collect();

    progress.begin("kill-command");
    client.take_events();
    let attack = client.session_mut().attack_target(Some(&target)).await?;
    if attack.disposition != oteryn_protocol_oteryn::attack::AttackIntentDisposition::Ok {
        return Err(format!("ATTACK_TARGET reply={attack:?}").into());
    }
    progress.pass("kill-command", attack);
    progress.begin("kill-deltas");
    let deadline = tokio::time::Instant::now() + Duration::from_secs(120);
    verdict::Harness::global().bounded_wait(deadline, "bounded-observation");
    let mut last_live = client
        .world_entities()
        .and_then(|entities| entities.get(&target))
        .map(|entity| entity.position);
    wait_for_kill_deltas(target, &mut previous_rats, deadline, async || {
        let events = pump(client).await?;
        last_live = client
            .world_entities()
            .and_then(|entities| entities.get(&target))
            .map(|entity| entity.position)
            .or(last_live);
        Ok(events)
    })
    .await?;
    let killed_at = tokio::time::Instant::now();
    // The exact death receipt binds the corpse to this target and attacker even
    // when the visibility owner coalesces the Rat's final movement with removal.
    let death = committed_hunt_death(
        client,
        clients,
        Some(clients.characters[1]),
        "oteryn:creature.rat",
        target,
        deadline,
    )
    .await?;
    if !death.awards.contains_key(&clients.characters[1]) {
        return Err("the selected Rat's death awarded no experience to its attacker".into());
    }
    let corpse_ref = EntityRef {
        identity: death.actor.corpse_identity(),
        generation: 0,
    };
    wait_until(client, deadline, |client| {
        client.world_entities().is_some_and(|entities| {
            entities.get(&target).is_none()
                && entities
                    .get(&corpse_ref)
                    .is_some_and(|corpse| corpse.kind == EntityKind::Corpse)
        })
    })
    .await?;
    let observed = client
        .world_entities()
        .and_then(|entities| entities.get(&corpse_ref))
        .ok_or("the selected Rat's corpse disappeared before its position was read")?
        .position;
    // The corpse of an ordinary kill lies in the server's memory alone until a player takes
    // something, so no stored row can confirm its tile. Its identity already binds it to this
    // death; its tile must be the last one the Rat was seen on, or a step beside it.
    verify_corpse_position(
        observed,
        last_live.ok_or("the selected Rat was never seen alive during the fight")?,
    )?;
    progress.pass("kill-deltas", (target, corpse_ref, observed));

    progress.begin("nearby-refusal");
    if !spawn_visible(tile(client.world_spatial().actor_position)?, spawn) {
        return Err("waiting position is outside the authored spawn's interest".into());
    }
    // The authored delay runs from the death, not from its receipt. A Rat is not held back by a
    // player nearby, so its replacement comes when the warning after the delay has ended.
    let blocked_until = killed_at + Duration::from_millis(u64::from(respawn_ms) + 1_000);
    if tokio::time::Instant::now() >= blocked_until {
        return Err(
            "the death receipt or the corpse came after the respawn delay, so the refusal was not observed"
                .into(),
        );
    }
    verdict::Harness::global().bounded_wait(blocked_until, "bounded-observation");
    while tokio::time::Instant::now() < blocked_until {
        pump(client).await?;
        if visible_new_rat_at(client, spawn, &previous_rats).is_some()
            || client
                .world_entities()
                .is_some_and(|entities| entities.get(&target).is_some())
        {
            return Err("nearby refusal observed an unexpected respawn entity enter delta".into());
        }
        // A live neighbour can walk across the vacated tile. Remember every
        // generation seen while waiting so it cannot be mistaken for the replacement.
        if let Some(entities) = client.world_entities() {
            previous_rats.extend(
                entities
                    .iter()
                    .filter(|entity| is_rat(entity))
                    .map(|entity| entity.entity),
            );
        }
    }
    progress.pass("nearby-refusal", (spawn, respawn_ms));

    progress.begin("leave-interest");
    walk_town_actions(client, world, &[exit]).await?;
    let outside = tile(client.world_spatial().actor_position)?;
    if spawn_visible(outside, spawn) {
        return Err("retreat left the authored spawn in player interest".into());
    }
    progress.pass("leave-interest", outside);
    // Keep answering liveness while the interval runs out; a bare sleep lets
    // the server drop the session as unresponsive.
    // The spawn warning runs after the interval. Coming back during it draws a
    // neighbour onto the spawn tile, and an occupied tile postpones the replacement.
    let until = tokio::time::Instant::now()
        + Duration::from_millis(u64::from(respawn_ms) + SPAWN_WARNING_MS + 1_000);
    verdict::Harness::global().bounded_wait(until, "bounded-observation");
    while tokio::time::Instant::now() < until {
        client.service_liveness(Duration::from_millis(500)).await?;
    }
    progress.begin("return-to-spawn");
    let back = rat_followup_route(world, tile(client.world_spatial().actor_position)?, |at| {
        at == stand
    })
    .ok_or("no legitimate return route to rat spawn")?;
    // The replacement starts chasing as soon as it sees the returning player, so
    // its authored tile is read from the delta that brings it into interest.
    let points: Vec<_> = rat_points(spawns).map(|(at, _)| at).collect();
    let mut replacement = None;
    let mut remaining = back.as_slice();
    while !remaining.is_empty() {
        let elsewhere = tile(client.world_spatial().actor_position)?.floor != spawn.floor;
        let (part, later) = remaining.split_at(if elsewhere { 1 } else { remaining.len() });
        remaining = later;
        town_actions::walk_town_actions_observed(client, world, part, None, |event| {
            if replacement.is_none()
                && let SessionEvent::WorldSpatialEntities(delta) = event
            {
                replacement = entered_from(&delta.value.enter, spawn, &points, &previous_rats);
            }
        })
        .await?;
        // The frame that brings the player to this floor can carry the Rat as part of the whole
        // view instead of an enter delta. Only this first view counts: later a neighbour can
        // walk up to the spawn.
        if elsewhere
            && replacement.is_none()
            && tile(client.world_spatial().actor_position)?.floor == spawn.floor
        {
            let visible: Vec<_> = client
                .world_entities()
                .into_iter()
                .flat_map(|entities| entities.iter())
                .copied()
                .collect();
            replacement = entered_from(&visible, spawn, &points, &previous_rats);
        }
    }
    progress.begin("replacement-delta");
    if replacement.is_none() {
        // An occupied spawn tile postpones the Rat by one server retry and its warning.
        let deadline = tokio::time::Instant::now() + Duration::from_millis(OCCUPIED_RETRY_MS);
        verdict::Harness::global().bounded_wait(deadline, "bounded-observation");
        while replacement.is_none() {
            for event in pump(client).await? {
                if replacement.is_none()
                    && let SessionEvent::WorldSpatialEntities(delta) = event
                {
                    replacement = entered_from(&delta.value.enter, spawn, &points, &previous_rats);
                }
            }
            if tokio::time::Instant::now() >= deadline {
                break;
            }
        }
    }
    let Some(replacement) = replacement else {
        let visible: Vec<_> = client
            .world_entities()
            .into_iter()
            .flat_map(|entities| entities.iter())
            .filter(|entity| is_rat(entity))
            .map(|entity| (entity.entity, entity.position, previous_rats.contains(&entity.entity)))
            .collect();
        return Err(format!(
            "no replacement Rat entered from the spawn: visible Rats (known before)={visible:?}"
        )
        .into());
    };
    if client
        .world_entities()
        .is_none_or(|entities| entities.get(&replacement).is_none())
    {
        return Err(format!("the replacement Rat {replacement:?} left the view again").into());
    }
    progress.pass("replacement-delta", replacement);
    Ok((stand, target, replacement))
}

async fn wait_for_kill_deltas(
    target: EntityRef,
    previous_rats: &mut BTreeSet<EntityRef>,
    deadline: tokio::time::Instant,
    mut observe: impl AsyncFnMut() -> TestResult<Vec<SessionEvent>>,
) -> TestResult {
    let mut damaged = false;
    let mut removed = false;
    while !removed || !damaged {
        for event in observe().await? {
            match event {
                SessionEvent::WorldSpatialEntities(delta) => {
                    removed |= delta.value.leave.contains(&target);
                    damaged |= delta.value.update.iter().any(|entry| entry.entity == target
                        && matches!(entry.detail, EntityDetail::Actor { health_percent, .. }
                            | EntityDetail::ActorWithIcons { health_percent, .. } if health_percent < 100));
                    previous_rats.extend(
                        delta
                            .value
                            .enter
                            .iter()
                            .filter(|entry| is_rat(entry))
                            .map(|entry| entry.entity),
                    );
                }
                // A lethal hit can publish the removal and corpse together. The analyser
                // still publishes the committed damage from our selected attack.
                SessionEvent::AnalyserFacts(delta) => {
                    damaged |= delta.value.iter().any(outgoing_damage)
                }
                SessionEvent::AnalyserAttributedFacts(delta) => {
                    damaged |= delta.value.iter().any(|entry| outgoing_damage(&entry.fact))
                }
                _ => {}
            }
        }
        if (!removed || !damaged) && tokio::time::Instant::now() >= deadline {
            return Err(format!("ATTACK_TARGET accepted but kill delta timed out: damage={damaged} removal={removed}").into());
        }
    }
    Ok(())
}

fn outgoing_damage(fact: &AnalyserFact) -> bool {
    matches!(fact, AnalyserFact::Impact(AnalyserImpact::Damage { .. }))
}

/// The visibility owner may join the Rat's final step with its removal, hence one tile.
fn verify_corpse_position(corpse: ActorPosition, last_live: ActorPosition) -> TestResult {
    let apart = corpse
        .x
        .abs_diff(last_live.x)
        .max(corpse.y.abs_diff(last_live.y));
    if corpse.floor != last_live.floor || apart > 1 {
        return Err(format!(
            "corpse position {corpse:?} is not where the Rat was last seen alive {last_live:?}"
        )
        .into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn authored_rat_encounter_exits_interest_without_walking_in_the_cave() -> TestResult {
        std::thread::Builder::new()
            .stack_size(64 << 20)
            .spawn(|| -> Result<(), String> {
                check_authored_encounter().map_err(|e| e.to_string())
            })?
            .join()
            .map_err(|_| "Rat encounter geometry check panicked")??;
        Ok(())
    }

    fn check_authored_encounter() -> TestResult {
        let (world, manifest, _) = compiled_town_bundle()?;
        let (encounter, _) = plan_encounter(&world, TOWN, &manifest.spawns, &BTreeSet::new())?;
        let TownAction::ChangeFloor { key, landing } = encounter.exit else {
            return Err("Rat encounter exit is not a floor use".into());
        };
        let (ladder, _) = crate::map::view::placement_of(key).ok_or("ladder placement missing")?;
        assert_eq!(distance(encounter.stand, encounter.spawn), 1);
        assert!(distance(encounter.stand, ladder) <= 1);
        assert!(spawn_visible(encounter.stand, encounter.spawn));
        assert!(!spawn_visible(landing, encounter.spawn));
        assert!(rat_followup_route(&world, landing, |at| at == encounter.stand).is_some());
        assert!(
            rat_followup_route(&world, landing, |at| is_logout_rest_tile(&world, at)).is_some()
        );

        let from = TilePos {
            x: 32366,
            y: 32214,
            floor: -7,
        };
        let blocked = TilePos { x: 32367, ..from };
        let (_, path) = plan_encounter(&world, from, &manifest.spawns, &BTreeSet::from([blocked]))?;
        assert!(!path.is_empty());
        assert!(!matches!(path.first(), Some(TownAction::Step(direction))
            if destination(&world, from, *direction) == Some(blocked)));
        Ok(())
    }

    #[test]
    fn kill_wait_accepts_a_lethal_hit_away_from_spawn_without_a_live_update() -> TestResult {
        use oteryn_dev_client::AppliedDelta;
        use oteryn_protocol_oteryn::damage_element::DamageElement;
        use oteryn_protocol_oteryn::world_spatial_entities::WorldSpatialEntitiesDelta;

        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_time()
            .start_paused(true)
            .build()?;
        runtime.block_on(async {
            let spawn = ActorPosition {
                x: 10,
                y: 10,
                floor: 7,
            };
            let last = ActorPosition { x: 12, ..spawn };
            let target = EntityRef {
                identity: v7(10, 2),
                generation: 1,
            };
            let corpse = WorldSpatialEntity {
                detail: EntityDetail::Object {
                    item_definition_ref: 1,
                    item_handle: None,
                    quantity: 1,
                },
                kind: EntityKind::Corpse,
                entity: EntityRef {
                    identity: v7(10, 3),
                    generation: 0,
                },
                position: last,
                display_name: None,
                motion: None,
            };
            let mut frames = [
                vec![SessionEvent::WorldSpatialEntities(AppliedDelta {
                    server_sequence: 1,
                    base_revision: 1,
                    new_revision: 2,
                    value: WorldSpatialEntitiesDelta {
                        content_generation: [1; 32],
                        actor_position: spawn,
                        enter: vec![corpse],
                        update: vec![],
                        leave: vec![target],
                    },
                })],
                vec![SessionEvent::AnalyserFacts(AppliedDelta {
                    server_sequence: 2,
                    base_revision: 2,
                    new_revision: 3,
                    value: vec![AnalyserFact::Impact(AnalyserImpact::Damage {
                        value: std::num::NonZeroU32::MIN,
                        element: DamageElement::Physical,
                    })],
                })],
            ]
            .into_iter();
            let mut previous_rats = BTreeSet::from([target]);
            let mut observed_corpse = None;
            wait_for_kill_deltas(
                target,
                &mut previous_rats,
                tokio::time::Instant::now() + Duration::from_secs(1),
                async || {
                    let batch = frames.next().ok_or("all kill deltas were consumed")?;
                    for event in &batch {
                        if let SessionEvent::WorldSpatialEntities(delta) = event {
                            observed_corpse = delta
                                .value
                                .enter
                                .iter()
                                .find(|entry| {
                                    entry.entity == corpse.entity
                                        && entry.kind == EntityKind::Corpse
                                })
                                .copied();
                        }
                    }
                    Ok(batch)
                },
            )
            .await?;
            let observed = observed_corpse.ok_or("corpse was not published with the lethal hit")?;
            assert_eq!((observed.entity, observed.position), (corpse.entity, last));
            verify_corpse_position(observed.position, last)?;
            assert!(verify_corpse_position(observed.position, spawn).is_err());
            assert_eq!(frames.len(), 0, "removal alone must not prove damage");
            assert_eq!(previous_rats, BTreeSet::from([target]));
            Ok(())
        })
    }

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
