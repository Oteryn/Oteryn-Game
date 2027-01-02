//! A30: bosses that appear by themselves, and the rare single creatures of the World.
//!
//! The node does the spawning. `a30_hold.sql` runs before the Channel gets its node and marks every
//! such boss as alive elsewhere, so each one is still absent when its case starts. A case takes
//! the hold away for one boss and then only watches: no creature is ever placed by the test.
//! Place, floor, name, LOOK text and corpse are Crystal's (`a30_bosses.tsv` names file:line).
//! Interval and daily chance are Oteryn's own `boss_policy`, an owner decision.
//!
//! OTERYN_E2E_ROW_PART=0 (default) plays the bosses, 1 the single creatures that return after an
//! hour or more. OTERYN_E2E_A30_BATCH=start:len selects table rows, default 0:4.
use super::*;
use full_row_a17::{Steps, require, within};
use oteryn_dev_client::{
    DevClientSession, EntityDetail, EntityKind, EntityRef, SessionEvent, WorldSpatialEntity,
};
use oteryn_protocol_oteryn::{
    actor_spell::SpellTarget,
    attack::{AttackIntentDisposition, ChaseMode, FightModes},
};
use oteryn_world_bundle::spawn::{BossPolicy, Table};
use std::collections::BTreeSet;
use tokio::time::Instant;

const ROW: &str = "A30.full";
const BATCH: &str = "OTERYN_E2E_A30_BATCH";
const HUNTER: usize = 0;
const BOSSES: &str = include_str!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../tools/qualification/cue_audit/a30_bosses.tsv"
));
const SINGLES: &str = include_str!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../tools/qualification/cue_audit/a30_singles.tsv"
));
/// A point that is held back is looked at again after 60 s (world_respawns.rs,
/// `UNCHANGED_BOSS_RECHECK`), and every point once a second.
const RECHECK: Duration = Duration::from_secs(66);
/// Longer intervals are not waited for: their first due time is seeded instead.
const LONGEST_WAIT_S: u64 = 120;
const SEEDED_WAIT_MS: i64 = 75_000;

pub(super) async fn run_packet(clients: &SeamClients<'_>) {
    let mut steps = Steps::new("A30");
    match std::env::var("OTERYN_E2E_ROW_PART").as_deref() {
        Ok("0") | Err(std::env::VarError::NotPresent) => {
            Box::pin(bosses(&mut steps, clients)).await;
        }
        Ok("1") => Box::pin(singles(&mut steps, clients)).await,
        other => {
            steps
                .check("part", 1, async {
                    require(false, ("OTERYN_E2E_ROW_PART expected 0 or 1, saw", other))
                })
                .await;
        }
    }
    steps.finish("a30");
}

/// One row of either table. The boss table has three more columns than the other one.
struct Case {
    name: &'static str,
    creature: String,
    shown: &'static str,
    look: &'static str,
    /// Crystal's tile; `None` when its map has no such point.
    crystal: Option<TilePos>,
    corpse: u32,
    kill: bool,
    private_reward: bool,
    source: &'static str,
}

fn tile_of(text: &str, separator: char) -> TestResult<TilePos> {
    let [x, y, floor] = text.split(separator).collect::<Vec<_>>()[..] else {
        return Err(format!("expected a tile, saw {text:?}").into());
    };
    Ok(TilePos {
        x: x.parse()?,
        y: y.parse()?,
        floor: -floor.parse::<i8>()?,
    })
}

fn cases(table: &'static str) -> TestResult<Vec<Case>> {
    let mut all = Vec::new();
    for line in table.lines().skip(1) {
        let cells = line.split('\t').collect::<Vec<_>>();
        let (fight, source) = match cells[..] {
            [_, _, _, _, _, corpse, fight, loot, source] => {
                (Some((corpse.parse()?, fight, loot)), source)
            }
            [_, _, _, _, _, _, source] => (None, source),
            _ => return Err(format!("malformed A30 row {line:?}").into()),
        };
        let (corpse, fight, loot) = fight.unwrap_or((0, "none", "none"));
        all.push(Case {
            name: cells[0],
            creature: format!("oteryn:creature.{}", cells[1]),
            shown: cells[2],
            look: cells[3],
            crystal: (cells[4] != "-")
                .then(|| tile_of(cells[4], ','))
                .transpose()?,
            corpse,
            kill: fight == "kill",
            private_reward: loot == "reward",
            source,
        });
    }
    Ok(all)
}

