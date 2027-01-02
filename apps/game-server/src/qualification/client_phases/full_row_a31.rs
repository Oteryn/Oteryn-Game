//! A31, first part: every active raid, one at a time, in real time.
//!
//! The test writes only what a start by the scheduler writes: one RUNNING firing and its Channel
//! target. The node then finds it and does everything else itself: texts, waves, end, removal.
//! Texts, times, amounts and areas come from `a31_raids.tsv`, which is built from Crystal's raid
//! XML (each row names file:line) with Crystal's rule that two events are never closer than 1 s.
//! Raids without a Crystal XML file (13) are checked against the authored record.
//!
//! OTERYN_E2E_ROW_PART=0 (default) plays the raids, 1 the boss rooms (`full_row_a31_rooms.rs`).
//! OTERYN_E2E_A31_BATCH=start:len selects cases, default 0:2. Raids run in catalogue order.
use super::*;
use crate::content::ProductionKey;
use full_row_a17::{Steps, require};
use oteryn_dev_client::{DevClientSession, EntityRef, SessionEvent};
use oteryn_gameplay_encounter_rules::raid::{
    CatalogueEnd, CatalogueRaid, CatalogueSchedule, RaidCatalogue, RaidDefeatGate,
};
use oteryn_protocol_oteryn::zones_nologout::ServerMessage;
use std::collections::BTreeSet;
use tokio::time::Instant;

const ROW: &str = "A31.full";
const BATCH: &str = "OTERYN_E2E_A31_BATCH";
const HUNTER: usize = 0;
const OBSERVER: usize = 1;
const TABLE: &str = include_str!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../tools/qualification/cue_audit/a31_raids.tsv"
));
/// The node looks for new firings once a second and then drives them every 0.5 s at the latest.
const LATE_MS: i64 = 4_000;
const EARLY_MS: i64 = 300;
/// Feroxa's 75 minutes do not fit into one job.
const LONGEST_MS: i64 = 2_700_000;
const LONGEST_DESPAWN_MS: i64 = 900_000;
/// Places that are visited after the last wave, for waves outside the first view.
const VISITS: usize = 6;
/// Stronger creatures outlast one hunt of 40 s; their death is the boss sweep's subject.
const WEAK_EXPERIENCE: u64 = 1_500;

pub(super) async fn run_packet(clients: &SeamClients<'_>) {
    let mut steps = Steps::new("A31");
    match std::env::var("OTERYN_E2E_ROW_PART").as_deref() {
        Ok("0") | Err(std::env::VarError::NotPresent) => {
            Box::pin(raids(&mut steps, clients)).await;
        }
        Ok("1") => Box::pin(full_row_a31_rooms::run(&mut steps, clients)).await,
        other => {
            steps
                .check("part", 1, async {
                    require(false, ("OTERYN_E2E_ROW_PART expected 0 or 1, saw", other))
                })
                .await;
        }
    }
    steps.finish("a31");
}