fn batch(all: Vec<Case>) -> TestResult<Vec<Case>> {
    let text = match std::env::var(BATCH) {
        Err(std::env::VarError::NotPresent) => "0:4".to_owned(),
        other => other?,
    };
    let (start, len) = text
        .split_once(':')
        .and_then(|(start, len)| Some((start.parse::<usize>().ok()?, len.parse::<usize>().ok()?)))
        .ok_or_else(|| format!("{BATCH} expected start:len, saw {text:?}"))?;
    let rows = all.len();
    let chosen = all.into_iter().skip(start).take(len).collect::<Vec<_>>();
    require(
        !chosen.is_empty(),
        (BATCH, "selects no row", text, "rows", rows),
    )?;
    Ok(chosen)
}

/// One boss point of the served World.
#[derive(Clone, Debug)]
struct Spot {
    creature: String,
    key: String,
    at: TilePos,
    policy: BossPolicy,
}

/// The keys are built as the node builds them (boot.rs, `boss_spawns`).
fn spots(table: &Table) -> Vec<Spot> {
    table
        .sources
        .iter()
        .flat_map(|source| {
            source
                .points
                .iter()
                .enumerate()
                .filter_map(move |(ordinal, point)| {
                    Some(Spot {
                        creature: table
                            .creatures
                            .get(usize::try_from(point.creature).ok()?)?
                            .key
                            .clone(),
                        key: format!("{}:{ordinal}", source.key),
                        at: TilePos {
                            x: point.x,
                            y: point.y,
                            floor: source.floor,
                        },
                        policy: point.boss_policy?,
                    })
                })
        })
        .collect()
}

fn apart(one: TilePos, other: TilePos) -> u32 {
    u32::from(one.x.abs_diff(other.x).max(one.y.abs_diff(other.y)))
        + 1_000 * u32::from(one.floor.abs_diff(other.floor))
}

/// The point of this case: the nearest of its creature, so a shifted point fails on its place.
fn spot_of<'a>(case: &Case, spots: &'a [Spot]) -> TestResult<&'a Spot> {
    spots
        .iter()
        .filter(|spot| spot.creature == case.creature)
        .min_by_key(|spot| case.crystal.map_or(0, |at| apart(spot.at, at)))
        .ok_or_else(|| {
            format!(
                "{}: the World has no point with a boss policy ({})",
                case.name, case.source
            )
            .into()
        })
}

/// A tile in view of the point from which a fighter reaches it. A tile without logout is taken
/// only when the room has no other.
fn stand(world: &BundleWorld, at: TilePos) -> Option<TilePos> {
    let fits = |from: TilePos, strict: bool| {
        world
            .base()
            .tile(from.x, from.y, from.floor)
            .is_some_and(|t| !t.protection_zone() && !(strict && t.no_logout()))
            && world.floors().teleport(from).is_none()
            && route_avoiding(
                world,
                from,
                |to| to != at && within(to, at, 1),
                |to| within(to, at, 12),
            )
            .is_some()
    };
    [true, false]
        .into_iter()
        .find_map(|strict| character_prep::nearby_start(world, at, |from| fits(from, strict)))
}

fn named(client: &DevClientSession, name: &str) -> Vec<WorldSpatialEntity> {
    client
        .world_entities()
        .into_iter()
        .flat_map(|view| view.iter())
        .filter(|entry| creature_sweep::creature_named(entry, name))
        .copied()
        .collect()
}

struct Store {
    db: sqlx::PgConnection,
    world: [u8; 16],
    channel: [u8; 16],
}

/// The durable clock of one point: state (1 due, 2 alive, 3 waits for a server save), due time
/// and cycle, with the database time of the read.
#[derive(Debug, Clone, Copy)]
struct Clock {
    state: i16,
    due: Option<i64>,
    cycle: i64,
    now: i64,
}

impl Store {
    async fn open(clients: &SeamClients<'_>) -> TestResult<Self> {
        Ok(Self {
            db: sqlx::PgConnection::connect(clients.url).await?,
            world: clients.world,
            channel: clients.channel,
        })
    }

    async fn now(&mut self) -> TestResult<i64> {
        Ok(
            sqlx::query_scalar("SELECT floor(extract(epoch FROM clock_timestamp())*1000)::bigint")
                .fetch_one(&mut self.db)
                .await?,
        )
    }

    async fn clock(&mut self, spot: &Spot) -> TestResult<Option<Clock>> {
        let row: Option<(i16, Option<i64>, i64, i64)> = sqlx::query_as(
            "SELECT state, due_at, cycle::bigint,
                    floor(extract(epoch FROM clock_timestamp())*1000)::bigint
             FROM game_boss_spawn_clocks
             WHERE world_id=encode($1,'hex')::uuid AND channel_id=encode($2,'hex')::uuid
               AND spawn_key=$3",
        )
        .bind(self.world.as_slice())
        .bind(self.channel.as_slice())
        .bind(&spot.key)
        .fetch_optional(&mut self.db)
        .await?;
        Ok(row.map(|(state, due, cycle, now)| Clock {
            state,
            due,
            cycle,
            now,
        }))
    }

    /// Whether the World counts this boss as alive, and at which point.
    async fn alive_at(&mut self, spot: &Spot) -> TestResult<Option<String>> {
        Ok(sqlx::query_scalar(
            "SELECT spawn_key FROM game_boss_world_spawns
             WHERE world_id=encode($1,'hex')::uuid AND boss_key=$2 AND active",
        )
        .bind(self.world.as_slice())
        .bind(&spot.creature)
        .fetch_optional(&mut self.db)
        .await?)
    }

    /// Holds that `a30_hold.sql` wrote and no case took away yet.
    async fn holds(&mut self) -> TestResult<i64> {
        Ok(sqlx::query_scalar(
            "SELECT count(*) FROM game_boss_world_spawns
             WHERE world_id=encode($1,'hex')::uuid AND active
               AND spawn_key='qualification:held'",
        )
        .bind(self.world.as_slice())
        .fetch_one(&mut self.db)
        .await?)
    }

    /// Take the hold away. The daily draw of this point is set to won; a long first wait is
    /// shortened by the clock row that the node itself would write, with an earlier due time.
    async fn release(&mut self, spot: &Spot) -> TestResult {
        let mut tx = self.db.begin().await?;
        match spot.policy {
            BossPolicy::AtReset { .. } => {
                let drawn = sqlx::query(
                    "INSERT INTO game_boss_spawn_rolls
                         (world_id,reset_epoch,spawn_key,boss_key,won,blocked)
                     SELECT r.world_id,r.reset_epoch,$2,$3,TRUE,FALSE
                     FROM game_world_reset_active r WHERE r.world_id=encode($1,'hex')::uuid
                     ON CONFLICT (world_id,reset_epoch,spawn_key)
                     DO UPDATE SET won=TRUE, blocked=FALSE",
                )
                .bind(self.world.as_slice())
                .bind(&spot.key)
                .bind(&spot.creature)
                .execute(&mut *tx)
                .await?;
                require(
                    drawn.rows_affected() == 1,
                    "the World has no server-save epoch, so no daily draw exists",
                )?;
            }
            BossPolicy::Respawn { min_s, .. } if min_s > LONGEST_WAIT_S => {
                sqlx::query(
                    "INSERT INTO game_boss_spawn_clocks
                         (world_id,channel_id,spawn_key,cycle,state,reset_epoch,due_at)
                     SELECT encode($1,'hex')::uuid,encode($2,'hex')::uuid,$3,0,1,
                            coalesce((SELECT reset_epoch FROM game_world_reset_active
                                      WHERE world_id=encode($1,'hex')::uuid),0),
                            floor(extract(epoch FROM clock_timestamp())*1000)::bigint+$4",
                )
                .bind(self.world.as_slice())
                .bind(self.channel.as_slice())
                .bind(&spot.key)
                .bind(SEEDED_WAIT_MS)
                .execute(&mut *tx)
                .await?;
            }
            BossPolicy::Respawn { .. } => {}
        }
        sqlx::query(
            "UPDATE game_boss_world_spawns SET active=FALSE
             WHERE world_id=encode($1,'hex')::uuid AND boss_key=$2",
        )
        .bind(self.world.as_slice())
        .bind(&spot.creature)
        .execute(&mut *tx)
        .await?;
        tx.commit().await?;
        Ok(())
    }
}

/// Everything that is wrong with one case, so that one round shows all of it.
#[derive(Default)]
struct Wrong(Vec<String>);

impl Wrong {
    fn unless(&mut self, right: bool, what: impl FnOnce() -> String) {
        if !right {
            self.0.push(what());
        }
    }