/// `start:len` of this row's batch variable over `all`.
pub(super) fn batch<T>(all: Vec<T>, default: &str) -> TestResult<Vec<T>> {
    let text = match std::env::var(BATCH) {
        Err(std::env::VarError::NotPresent) => default.to_owned(),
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

#[derive(Clone, Copy, Debug)]
struct Area {
    from: TilePos,
    to: TilePos,
}

impl Area {
    fn parse(text: &str) -> TestResult<Self> {
        let [x1, y1, x2, y2, floor] = text.split(',').collect::<Vec<_>>()[..] else {
            return Err(format!("expected an area, saw {text:?}").into());
        };
        let floor = -floor.parse::<i8>()?;
        Ok(Self {
            from: TilePos {
                x: x1.parse()?,
                y: y1.parse()?,
                floor,
            },
            to: TilePos {
                x: x2.parse()?,
                y: y2.parse()?,
                floor,
            },
        })
    }

    fn holds(self, at: TilePos, margin: u16) -> bool {
        at.floor == self.from.floor
            && at.x.saturating_add(margin) >= self.from.x
            && at.y.saturating_add(margin) >= self.from.y
            && at.x <= self.to.x.saturating_add(margin)
            && at.y <= self.to.y.saturating_add(margin)
    }

    fn single(self) -> bool {
        self.from == self.to
    }

    /// Crystal puts a single creature beside an occupied tile (`placeCreature`, forced), so one
    /// step is right for it; an area never spills over.
    fn placed(self, at: TilePos) -> bool {
        self.holds(at, u16::from(self.single()))
    }

    /// The middle and the middles of both halves along x.
    fn looks(self) -> Vec<TilePos> {
        let (wide, high) = (self.to.x - self.from.x, self.to.y - self.from.y);
        let at = |part: u16| TilePos {
            x: self.from.x + wide / 4 * part + (wide % 4) * part / 4,
            y: self.from.y + high / 2,
            floor: self.from.floor,
        };
        if wide < 16 {
            vec![at(2)]
        } else {
            vec![at(2), at(1), at(3)]
        }
    }
}

enum What {
    Say {
        warning: bool,
    },
    Spawn {
        key: String,
        min: i64,
        max: i64,
        areas: Vec<Area>,
    },
}

/// One event of Crystal's raid.
struct Event {
    variant: usize,
    at_ms: i64,
    text: &'static str,
    what: What,
    source: &'static str,
}

struct Case {
    key: &'static str,
    events: Vec<Event>,
}

fn cases() -> TestResult<Vec<Case>> {
    let mut all: Vec<Case> = Vec::new();
    for line in TABLE.lines().skip(1) {
        let [
            raid,
            variant,
            at,
            what,
            text,
            creature,
            min,
            max,
            areas,
            source,
        ] = line.split('\t').collect::<Vec<_>>()[..]
        else {
            return Err(format!("malformed A31 row {line:?}").into());
        };
        let what = match what {
            "warning" | "advance" => What::Say {
                warning: what == "warning",
            },
            "spawn" => What::Spawn {
                key: format!("oteryn:creature.{creature}"),
                min: min.parse()?,
                max: max.parse()?,
                areas: areas
                    .split(';')
                    .map(Area::parse)
                    .collect::<TestResult<_>>()?,
            },
            _ => return Err(format!("malformed A31 row {line:?}").into()),
        };
        let event = Event {
            variant: variant.parse()?,
            at_ms: at.parse()?,
            text,
            what,
            source,
        };
        match all.last_mut().filter(|case| case.key == raid) {
            Some(case) => case.events.push(event),
            None => all.push(Case {
                key: raid,
                events: vec![event],
            }),
        }
    }
    Ok(all)
}

/// What the players got, in milliseconds after the start.
#[derive(Default)]
struct Watched {
    /// Per player: time, whether it is a warning, text.
    said: [Vec<(i64, bool, String)>; 2],
    /// Time, name, tile and entity of every creature that came into the hunter's view.
    met: Vec<(i64, String, TilePos, EntityRef)>,
}

struct Firing {
    id: [u8; 16],
    fired_at_ms: i64,
    started: Instant,
}

impl Firing {
    fn elapsed(&self) -> i64 {
        i64::try_from(self.started.elapsed().as_millis()).unwrap_or(i64::MAX)
    }
}

/// One wave entry as the node stored it.
#[derive(Debug, sqlx::FromRow)]
struct Stored {
    creature_key: String,
    asked: i64,
    placed: i64,
    dead: i64,
    committed_at_ms: Option<i64>,
}

struct Store {
    db: sqlx::PgConnection,
    world: [u8; 16],
    channel: [u8; 16],
}

impl Store {
    async fn now(&mut self) -> TestResult<i64> {
        Ok(
            sqlx::query_scalar("SELECT floor(extract(epoch FROM clock_timestamp())*1000)::bigint")
                .fetch_one(&mut self.db)
                .await?,
        )
    }

    /// The rows that the scheduler writes for a start (raid_schedule/storage.rs, `write_transition`
    /// and raid_schedule/operator_trigger.rs, `apply`), under the same two locks.
    async fn fire(
        &mut self,
        raid: &CatalogueRaid,
        id: [u8; 16],
        digest: [u8; 32],
        last_ms: i64,
    ) -> TestResult<i64> {
        let kind: i16 = match (&raid.schedule, &raid.defeat_gate) {
            (CatalogueSchedule::Lua { .. }, _) => 2,
            (CatalogueSchedule::LegacyXml { .. }, Some(RaidDefeatGate::BeforeFirstDefeat)) => 3,
            (CatalogueSchedule::LegacyXml { .. }, _) => 1,
            _ => 3,
        };
        let mut tx = self.db.begin().await?;
        sqlx::query("SELECT pg_advisory_xact_lock(hashtextextended('oteryn:raid-world:' || encode($1,'hex'),0))")
            .bind(self.world.as_slice())
            .execute(&mut *tx)
            .await?;
        sqlx::query("SELECT pg_advisory_xact_lock(hashtextextended('oteryn:raid:' || encode($1,'hex') || ':' || $2,0))")
            .bind(self.world.as_slice())
            .bind(&raid.key)
            .execute(&mut *tx)
            .await?;
        let now: i64 =
            sqlx::query_scalar("SELECT floor(extract(epoch FROM clock_timestamp())*1000)::bigint")
                .fetch_one(&mut *tx)
                .await?;
        sqlx::query(
            "INSERT INTO game_world_raid_schedules
                 (world_id,raid_key,revision,reset_epoch,check_ordinal,next_firing_ordinal,
                  next_check_at_ms,last_fired_at_ms,last_fixed_slot_ms,retired)
             SELECT r.world_id,$2,1,r.reset_epoch,0,1,$3+60000,NULL,NULL,FALSE
             FROM game_world_reset_active r WHERE r.world_id=encode($1,'hex')::uuid
             ON CONFLICT DO NOTHING",
        )
        .bind(self.world.as_slice())
        .bind(&raid.key)
        .bind(now)
        .execute(&mut *tx)
        .await?;
        sqlx::query(
            "INSERT INTO game_world_raid_schedule_sources(world_id,raid_key,source_kind)
             VALUES(encode($1,'hex')::uuid,$2,$3) ON CONFLICT DO NOTHING",
        )
        .bind(self.world.as_slice())
        .bind(&raid.key)
        .bind(kind)
        .execute(&mut *tx)
        .await?;
        let running: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM game_world_raid_firings
             WHERE world_id=encode($1,'hex')::uuid AND raid_key=$2 AND state=1",
        )
        .bind(self.world.as_slice())
        .bind(&raid.key)
        .fetch_one(&mut *tx)
        .await?;
        require(running == 0, "BLOCKED: this raid already runs by itself")?;
        // The next natural check moves away, so that the raid does not start twice.
        let ordinal: String = sqlx::query_scalar(
            "UPDATE game_world_raid_schedules s
             SET revision=s.revision+1, next_firing_ordinal=s.next_firing_ordinal+1,
                 reset_epoch=r.reset_epoch, last_fired_at_ms=$3,
                 next_check_at_ms=greatest(s.next_check_at_ms,$3+43200000)
             FROM game_world_reset_active r
             WHERE r.world_id=s.world_id AND s.world_id=encode($1,'hex')::uuid AND s.raid_key=$2
             RETURNING (s.next_firing_ordinal-1)::text",
        )
        .bind(self.world.as_slice())
        .bind(&raid.key)
        .bind(now)
        .fetch_one(&mut *tx)
        .await?;
        sqlx::query(
            "INSERT INTO game_world_raid_firings
                 (world_id,raid_key,ordinal,firing_id,reset_epoch,fired_at_ms,deadline_ms,
                  bundle_digest,state,public_daily_policy,public_fixed_slot_ms)
             SELECT r.world_id,$2,$3::text::numeric,encode($4,'hex')::uuid,r.reset_epoch,$5,$6,
                    $7,1,1,NULL
             FROM game_world_reset_active r WHERE r.world_id=encode($1,'hex')::uuid",
        )
        .bind(self.world.as_slice())
        .bind(&raid.key)
        .bind(&ordinal)
        .bind(id.as_slice())
        .bind(now)
        .bind(now + last_ms)
        .bind(digest.as_slice())
        .execute(&mut *tx)
        .await?;
        let targets = sqlx::query(
            "INSERT INTO game_world_raid_targets(firing_id,channel_id,owner_generation)
             SELECT encode($1,'hex')::uuid,a.channel_id,a.ownership_generation
             FROM game_runtime_scope_assignments a
             WHERE a.world_id=encode($2,'hex')::uuid AND a.channel_id=encode($3,'hex')::uuid
               AND a.scope_kind=1 AND a.state=1",
        )
        .bind(id.as_slice())
        .bind(self.world.as_slice())
        .bind(self.channel.as_slice())
        .execute(&mut *tx)
        .await?
        .rows_affected();
        require(targets == 1, ("raid targets", targets))?;
        tx.commit().await?;
        Ok(now)
    }

    async fn state(&mut self, id: [u8; 16]) -> TestResult<(i16, Option<i16>)> {
        Ok(sqlx::query_as(
            "SELECT f.state, r.state FROM game_world_raid_firings f
             LEFT JOIN game_world_raid_channel_runs r
               ON r.firing_id=f.firing_id AND r.channel_id=encode($2,'hex')::uuid
             WHERE f.firing_id=encode($1,'hex')::uuid",
        )
        .bind(id.as_slice())
        .bind(self.channel.as_slice())
        .fetch_one(&mut self.db)
        .await?)
    }

    async fn waves(&mut self, id: [u8; 16]) -> TestResult<Vec<Stored>> {
        Ok(sqlx::query_as(
            "SELECT c.creature_key, count(*) AS asked,
                    count(*) FILTER (WHERE p.placed) AS placed,
                    count(*) FILTER (WHERE c.state=2) AS dead,
                    min(s.committed_at_ms) AS committed_at_ms
             FROM game_world_raid_creatures c
             LEFT JOIN game_world_raid_creature_placements p
               USING (firing_id,channel_id,wave,entry,creature_index)
             LEFT JOIN game_world_raid_effects e
               ON e.firing_id=c.firing_id AND e.channel_id=c.channel_id
              AND e.action_kind=2 AND e.wave=c.wave
             LEFT JOIN game_world_raid_step_receipts s
               ON s.firing_id=e.firing_id AND s.channel_id=e.channel_id
              AND s.step_ordinal=e.step_ordinal
             WHERE c.firing_id=encode($1,'hex')::uuid AND c.channel_id=encode($2,'hex')::uuid
             GROUP BY c.wave,c.entry,c.creature_key
             ORDER BY min(s.committed_at_ms),c.wave,c.entry",
        )
        .bind(id.as_slice())
        .bind(self.channel.as_slice())
        .fetch_all(&mut self.db)
        .await?)
    }

    async fn dead(&mut self, id: [u8; 16]) -> TestResult<(i64, i64)> {
        let waves = self.waves(id).await?;
        Ok((
            waves.iter().map(|wave| wave.dead).sum(),
            waves.iter().map(|wave| wave.asked).sum(),
        ))
    }
}

/// An enterable tile outside houses from which `at` is in view, the nearest first.
fn lookout(world: &BundleWorld, at: TilePos) -> Option<TilePos> {
    (-7_i16..=7)
        .flat_map(|dx| (-5_i16..=5).map(move |dy| (dx, dy)))
        .filter(|&offset| offset != (0, 0))
        .filter_map(|(dx, dy)| {
            Some(TilePos {
                x: at.x.checked_add_signed(dx)?,
                y: at.y.checked_add_signed(dy)?,
                floor: at.floor,
            })
        })
        .filter(|&from| {
            world.enterable(from)
                && world.facts().house_id(from).is_none()
                && world.floors().teleport(from).is_none()
        })
        .min_by_key(|from| from.x.abs_diff(at.x).max(from.y.abs_diff(at.y)))
}

struct Setup<'a> {
    world: &'static BundleWorld,
    catalogue: RaidCatalogue,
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
    character_prep::declare_seeded(
        ROW,
        "raid-start,strong-knight,watcher-position",
        "the scheduler's random start is replaced by the rows it writes; season, world change and \
         defeat conditions of the start are not under test",
    );
    let (accounts, characters) = steps
        .check(
            "players",
            60,
            character_prep::dedicated_slots(
                scope,
                &[
                    (HUNTER, "NODE_BOOT_P01_ACCOUNT"),
                    (OBSERVER, "NODE_BOOT_P02_ACCOUNT"),
                ],
            ),
        )
        .await?;
    let (world, catalogue) = steps
        .check("world", 100, async {
            let catalogue = RaidCatalogue::embedded()
                .map_err(|error| format!("raid catalogue refused: {error:?}"))?;
            Ok((full_e2ef7::qualification_world(scope)?, catalogue))
        })
        .await?;
    let ready = Setup {
        world,
        catalogue,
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

async fn raids(steps: &mut Steps, scope: &SeamClients<'_>) {
    let Some(all) = steps
        .check("raid-table", 5, async {
            let all = cases()?;
            let catalogue = RaidCatalogue::embedded()
                .map_err(|error| format!("raid catalogue refused: {error:?}"))?;
            let active = catalogue
                .active()
                .map(|raid| raid.key.as_str())
                .collect::<BTreeSet<_>>();
            let listed = all.iter().map(|case| case.key).collect::<BTreeSet<_>>();
            require(
                active == listed,
                (
                    "raids that differ between the content and the table",
                    active.symmetric_difference(&listed).collect::<Vec<_>>(),
                ),
            )?;
            Ok(all)
        })
        .await
    else {
        return;
    };
    let Some(chosen) = steps
        .check("raid-batch", 5, async { batch(all, "0:2") })
        .await
    else {
        return;
    };
    let names = chosen.iter().map(|case| case.key).collect::<Vec<_>>();
    let Some(ready) = setup(steps, scope).await else {
        steps.blocked(&names, "setup");
        return;
    };
    let clients = ready.clients();
    for case in &chosen {
        let last = case.events.iter().map(|event| event.at_ms).max();
        let last = last.unwrap_or_default();
        if last > LONGEST_MS || case.key == "raid:edron.feroxa" {
            steps.blocked(
                &[case.key],
                "its 75 minutes do not fit into one job, and it needs the Grimvale event state",
            );
            continue;
        }
        // The authored timeline can be longer than Crystal's; the case must see both.
        let authored = authored_end(&ready.catalogue, case.key);
        let budget = 900 + u64::try_from(last.max(authored) / 1_000).unwrap_or_default();
        steps
            .check(case.key, budget, Box::pin(play(&clients, &ready, case)))
            .await;
    }
}

fn despawn_ms(end: &CatalogueEnd) -> Option<i64> {
    match end {
        CatalogueEnd::DespawnAfter { despawn_after_ms }
        | CatalogueEnd::BossDeathOrTimeout { despawn_after_ms } => {
            Some(i64::from(*despawn_after_ms))
        }
        _ => None,
    }
}

/// How long this case watches: the last authored event and a short authored lifetime.
fn authored_end(catalogue: &RaidCatalogue, key: &str) -> i64 {
    let Some(raid) = catalogue.active().find(|raid| raid.key == key) else {
        return 0;
    };
    let last = raid
        .variants
        .iter()
        .flat_map(|variant| {
            variant
                .announcements
                .iter()
                .map(|said| said.delay_ms)
                .chain(variant.waves.iter().map(|wave| wave.delay_ms))
        })
        .max()
        .unwrap_or_default();
    i64::from(last)
        + despawn_ms(&raid.end)
            .filter(|ms| *ms <= LONGEST_DESPAWN_MS)
            .unwrap_or(0)
}

async fn play(clients: &SeamClients<'_>, ready: &Setup<'_>, case: &Case) -> TestResult {
    let key = ProductionKey::new(case.key).map_err(|error| format!("raid key: {error:?}"))?;
    let raid = ready.catalogue.get(&key).ok_or("raid absent")?;
    let digest = ready.world.base().digest();
    let mut store = Store {
        db: sqlx::PgConnection::connect(clients.url).await?,
        world: clients.world,
        channel: clients.channel,
    };
    let id = firing_id(store.now().await?);
    let selected = raid
        .select(digest, id)
        .map_err(|error| format!("raid selection: {error:?}"))?;
    let events = case
        .events
        .iter()
        .filter(|event| event.variant == selected.variant_index)
        .collect::<Vec<_>>();
    let focus = focus(&events).ok_or("the raid has no wave")?;
    let stand = lookout(ready.world, focus)
        .ok_or_else(|| format!("no tile in view of the wave at {focus:?}"))?;
    character_prep::place_released_character(clients, HUNTER, "A31", stand, case.key).await?;
    let mut hunter = connect_character(clients, 0x31, HUNTER).await?;
    let mut observer = connect_character(clients, 0x32, OBSERVER).await?;
    hunter.service_liveness(Duration::from_secs(1)).await?;
    hunter.take_events();
    observer.take_events();
    let before = hunter
        .world_entities()
        .ok_or("no spatial view")?
        .iter()
        .map(|entry| entry.entity)
        .collect::<BTreeSet<_>>();

    let deadline_ms = selected
        .definition
        .deadline(0)
        .map_err(|error| format!("raid deadline: {error:?}"))?;
    let fired_at_ms = store.fire(raid, id, digest, deadline_ms).await?;
    let firing = Firing {
        id,
        fired_at_ms,
        started: Instant::now(),
    };
    evidence(&format!(
        "A31_CASE raid={} variant={} events={} watcher={stand:?} authored_end_ms={deadline_ms}",
        case.key,
        selected.variant_index,
        events.len()
    ));
    let mut wrong = Vec::new();
    let mut watched = Watched::default();
    let last = events.iter().map(|event| event.at_ms).max().unwrap_or(0);
    let authored_last = deadline_ms - despawn_ms(&raid.end).unwrap_or(0);
    let until = last.max(authored_last) + LATE_MS;
    let seen = watch(
        &mut hunter,
        &mut observer,
        &firing,
        until,
        &before,
        &mut watched,
    )
    .await;
    note(&mut wrong, "watching", seen);
    check_texts(&events, &watched, &mut wrong);
    let stored = store.waves(firing.id).await?;
    check_waves(&events, &stored, &firing, &mut wrong);
    note(
        &mut wrong,
        "end",
        Box::pin(end(
            ready.world,
            raid,
            &mut store,
            (&mut hunter, &mut observer),
            &firing,
            &watched,
        ))
        .await,
    );
    note(&mut wrong, "leave", leave(&mut hunter).await);
    note(
        &mut wrong,
        "observer leaves",
        harness_support::seed_logout(&mut observer).await,
    );
    note(
        &mut wrong,
        "places",
        Box::pin(visit(clients, ready.world, raid, &events, &watched)).await,
    );
    if wrong.is_empty() {
        Ok(())
    } else {
        Err(format!("{}: {}", case.key, wrong.join("; ")).into())
    }
}

fn note(wrong: &mut Vec<String>, step: &str, result: TestResult) {
    if let Err(error) = result {
        wrong.push(format!("{step}: {error}"));
    }
}

/// A new UUIDv7, as `game_world_raid_firings.firing_id` requires.
fn firing_id(now_ms: i64) -> [u8; 16] {
    let [_, _, time @ ..] = now_ms.to_be_bytes();
    let mut id = [0x31; 16];
    id[..6].copy_from_slice(&time);
    id[6] = 0x7a;
    id[8] = 0x8a;
    id
}

/// The middle of the wave that is watched live: a single creature when the raid has one, because
/// its tile is exact, otherwise the smallest area.
fn focus(events: &[&Event]) -> Option<TilePos> {
    events
        .iter()
        .filter_map(|event| match &event.what {
            What::Spawn { areas, .. } => areas.first().copied(),
            What::Say { .. } => None,
        })
        .min_by_key(|area| (area.to.x - area.from.x).saturating_add(area.to.y - area.from.y))
        .and_then(|area| area.looks().first().copied())
}

async fn watch(
    hunter: &mut DevClientSession,
    observer: &mut DevClientSession,
    firing: &Firing,
    until_ms: i64,
    before: &BTreeSet<EntityRef>,
    watched: &mut Watched,
) -> TestResult {
    loop {
        hunter.service_liveness(Duration::from_millis(150)).await?;
        observer.service_liveness(Duration::from_millis(50)).await?;
        let at = firing.elapsed();
        for (player, (events, said)) in [hunter.take_events(), observer.take_events()]
            .into_iter()
            .zip(&mut watched.said)
            .enumerate()
        {
            for event in events {
                match event {
                    SessionEvent::ServerMessage(delta) => match &delta.value {
                        ServerMessage::Warning(text) => said.push((at, true, text.clone())),
                        ServerMessage::Advance(text) => said.push((at, false, text.clone())),
                        _ => {}
                    },
                    // The observer stands far away; only the hunter's view counts.
                    SessionEvent::WorldSpatialEntities(delta) if player == HUNTER => {
                        for entry in &delta.value.enter {
                            let Some(name) = entry.display_name.as_ref() else {
                                continue;
                            };
                            if !before.contains(&entry.entity)
                                && let Ok(name) = name.as_str()
                            {
                                watched.met.push((
                                    at,
                                    name.to_owned(),
                                    tile(entry.position)?,
                                    entry.entity,
                                ));
                            }
                        }
                    }
                    _ => {}
                }
            }
        }
        // What was seen is recorded, so a hunter in danger may have its surroundings cleared.
        if hunter
            .actor_vitals()
            .is_some_and(|vitals| vitals.health.saturating_mul(2) < vitals.max_health)
        {
            creature_sweep::clear_creatures(hunter).await?;
        }
        if at >= until_ms {
            return Ok(());
        }
    }
}

/// Every text once, to both players, as the right kind, at its time; and no other text of the raid.
fn check_texts(events: &[&Event], watched: &Watched, wrong: &mut Vec<String>) {
    for (player, said) in ["hunter", "far player"].into_iter().zip(&watched.said) {
        for event in events {
            let What::Say { warning } = event.what else {
                continue;
            };
            let got = said
                .iter()
                .filter(|(_, _, text)| normal(text) == event.text)
                .collect::<Vec<_>>();
            let right = matches!(got[..], [(at, kind, _)] if *kind == warning
                && (event.at_ms - EARLY_MS..=event.at_ms + LATE_MS).contains(at));
            if !right {
                wrong.push(format!(
                    "text for the {player}: expected {:?} once, warning={warning}, at {} ms ({}), got {got:?}; all texts {said:?}",
                    event.text, event.at_ms, event.source
                ));
            }
        }
    }
}

/// Crystal's XML wraps some texts over two lines; the client shows them with single spaces.
fn normal(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Creature, amount and time of every wave entry, from the node's own receipts.
fn check_waves(events: &[&Event], stored: &[Stored], firing: &Firing, wrong: &mut Vec<String>) {
    let mut rest = stored.iter().collect::<Vec<_>>();
    for event in events {
        let What::Spawn { key, min, max, .. } = &event.what else {
            continue;
        };
        let time = |wave: &Stored| {
            wave.committed_at_ms
                .map_or(i64::MAX, |at| at - firing.fired_at_ms)
        };
        let nearest = rest
            .iter()
            .enumerate()
            .filter(|(_, wave)| wave.creature_key == *key)
            .min_by_key(|(_, wave)| time(wave).abs_diff(event.at_ms))
            .map(|(index, _)| index);
        let Some(wave) = nearest.map(|index| rest.remove(index)) else {
            wrong.push(format!(
                "wave: {} at {} ms ({}) never came",
                event.text, event.at_ms, event.source
            ));
            continue;
        };
        if !(event.at_ms - EARLY_MS..=event.at_ms + LATE_MS).contains(&time(wave)) {
            wrong.push(format!(
                "wave time: {} expected at {} ms ({}), came at {} ms",
                event.text,
                event.at_ms,
                event.source,
                time(wave)
            ));
        }
        if !(*min..=*max).contains(&wave.placed) || wave.placed != wave.asked {
            wrong.push(format!(
                "amount: {} expected {min}..={max} ({}), {} of {} were placed",
                event.text, event.source, wave.placed, wave.asked
            ));
        }
    }
    if !rest.is_empty() {
        wrong.push(format!("waves that Crystal does not have: {rest:?}"));
    }
}

/// The raid closes after its last event. What it leaves behind stays, or goes after the authored
/// time; a creature that is killed is gone at once and for good.
async fn end(
    world: &BundleWorld,
    raid: &CatalogueRaid,
    store: &mut Store,
    players: (&mut DevClientSession, &mut DevClientSession),
    firing: &Firing,
    watched: &Watched,
) -> TestResult {
    let (hunter, observer) = players;
    let despawn = despawn_ms(&raid.end);
    let state = store.state(firing.id).await?;
    let expected = if despawn.is_some() {
        (1, Some(1))
    } else {
        (2, Some(2))
    };
    require(
        state == expected,
        ("firing and Channel state expected", expected, "saw", state),
    )?;

    // One weak creature of this raid, still in view.
    let weak = raid
        .variants
        .iter()
        .flat_map(|variant| &variant.waves)
        .flat_map(|wave| &wave.entries)
        .map(|entry| entry.creature.as_str())
        .collect::<BTreeSet<_>>()
        .into_iter()
        .filter(|key| {
            creature_sweep::authored_experience(key)
                .is_ok_and(|experience| experience <= WEAK_EXPERIENCE)
        })
        .filter_map(|key| creature_sweep::display_name(key).ok())
        .collect::<Vec<_>>();
    let prey = watched.met.iter().find(|(_, name, _, entity)| {
        weak.iter().any(|shown| shown.eq_ignore_ascii_case(name))
            && full_row_a18::position_of(hunter, *entity).is_some()
    });
    if let Some((_, name, _, entity)) = prey.cloned() {
        let (dead, _) = store.dead(firing.id).await?;
        creature_sweep::clear_other_creatures(hunter, &[entity]).await?;
        creature_sweep::leave_protection_zone(hunter, world).await?;
        full_row_a18::slay(hunter, world, entity).await?;
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            hunter.service_liveness(Duration::from_millis(250)).await?;
            observer.service_liveness(Duration::from_millis(50)).await?;
            if store.dead(firing.id).await?.0 > dead {
                break;
            }
            require(
                Instant::now() < deadline,
                ("the killed creature still counts as alive", &name, dead),
            )?;
        }
    } else {
        evidence(&format!(
            "A31_NOT_CHECKED raid={} step=kill reason=no-weak-raid-creature-in-view",
            raid.key
        ));
    }

    match despawn {
        Some(ms) if ms <= LONGEST_DESPAWN_MS => {
            let last = authored_last(raid) + ms;
            watch(
                hunter,
                observer,
                firing,
                last + LATE_MS + 2_000,
                &BTreeSet::new(),
                &mut Watched::default(),
            )
            .await?;
            let (dead, asked) = store.dead(firing.id).await?;
            let state = store.state(firing.id).await?;
            require(
                dead == asked && state == (2, Some(2)),
                (
                    "after the authored lifetime",
                    ms,
                    "gone",
                    dead,
                    "of",
                    asked,
                    state,
                ),
            )?;
            let left = watched
                .met
                .iter()
                .filter(|(_, _, _, entity)| {
                    hunter.world_entities().is_some_and(|view| {
                        view.iter().any(|entry| {
                            entry.entity == *entity
                                && entry.kind == oteryn_dev_client::EntityKind::Creature
                        })
                    })
                })
                .collect::<Vec<_>>();
            require(left.is_empty(), ("still in view after the end", left))
        }
        Some(ms) => {
            evidence(&format!(
                "A31_NOT_CHECKED raid={} step=removal reason=lifetime-of-{ms}-ms",
                raid.key
            ));
            Ok(())
        }
        None => {
            evidence(&format!(
                "A31_NOT_CHECKED raid={} step=removal reason=only-a-server-save-removes-them",
                raid.key
            ));
            Ok(())
        }
    }
}

fn authored_last(raid: &CatalogueRaid) -> i64 {
    raid.variants
        .iter()
        .flat_map(|variant| variant.waves.iter().map(|wave| wave.delay_ms))
        .max()
        .map_or(0, i64::from)
}

async fn leave(client: &mut DevClientSession) -> TestResult {
    client.session_mut().attack_target(None).await?;
    creature_sweep::clear_creatures(client).await?;
    full_row_p05::logout_after_combat(client).await
}

/// Name, area and floor of every wave entry. What the live view did not show is looked up on the
/// spot after a new login, which also shows that the raid outlives a session.
async fn visit(
    clients: &SeamClients<'_>,
    world: &BundleWorld,
    raid: &CatalogueRaid,
    events: &[&Event],
    watched: &Watched,
) -> TestResult {
    let mut open = events
        .iter()
        .filter_map(|event| match &event.what {
            What::Spawn { areas, .. } => Some((*event, areas)),
            What::Say { .. } => None,
        })
        .filter(|(event, areas)| {
            !watched.met.iter().any(|(at, name, seen, _)| {
                name.eq_ignore_ascii_case(event.text)
                    && *at >= event.at_ms - EARLY_MS
                    && areas.iter().any(|area| area.placed(*seen))
            })
        })
        .collect::<Vec<_>>();
    evidence(&format!(
        "A31_PLACES raid={} seen-live={} to-visit={}",
        raid.key,
        events
            .iter()
            .filter(|event| matches!(event.what, What::Spawn { .. }))
            .count()
            - open.len(),
        open.len()
    ));
    if despawn_ms(&raid.end).is_some_and(|ms| ms <= LONGEST_DESPAWN_MS) && !open.is_empty() {
        return Err(format!(
            "never seen while the raid lasted: {:?}",
            open.iter().map(|(event, _)| event.text).collect::<Vec<_>>()
        )
        .into());
    }
    let mut missed = Vec::new();
    let mut visits = 0;
    while let Some((event, areas)) = open.first().copied() {
        let mut found = false;
        for at in areas.iter().flat_map(|area| area.looks()) {
            if visits >= VISITS {
                break;
            }
            let Some(stand) = lookout(world, at) else {
                continue;
            };
            visits += 1;
            character_prep::place_released_character(clients, HUNTER, "A31", stand, event.text)
                .await?;
            let mut client = connect_character(clients, 0x31, HUNTER).await?;
            client.service_liveness(Duration::from_secs(2)).await?;
            let here = client
                .world_entities()
                .ok_or("no spatial view")?
                .iter()
                .copied()
                .collect::<Vec<_>>();
            // They walk about, so the tile may be off by some steps. The floor may not.
            open.retain(|(event, areas)| {
                !here.iter().any(|entry| {
                    creature_sweep::creature_named(entry, event.text)
                        && tile(entry.position)
                            .is_ok_and(|seen| areas.iter().any(|area| area.holds(seen, 10)))
                })
            });
            leave(&mut client).await?;
            found = !open.iter().any(|(left, _)| std::ptr::eq(*left, event));
            if found {
                break;
            }
        }
        if !found {
            if visits >= VISITS {
                // The receipts above already prove amount and time of these entries.
                evidence(&format!(
                    "A31_NOT_CHECKED raid={} step=place reason=more-than-{VISITS}-visits entries={:?}",
                    raid.key,
                    open.iter()
                        .map(|(event, _)| (event.text, event.source))
                        .collect::<Vec<_>>()
                ));
                break;
            }
            missed.push(format!(
                "{} not found in {areas:?} ({})",
                event.text, event.source
            ));
            open.remove(0);
        }
    }
    require(missed.is_empty(), missed)
}