    fn note(&mut self, step: &str, result: TestResult) {
        if let Err(error) = result {
            self.0.push(format!("{step}: {error}"));
        }
    }

    fn finish(self, case: &Case) -> TestResult {
        if self.0.is_empty() {
            return Ok(());
        }
        Err(format!("{} ({}): {}", case.name, case.source, self.0.join("; ")).into())
    }
}

struct Setup<'a> {
    world: &'static BundleWorld,
    spawns: Table,
    accounts: Vec<String>,
    characters: Vec<[u8; 16]>,
    scope: &'a SeamClients<'a>,
}

impl<'a> Setup<'a> {
    fn clients(&'a self) -> SeamClients<'a> {
        SeamClients {
            accounts: &self.accounts,
            characters: &self.characters,
            ..*self.scope
        }
    }
}

async fn setup<'a>(steps: &mut Steps, scope: &'a SeamClients<'a>) -> Option<Setup<'a>> {
    let (accounts, characters) = steps
        .check(
            "players",
            60,
            character_prep::dedicated_slots(scope, &[(HUNTER, "NODE_BOOT_P01_ACCOUNT")]),
        )
        .await?;
    let (world, spawns) = steps
        .check("world", 100, async {
            let bytes = std::fs::read(required("NODE_BOOT_WORLD_BUNDLE")?)?;
            Ok((
                full_e2ef7::qualification_world(scope)?,
                served_walk(&bytes)?.spawns,
            ))
        })
        .await?;
    let ready = Setup {
        world,
        spawns,
        accounts,
        characters,
        scope,
    };
    steps
        .check("hunter", 240, async {
            let clients = ready.clients();
            let mut hunter = creature_sweep::prepare_hunter(&clients, HUNTER).await?;
            harness_support::seed_logout(&mut hunter).await
        })
        .await?;
    Some(ready)
}

async fn admit(
    clients: &SeamClients<'_>,
    world: &BundleWorld,
    at: TilePos,
    purpose: &str,
) -> TestResult<DevClientSession> {
    let from = stand(world, at).ok_or_else(|| format!("no tile in view of {at:?}"))?;
    character_prep::place_released_character(clients, HUNTER, "A30", from, purpose).await?;
    connect_character(clients, 0x30, HUNTER).await
}

/// Take what is left out of the world, so that the character is released, and log out.
async fn leave(client: &mut DevClientSession) -> TestResult {
    client.session_mut().attack_target(None).await?;
    creature_sweep::clear_creatures(client).await?;
    full_row_p05::logout_after_combat(client).await
}

async fn bosses(steps: &mut Steps, scope: &SeamClients<'_>) {
    let Some(all) = steps.check("boss-table", 5, async { cases(BOSSES) }).await else {
        return;
    };
    let names = all.iter().map(|case| case.name).collect::<Vec<_>>();
    let creatures = all
        .iter()
        .map(|case| case.creature.clone())
        .collect::<Vec<_>>();
    let Some(chosen) = steps.check("boss-batch", 5, async { batch(all) }).await else {
        return;
    };
    let wanted = chosen.iter().map(|case| case.name).collect::<Vec<_>>();
    let Some(ready) = setup(steps, scope).await else {
        steps.blocked(&wanted, "setup");
        return;
    };
    let points = spots(&ready.spawns);
    steps
        .check("boss-points", 5, async {
            // A boss point that the table does not know would stay untested without a word.
            let strange = points
                .iter()
                .filter(|spot| !creatures.contains(&spot.creature))
                .collect::<Vec<_>>();
            require(
                strange.is_empty() && points.len() == names.len(),
                (
                    "expected boss points",
                    names.len(),
                    "saw",
                    points.len(),
                    "without a row",
                    strange,
                ),
            )
        })
        .await;
    character_prep::declare_seeded(
        ROW,
        "a30_hold.sql, one won daily draw per daily boss, a first due time in 75 s for intervals over 120 s",
        "the boss must be absent first; the node alone spawns it after the hold is taken away",
    );
    let Some(mut store) = steps
        .check("boss-hold", 10, async {
            let mut store = Store::open(scope).await?;
            require(
                store.holds().await? > 0,
                "a30_hold.sql did not run before the assignment of the Channel",
            )?;
            Ok(store)
        })
        .await
    else {
        steps.blocked(&wanted, "a30_hold.sql-before-ops-assignment-assign");
        return;
    };
    let clients = ready.clients();
    for case in &chosen {
        steps
            .check(case.name, 720, async {
                let spot = spot_of(case, &points)?;
                let mut client = admit(&clients, ready.world, spot.at, case.name).await?;
                let mut wrong = Wrong::default();
                let played = Box::pin(appear(
                    &clients,
                    &ready,
                    case,
                    spot,
                    &mut store,
                    &mut client,
                    &mut wrong,
                ))
                .await;
                wrong.note("stopped", played);
                wrong.note("leave", leave(&mut client).await);
                wrong.finish(case)
            })
            .await;
    }
    steps
        .check("release-holds", 10, async {
            // The rest of the run gets its ordinary bosses back.
            sqlx::query(
                "UPDATE game_boss_world_spawns SET active=FALSE
                 WHERE world_id=encode($1,'hex')::uuid AND spawn_key='qualification:held'",
            )
            .bind(store.world.as_slice())
            .execute(&mut store.db)
            .await?;
            Ok(())
        })
        .await;
}

/// The first sight of the boss: the entity as it entered the view, and the database time.
struct Arrival {
    entity: WorldSpatialEntity,
    at_ms: i64,
    due: Option<i64>,
}

/// Watch the point until the boss enters the view. Events that wait already count.
async fn arrival(
    client: &mut DevClientSession,
    store: &mut Store,
    case: &Case,
    spot: &Spot,
    limit: Duration,
) -> TestResult<Arrival> {
    let deadline = Instant::now() + limit;
    let mut due = None;
    let mut first_read = None;
    let mut read_at = Instant::now();
    loop {
        client.service_liveness(Duration::from_millis(100)).await?;
        for event in client.take_events() {
            if let SessionEvent::WorldSpatialEntities(delta) = event
                && let Some(entity) = delta
                    .value
                    .enter
                    .iter()
                    .find(|entry| creature_sweep::creature_named(entry, case.shown))
            {
                return Ok(Arrival {
                    entity: *entity,
                    at_ms: store.now().await?,
                    due,
                });
            }
        }
        if Instant::now() >= read_at {
            read_at = Instant::now() + Duration::from_secs(1);
            if let Some(clock) = store.clock(spot).await? {
                due = clock.due.or(due);
                if first_read.is_none() {
                    first_read = Some(clock);
                }
            }
        }
        if Instant::now() >= deadline {
            return Err(format!(
                "expected {} at {:?} within {limit:?}, never seen; first clock {first_read:?}, last {:?}, alive at {:?}",
                case.shown,
                spot.at,
                store.clock(spot).await?,
                store.alive_at(spot).await?
            )
            .into());
        }
    }
}

fn interval(policy: BossPolicy) -> Option<(u64, u64)> {
    match policy {
        BossPolicy::Respawn { min_s, max_s } => Some((min_s, max_s)),
        BossPolicy::AtReset { .. } => None,
    }
}

async fn appear(
    clients: &SeamClients<'_>,
    ready: &Setup<'_>,
    case: &Case,
    spot: &Spot,
    store: &mut Store,
    client: &mut DevClientSession,
    wrong: &mut Wrong,
) -> TestResult {
    evidence(&format!(
        "A30_CASE boss={} point={} tile={:?} policy={:?}",
        case.name, spot.key, spot.at, spot.policy
    ));
    wrong.unless(case.crystal.is_some(), || {
        "BLOCKED place: Crystal has no map point for this boss".to_owned()
    });
    // Absent before its time.
    client.service_liveness(Duration::from_secs(3)).await?;
    let early = named(client, case.shown);
    let clock = store.clock(spot).await?;
    let elsewhere = store.alive_at(spot).await?;
    require(
        early.is_empty()
            && clock.is_none()
            && elsewhere.as_ref().is_some_and(|key| *key != spot.key),
        (
            "before its time expected no boss, no clock and the hold",
            &early,
            clock,
            elsewhere,
        ),
    )?;

    client.take_events();
    let released = store.now().await?;
    store.release(spot).await?;
    let wait = match interval(spot.policy) {
        Some((_, max)) if max <= LONGEST_WAIT_S => RECHECK + Duration::from_secs(max + 10),
        Some(_) => Duration::from_secs(95),
        None => RECHECK + Duration::from_secs(10),
    };
    let first = arrival(client, store, case, spot, wait).await?;
    if let Some((min, max)) = interval(spot.policy) {
        wrong.unless(
            first
                .due
                .is_some_and(|due| (due - 1..=due + 5_000).contains(&first.at_ms)),
            || {
                format!(
                    "time: expected within 5 s after the due time {:?}, seen at {}",
                    first.due, first.at_ms
                )
            },
        );
        if max <= LONGEST_WAIT_S {
            // The node's own first clock: some moment of the recheck window plus the interval.
            let earliest = released + i64::try_from(min)? * 1_000;
            let latest = released + 66_000 + i64::try_from(max)? * 1_000;
            wrong.unless(
                first
                    .due
                    .is_some_and(|due| (earliest..=latest).contains(&due)),
                || {
                    format!(
                        "interval: expected a due time {earliest}..={latest}, saw {:?}",
                        first.due
                    )
                },
            );
        }
    }
    check_arrival(client, store, case, spot, &first, wrong).await?;
    Box::pin(fight(
        clients,
        ready.world,
        case,
        spot,
        store,
        client,
        (first.entity.entity, wrong),
    ))
    .await
}

/// Right tile and floor, once, right name, LOOK text and durable owner.
async fn check_arrival(
    client: &mut DevClientSession,
    store: &mut Store,
    case: &Case,
    spot: &Spot,
    first: &Arrival,
    wrong: &mut Wrong,
) -> TestResult {
    let expected = case.crystal.unwrap_or(spot.at);
    let seen = tile(first.entity.position)?;
    wrong.unless(seen == expected, || {
        format!("place: expected {expected:?}, appeared at {seen:?}")
    });
    let shown = first
        .entity
        .display_name
        .as_ref()
        .and_then(|name| name.as_str().ok())
        .unwrap_or_default();
    wrong.unless(shown == case.shown, || {
        format!("name: expected {:?}, saw {shown:?}", case.shown)
    });
    wrong.note(
        "look",
        look_sweep::creature(client, first.entity.entity, case.look).await,
    );
    client.service_liveness(Duration::from_secs(2)).await?;
    let all = named(client, case.shown);
    wrong.unless(all.len() == 1, || {
        format!("count: expected one {}, saw {all:?}", case.shown)
    });
    let clock = store.clock(spot).await?;
    let alive = store.alive_at(spot).await?;
    wrong.unless(
        clock.is_some_and(|clock| clock.state == 2) && alive.as_deref() == Some(spot.key.as_str()),
        || {
            format!(
                "state: expected alive at {}, saw {clock:?} {alive:?}",
                spot.key
            )
        },
    );
    Ok(())
}

fn health(entry: &WorldSpatialEntity) -> Option<u8> {
    match entry.detail {
        EntityDetail::Actor { health_percent, .. }
        | EntityDetail::ActorWithIcons { health_percent, .. } => Some(health_percent),
        _ => None,
    }
}

fn corpses(client: &DevClientSession) -> Vec<WorldSpatialEntity> {
    client
        .world_entities()
        .into_iter()
        .flat_map(|view| view.iter())
        .filter(|entry| entry.kind == EntityKind::Corpse)
        .copied()
        .collect()
}

/// Attack in chase mode until the boss is dead, or only until it is hurt.
/// Returns its last tile when it left the view.
async fn strike(
    client: &mut DevClientSession,
    target: EntityRef,
    to_death: bool,
) -> TestResult<Option<TilePos>> {
    let modes = FightModes {
        chase: ChaseMode::Chase,
        ..FightModes::DEFAULT
    };
    let reply = client.session_mut().set_fight_modes(&modes).await?;
    require(reply.disposition == AttackIntentDisposition::Ok, reply)?;
    let view = client.world_entities().ok_or("no entity view")?;
    let before = *view
        .get(&target)
        .ok_or("the boss left the view before the attack")?;
    let mut last = before;
    let attack = client.session_mut().attack_target(Some(&target)).await?;
    require(
        attack.disposition == AttackIntentDisposition::Ok,
        ("attack refused", attack),
    )?;
    let healing = client_spell_journey::spell_index(native_spell_book()?, "exura ico")?;
    let limit = Duration::from_secs(if to_death { 180 } else { 45 });
    let deadline = Instant::now() + limit;
    verdict::Harness::global().bounded_wait(deadline, "a30-boss-fight");
    let mut heal_at = Instant::now();
    loop {
        if Instant::now() >= heal_at
            && client
                .actor_vitals()
                .is_some_and(|own| own.health > 0 && own.health * 10 < own.max_health * 7)
        {
            heal_at = Instant::now() + Duration::from_millis(1_100);
            client.cast_spell(healing, SpellTarget::None, false).await?;
        }
        client.service_liveness(Duration::from_millis(50)).await?;
        client.take_events();
        let current = client
            .world_entities()
            .and_then(|view| view.get(&target))
            .copied();
        match current {
            None => return Ok(Some(tile(last.position)?)),
            Some(now) => last = now,
        }
        if !to_death && health(&last) < health(&before) {
            return Ok(None);
        }
        if Instant::now() >= deadline {
            return Err(format!(
                "expected the boss {}, health {:?} -> {:?} after {limit:?}, own {:?}",
                if to_death { "dead" } else { "hurt" },
                health(&before),
                health(&last),
                client.actor_vitals()
            )
            .into());
        }
    }
}

async fn fight(
    clients: &SeamClients<'_>,
    world: &BundleWorld,
    case: &Case,
    spot: &Spot,
    store: &mut Store,
    client: &mut DevClientSession,
    (target, wrong): (EntityRef, &mut Wrong),
) -> TestResult {
    if !case.kill {
        let fell = strike(client, target, false).await?;
        return require(
            fell.is_none(),
            ("the boss left the view while it was attacked", fell),
        );
    }
    let before = store
        .clock(spot)
        .await?
        .ok_or("no clock of the living boss")?;
    let old = corpses(client)
        .iter()
        .map(|entry| entry.entity)
        .collect::<BTreeSet<_>>();
    let prior = full_row_w03::open(client).await?;
    let fell = strike(client, target, true).await?.ok_or("no death tile")?;
    let death = committed_hunt_death(
        client,
        clients,
        Some(clients.characters[HUNTER]),
        &case.creature,
        target,
        Instant::now() + Duration::from_secs(20),
    )
    .await?;
    client.session_mut().attack_target(None).await?;

    wrong.note("corpse", corpse(client, case, fell, &old).await);
    if case.private_reward {
        // monster.flags.rewardBoss: the loot waits in the reward chest of each participant.
        wrong.note("reward", reward(client, case, prior.now).await);
    }
    let alive = store.alive_at(spot).await?;
    let after = store.clock(spot).await?.ok_or("no clock after the death")?;
    wrong.unless(alive.is_none() && after.cycle == before.cycle + 1, || {
        format!("after the kill expected no living boss and the next cycle, saw {alive:?} {before:?} {after:?}")
    });
    let Some((min, max)) = interval(spot.policy) else {
        // A daily boss waits for the next server save.
        wrong.unless(after.state == 3 && after.due.is_none(), || {
            format!("next: expected to wait for the next server save, saw {after:?}")
        });
        client.service_liveness(Duration::from_secs(5)).await?;
        let left = named(client, case.shown);
        wrong.unless(left.is_empty(), || {
            format!("gone: expected none, saw {left:?}")
        });
        return Ok(());
    };
    let earliest = death.committed_at_ms + i64::try_from(min)? * 1_000 - 2_000;
    let latest = death.committed_at_ms + i64::try_from(max)? * 1_000 + 2_000;
    wrong.unless(
        after.state == 1
            && after
                .due
                .is_some_and(|due| (earliest..=latest).contains(&due)),
        || format!("next: expected a due time {earliest}..={latest}, saw {after:?}"),
    );
    if max > LONGEST_WAIT_S {
        return Ok(());
    }
    // The second appearance, without any help from the test.
    clear_point(client, world, spot.at).await?;
    let left = named(client, case.shown);
    wrong.unless(left.is_empty(), || {
        format!("gone: expected none, saw {left:?}")
    });
    let again = arrival(client, store, case, spot, Duration::from_secs(max + 15)).await?;
    let back = tile(again.entity.position)?;
    let expected = case.crystal.unwrap_or(spot.at);
    wrong.unless(
        back == expected
            && after
                .due
                .is_some_and(|due| (due - 1..=due + 5_000).contains(&again.at_ms)),
        || {
            format!(
                "second time: expected {expected:?} at {:?}, saw {back:?} at {}",
                after.due, again.at_ms
            )
        },
    );
    Ok(())
}

/// A body on the point delays the next appearance.
async fn clear_point(
    client: &mut DevClientSession,
    world: &BundleWorld,
    at: TilePos,
) -> TestResult {
    let here = tile(client.world_spatial().actor_position)?;
    if here != at {
        return Ok(());
    }
    let blocked = visible_blocking_tiles(client);
    let path = route_avoiding(
        world,
        here,
        |to| to != at && within(to, at, 2),
        |to| !blocked.contains(&to),
    )
    .ok_or("no way off the boss point")?;
    walk(client, world, &path).await
}

async fn corpse(
    client: &mut DevClientSession,
    case: &Case,
    fell: TilePos,
    old: &BTreeSet<EntityRef>,
) -> TestResult {
    let body = character_prep::await_state(client, "the corpse of the boss", |client, _| {
        corpses(client).into_iter().find(|entry| {
            !old.contains(&entry.entity) && tile(entry.position).is_ok_and(|at| at == fell)
        })
    })
    .await?;
    let shown = match body.detail {
        EntityDetail::ObjectWithAppearance { appearance_id, .. } => u32::from(appearance_id.get()),
        other => return Err(format!("corpse without an appearance: {other:?}").into()),
    };
    require(
        shown == case.corpse,
        ("expected corpse item", case.corpse, "saw", shown),
    )?;
    let handle = full_row_p05::corpse_handle(body.detail).ok_or("corpse without a handle")?;
    let here = tile(client.world_spatial().actor_position)?;
    require(
        within(here, fell, 1),
        ("the fighter stands away from the corpse", here, fell),
    )?;
    let used = client.use_item(handle).await?;
    require(used.status == CommandStatus::Accepted, &used)?;
    let inside = character_prep::await_state(client, "the open corpse", |client, _| {
        client
            .open_container()
            .filter(|view| view.container_handle == Some(handle))
            .map(|view| view.entries.len())
    })
    .await?;
    evidence(&format!(
        "A30_LOOT boss={} corpse_entries={inside}",
        case.name
    ));
    Ok(())
}

async fn reward(client: &mut DevClientSession, case: &Case, since: u64) -> TestResult {
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        let chest = full_row_w03::open(client).await?;
        if chest
            .entries
            .iter()
            .any(|group| group.boss_key == case.creature && group.minted_at_unix_ms >= since)
        {
            return Ok(());
        }
        if Instant::now() >= deadline {
            return Err(format!(
                "expected a reward of {} in the chest, saw {:?}",
                case.creature, chest.entries
            )
            .into());
        }
        client.service_liveness(Duration::from_millis(250)).await?;
    }
}

async fn singles(steps: &mut Steps, scope: &SeamClients<'_>) {
    let Some(chosen) = steps
        .check("single-table", 5, async { batch(cases(SINGLES)?) })
        .await
    else {
        return;
    };
    let names = chosen.iter().map(|case| case.name).collect::<Vec<_>>();
    let Some(ready) = setup(steps, scope).await else {
        steps.blocked(&names, "setup");
        return;
    };
    let clients = ready.clients();
    for case in &chosen {
        steps
            .check(case.name, 200, async {
                // The case name ends with the point of the content.
                let (_, point) = case.name.split_once(':').ok_or("case without a point")?;
                let content = tile_of(point, ':')?;
                let mut client = admit(&clients, ready.world, content, case.name).await?;
                let mut wrong = Wrong::default();
                let seen = present(&mut client, case, content, &mut wrong).await;
                wrong.note("present", seen);
                wrong.note("leave", leave(&mut client).await);
                wrong.finish(case)
            })
            .await;
    }
}

/// The creature stands at its point when the first player comes. It may take a step or two
/// before the first view arrives, never more.
async fn present(
    client: &mut DevClientSession,
    case: &Case,
    content: TilePos,
    wrong: &mut Wrong,
) -> TestResult {
    wrong.unless(case.crystal.is_some(), || {
        "BLOCKED place: Crystal has no map point for this creature".to_owned()
    });
    let at = case.crystal.unwrap_or(content);
    let found = character_prep::await_state(client, case.shown, |client, _| {
        named(client, case.shown)
            .into_iter()
            .min_by_key(|entry| tile(entry.position).map_or(u32::MAX, |seen| apart(seen, at)))
    })
    .await?;
    let seen = tile(found.position)?;
    wrong.unless(within(seen, at, 2), || {
        format!("place: expected {at:?}, nearest stands at {seen:?}")
    });
    look_sweep::creature(client, found.entity, case.look).await
}
