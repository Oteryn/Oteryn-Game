//! A32: a walk through every teleport of the world. The expected landing tiles, effects, refusal
//! texts and refusal tiles come from tools/qualification/cue_audit/a32_teleports.tsv, which
//! a32_teleports.py writes from Crystal 201189f8 (the source column names the file and line; the
//! word "own" marks a value that the Crystal scripts do not give).
//! OTERYN_E2E_ROW_PART 0 (the default) walks the 886 map teleports, part 1 the callback, native
//! and Crystal-only ones. OTERYN_E2E_A32_BATCH=start:len selects rows of that part.
//! Crystal shows the effect of a map teleport at both ends after the move
//! (src/game/movement/teleport.cpp:98-116), so a second player stands at the origin.
use super::*;
use full_row_a17::{Steps, require, within};
use full_row_e09 as ground;
use oteryn_dev_client::{DevClientSession, EntityKind};
use oteryn_gameplay_quests::quest::{
    QuestStateCatalogue,
    loader::{LoweredQuestState, load_embedded_quest_state},
};
use oteryn_protocol_oteryn::{
    item_view::ItemMoveOutcome,
    world_map::MapOrigin,
    world_object::{MapUseTarget, UseIntent, UseTarget, encode_item_use_intent},
};
use seen::Seen;
use std::collections::BTreeSet;
use std::num::NonZeroU32;

const TABLE: &str = include_str!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../tools/qualification/cue_audit/a32_teleports.tsv"
));
const ROW: &str = "A32.full";
const BATCH: &str = "OTERYN_E2E_A32_BATCH";
const BATCH_DEFAULT: (usize, usize) = (0, 40);
pub(super) const WITNESS: usize = 0;
pub(super) const WALKER: usize = 1;
const FRESH_LEVEL: i64 = 7;
/// Crystal shows nothing later than the move itself, and the server sends it in one tick.
pub(super) const SHOWN: Duration = Duration::from_millis(600);
pub(super) const ARRIVAL: Duration = Duration::from_secs(3);
/// The release of a lost session takes at most 160 s (character_release.rs), the walk far less.
const CASE_SECONDS: u64 = 300;
const SIDES: [(StepDirection, i16, i16); 8] = [
    (StepDirection::South, 0, 1),
    (StepDirection::North, 0, -1),
    (StepDirection::East, 1, 0),
    (StepDirection::West, -1, 0),
    (StepDirection::SouthEast, 1, 1),
    (StepDirection::SouthWest, -1, 1),
    (StepDirection::NorthEast, 1, -1),
    (StepDirection::NorthWest, -1, -1),
];
/// The vocation a row asks for, its dedicated account and its build.
const WALKERS: [(&str, &str, &str); 4] = [
    ("knight", "NODE_BOOT_P02_ACCOUNT", "sweep-knight"),
    ("druid", "NODE_BOOT_C19B_DRUID_ACCOUNT", "sweep-druid"),
    ("paladin", "NODE_BOOT_C19B_PALADIN_ACCOUNT", "sweep-paladin"),
    ("sorcerer", "NODE_BOOT_C17B_ACCOUNT", "sweep-sorcerer"),
];

pub(super) type Client = DevClientSession;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Trigger {
    StepIn,
    StepOut,
    Use,
}

/// One condition of the accepted case, as the table spells it.
#[derive(Clone, Copy, Debug)]
enum Seed {
    /// The quest track holds a value of this range.
    Track(&'static str, i64, i64),
    /// The track holds a moment that is still fresh.
    Now(&'static str),
    /// The track holds no moment, or one long past.
    Old(&'static str),
    Level(i64),
    Premium,
    Quest(&'static str),
    Carried(u32, u32),
    /// Used on the object.
    Tool(u32, u32),
    /// Lies on this tile.
    Floor(u32, u32, TilePos),
    Worn(u32),
    Vocation(&'static str),
}

#[derive(Debug)]
struct Row {
    id: &'static str,
    kind: &'static str,
    trigger: Trigger,
    from: TilePos,
    to: TilePos,
    /// The place (`from`, `to` or `stand`) and the effect.
    effects: Vec<(&'static str, u32)>,
    /// What the landing and the effects rest on.
    oracle: String,
    refuse_text: &'static str,
    refuse_to: &'static str,
    refuse_effects: Vec<(&'static str, u32)>,
    back: Option<(TilePos, TilePos)>,
    seeds: Vec<Seed>,
    selector: &'static str,
    blocked: &'static str,
}

pub(super) fn point(text: &str) -> TestResult<TilePos> {
    let fields: Vec<_> = text.split([',', '/']).collect();
    let &[x, y, z] = fields.as_slice() else {
        return Err(format!("expected x,y,z, saw {text:?}").into());
    };
    Ok(TilePos {
        x: x.parse()?,
        y: y.parse()?,
        floor: -z.parse::<i8>()?,
    })
}

pub(super) fn amount(text: &str) -> TestResult<(u32, u32)> {
    let (id, count) = text
        .split_once('*')
        .ok_or_else(|| format!("expected id*count, saw {text:?}"))?;
    Ok((id.parse()?, count.parse()?))
}

fn cues(text: &'static str) -> TestResult<Vec<(&'static str, u32)>> {
    text.split(',')
        .filter(|cue| !cue.is_empty())
        .map(|cue| -> TestResult<(&'static str, u32)> {
            let (place, id) = cue
                .split_once(':')
                .ok_or_else(|| format!("expected place:effect, saw {cue:?}"))?;
            require(
                matches!(place, "from" | "to" | "stand"),
                ("unknown effect place", cue),
            )?;
            Ok((place, id.parse()?))
        })
        .collect()
}

fn seed(text: &'static str) -> TestResult<Seed> {
    let (name, value) = text.split_once('=').unwrap_or((text, ""));
    Ok(match name {
        "track" => {
            let fields: Vec<_> = value.split(':').collect();
            let &[track, low, high] = fields.as_slice() else {
                return Err(format!("expected track:low:high, saw {text:?}").into());
            };
            Seed::Track(track, low.parse()?, high.parse()?)
        }
        "now" => Seed::Now(value),
        "old" => Seed::Old(value),
        "level" => Seed::Level(value.parse()?),
        "premium" => Seed::Premium,
        "quest" => Seed::Quest(value),
        "item" => {
            let (id, count) = amount(value)?;
            Seed::Carried(id, count)
        }
        "tool" => {
            let (id, count) = amount(value)?;
            Seed::Tool(id, count)
        }
        "floor" => {
            let (item, at) = value
                .split_once('@')
                .ok_or_else(|| format!("expected item@tile, saw {text:?}"))?;
            let (id, count) = amount(item)?;
            Seed::Floor(id, count, point(at)?)
        }
        "wear" => Seed::Worn(value.parse()?),
        "vocation" => Seed::Vocation(value),
        _ => return Err(format!("unknown condition {text:?}").into()),
    })
}

fn rows() -> TestResult<Vec<Row>> {
    TABLE
        .lines()
        .skip(1)
        .map(|line| -> TestResult<Row> {
            let fields: Vec<&'static str> = line.split('\t').collect();
            let &[
                id,
                kind,
                trigger,
                from,
                to,
                effects,
                effect_oracle,
                oracle,
                source,
                refuse_text,
                refuse_to,
                refuse_effects,
                refuse_oracle,
                back,
                seeds,
                selector,
                blocked,
            ] = fields.as_slice()
            else {
                return Err(format!("expected 17 columns, saw {line:?}").into());
            };
            Ok(Row {
                id,
                kind,
                trigger: match trigger {
                    "step_in" => Trigger::StepIn,
                    "step_out" => Trigger::StepOut,
                    "use" => Trigger::Use,
                    _ => return Err(format!("unknown trigger in {line:?}").into()),
                },
                from: point(from)?,
                to: point(to)?,
                effects: cues(effects)?,
                oracle: format!(
                    "landing {oracle}, effects {effect_oracle}, refusal {refuse_oracle}, {source}"
                ),
                refuse_text,
                refuse_to,
                refuse_effects: cues(refuse_effects)?,
                back: back
                    .split_once('>')
                    .map(|(from, to)| TestResult::Ok((point(from)?, point(to)?)))
                    .transpose()?,
                seeds: seeds
                    .split(';')
                    .filter(|text| !text.is_empty())
                    .map(seed)
                    .collect::<TestResult<_>>()?,
                selector,
                blocked,
            })
        })
        .collect()
}

/// `start:len` with `len > 0`; without the variable the default slice.
pub(super) fn batch(variable: &str) -> TestResult<(usize, usize)> {
    let text = match std::env::var(variable) {
        Ok(text) => text,
        Err(std::env::VarError::NotPresent) => return Ok(BATCH_DEFAULT),
        Err(error) => return Err(format!("invalid {variable}: {error}").into()),
    };
    let found = text
        .split_once(':')
        .and_then(|(start, len)| Some((start.parse().ok()?, len.parse().ok()?)));
    match found {
        Some((start, len)) if len > 0 => Ok((start, len)),
        _ => Err(format!("invalid {variable}={text:?}: expected start:len with len > 0").into()),
    }
}

pub(super) fn first_part() -> TestResult<bool> {
    match std::env::var("OTERYN_E2E_ROW_PART") {
        Err(std::env::VarError::NotPresent) => Ok(true),
        Ok(part) if part == "0" => Ok(true),
        Ok(part) if part == "1" => Ok(false),
        other => Err(format!("expected OTERYN_E2E_ROW_PART=0|1, saw {other:?}").into()),
    }
}

/// The world, the quest tracks and every tile that carries a player away.
pub(super) struct Atlas {
    pub(super) world: &'static BundleWorld,
    quests: LoweredQuestState,
    triggers: BTreeSet<TilePos>,
}

fn atlas(clients: &SeamClients<'_>, rows: &[Row]) -> TestResult<Atlas> {
    let bytes = std::fs::read(required("NODE_BOOT_WORLD_BUNDLE")?)?;
    let pin = serde_json::from_slice(&std::fs::read(required("NODE_BOOT_WORLD_PIN")?)?)?;
    let world = load_world(
        bytes,
        &pin,
        WorldId::decode(&clients.world)?,
        ChannelId::decode(&clients.channel)?,
    )?;
    let quests = load_embedded_quest_state(SERVED_CONTENT_REVISION)
        .map_err(|error| format!("quest state catalogue: {error:?}"))?;
    Ok(Atlas {
        world,
        quests,
        triggers: rows
            .iter()
            .filter(|row| row.trigger != Trigger::Use)
            .map(|row| row.from)
            .collect(),
    })
}

/// The same world for a row that has no teleports of its own.
pub(super) fn world_atlas(clients: &SeamClients<'_>) -> TestResult<Atlas> {
    atlas(clients, &rows()?)
}

impl Atlas {
    fn tracks(&self) -> &QuestStateCatalogue {
        self.quests.catalogue()
    }

    /// The full key of a track of the table, its quest and the value of a new character.
    fn track(&self, short: &str) -> TestResult<(String, &str, i64)> {
        let key = format!("oteryn:quest-progress/{short}");
        let track = self
            .tracks()
            .track(&key)
            .ok_or_else(|| format!("quest track {key} is not served"))?;
        Ok((key, &track.quest, track.initial))
    }

    /// A tile to stand on that carries nobody away.
    pub(super) fn clear(&self, at: TilePos) -> bool {
        self.world.enterable(at)
            && !self.world.floors().contains(at)
            && self.world.floors().teleport(at).is_none()
            && !self.triggers.contains(&at)
    }

    pub(super) fn may_leave(&self, at: TilePos) -> bool {
        self.world
            .base()
            .tile(at.x, at.y, at.floor)
            .is_some_and(|tile| !tile.no_logout())
    }

    /// The clear tile beside `at` and the step from there onto it, straight steps first. Tiles
    /// where the player can log out come before the others.
    pub(super) fn beside(&self, at: TilePos) -> TestResult<(TilePos, StepDirection)> {
        let found: Vec<_> = SIDES
            .iter()
            .filter_map(|&(direction, dx, dy)| {
                Some((town_actions::offset(at, -dx, -dy)?, direction))
            })
            .filter(|&(side, _)| self.clear(side))
            .collect();
        found
            .iter()
            .find(|&&(side, _)| self.may_leave(side))
            .or(found.first())
            .copied()
            .ok_or_else(|| format!("no free tile beside {at:?}").into())
    }

    /// Where the player stands before the tested step, and that step.
    fn stand(&self, row: &Row) -> TestResult<(TilePos, StepDirection)> {
        match row.trigger {
            Trigger::StepIn => self.beside(row.from),
            // The tested step leaves the tile, so it goes the other way.
            Trigger::StepOut => SIDES
                .iter()
                .find(|&&(_, dx, dy)| {
                    town_actions::offset(row.from, dx, dy).is_some_and(|side| self.clear(side))
                })
                .map(|&(direction, _, _)| (row.from, direction))
                .ok_or_else(|| format!("no way off {:?}", row.from).into()),
            // For the Crystal-only ones the table names the tile the player uses the object from.
            Trigger::Use if row.kind == "crystal_only" => Ok((row.from, StepDirection::South)),
            Trigger::Use => self.beside(row.from),
        }
    }

    /// What a new character of level 7 without Premium and items does not meet.
    fn unmet(&self, row: &Row) -> TestResult<Vec<String>> {
        let mut unmet = Vec::new();
        for seed in &row.seeds {
            let met = match *seed {
                Seed::Track(track, low, high) => (low..=high).contains(&self.track(track)?.2),
                Seed::Old(_) => true,
                Seed::Level(level) => level <= FRESH_LEVEL,
                Seed::Vocation(vocation) => vocation == "knight",
                Seed::Now(_)
                | Seed::Premium
                | Seed::Quest(_)
                | Seed::Carried(..)
                | Seed::Tool(..)
                | Seed::Floor(..)
                | Seed::Worn(_) => false,
            };
            if !met {
                unmet.push(format!("{seed:?}"));
            }
        }
        if !row.blocked.is_empty() {
            unmet.push(row.blocked.to_owned());
        }
        Ok(unmet)
    }
}

pub(super) async fn run_packet(clients: &SeamClients<'_>) {
    let mut steps = Steps::new("A32");
    Box::pin(journey(&mut steps, clients)).await;
    steps.finish("teleports");
}

/// The dedicated characters of one scope.
pub(super) type Slots = (Vec<String>, Vec<[u8; 16]>);

async fn journey(steps: &mut Steps, clients: &SeamClients<'_>) {
    let Some((rows, chosen, atlas)) = steps
        .check("table", 60, async {
            let rows = rows()?;
            let (start, len) = batch(BATCH)?;
            let map = first_part()?;
            let chosen: Vec<usize> = rows
                .iter()
                .enumerate()
                .filter(|(_, row)| (row.kind == "map") == map)
                .map(|(index, _)| index)
                .skip(start)
                .take(len)
                .collect();
            require(
                !chosen.is_empty(),
                ("expected rows in the batch", start, len),
            )?;
            let atlas = atlas(clients, &rows)?;
            Ok((rows, chosen, atlas))
        })
        .await
    else {
        return;
    };
    character_prep::declare_seeded(
        ROW,
        "level 1000 of every vocation, a level 7 knight, Premium, placement, quest tracks, keys, \
         worn and offered items of the row",
        "walk every teleport without playing the quest that opens it first",
    );
    let batch: Vec<&Row> = chosen.iter().filter_map(|&index| rows.get(index)).collect();
    let mut walkers: BTreeMap<&str, Slots> = BTreeMap::new();
    for (vocation, account, profile) in WALKERS {
        if !batch.iter().any(|row| vocation_of(row) == vocation) {
            continue;
        }
        if let Some(slots) = steps
            .check(profile, 240, walker(clients, account, profile))
            .await
        {
            walkers.insert(vocation, slots);
        }
    }
    let fresh = steps.check("fresh-character", 120, fresh(clients)).await;
    for row in batch {
        let refusal = refusal_expected(&atlas, &rows, row);
        match refusal {
            Ok(None) => {}
            Ok(Some(true)) => evidence(&format!(
                "A32 row={} refusal=not-run cause=the used item itself is the only condition",
                row.id
            )),
            Ok(Some(false)) => {
                let name = named(row.id, "refuse");
                if let Some(slots) = &fresh {
                    let scope = scope(clients, slots);
                    steps
                        .check(name, CASE_SECONDS, Box::pin(refused(&scope, &atlas, row)))
                        .await;
                } else {
                    steps.blocked(&[name], "fresh-character");
                }
            }
            Err(error) => {
                steps
                    .check(named(row.id, "refuse"), 1, async { Err::<(), _>(error) })
                    .await;
            }
        }
        let name = named(row.id, "");
        if !row.blocked.is_empty() {
            steps.blocked(&[name], row.blocked);
        } else if let Some(slots) = walkers.get(vocation_of(row)) {
            let scope = scope(clients, slots);
            steps
                .check(name, CASE_SECONDS, Box::pin(accepted(&scope, &atlas, row)))
                .await;
        } else {
            steps.blocked(&[name], "walker");
        }
    }
}

/// The steps keep their names until the end of the run.
pub(super) fn named(id: &str, part: &str) -> &'static str {
    let name = if part.is_empty() {
        id.to_owned()
    } else {
        format!("{id}:{part}")
    };
    Box::leak(name.into_boxed_str())
}

fn vocation_of(row: &Row) -> &'static str {
    row.seeds
        .iter()
        .find_map(|seed| match *seed {
            Seed::Vocation(vocation) => Some(vocation),
            _ => None,
        })
        .unwrap_or("knight")
}

pub(super) fn scope<'a>(clients: &SeamClients<'a>, slots: &'a Slots) -> SeamClients<'a> {
    SeamClients {
        accounts: &slots.0,
        characters: &slots.1,
        ..*clients
    }
}

/// A witness in the first slot and a walker with Premium in the second.
pub(super) async fn walker(
    clients: &SeamClients<'_>,
    account: &str,
    profile: &'static str,
) -> TestResult<Slots> {
    let slots = character_prep::dedicated_slots(
        clients,
        &[(WITNESS, "NODE_BOOT_P01_ACCOUNT"), (WALKER, account)],
    )
    .await?;
    let scope = scope(clients, &slots);
    // The witness is the same for every vocation; a second preparation changes nothing.
    character_prep::prepare_build(&scope, WITNESS, 1000, "sweep-knight").await?;
    character_prep::prepare_build(&scope, WALKER, 1000, profile).await?;
    let mut seed = connect_character(&scope, 0x32, WALKER).await?;
    let granted = character_prep::grant_premium(&seed).await;
    harness_support::seed_logout(&mut seed).await?;
    granted?;
    Ok(slots)
}

/// The character that meets no condition: level 7, no Premium, nothing seeded.
async fn fresh(clients: &SeamClients<'_>) -> TestResult<Slots> {
    let slots =
        character_prep::dedicated_slots(clients, &[(WALKER, "NODE_BOOT_S16A_ACCOUNT")]).await?;
    character_prep::prepare_build(&scope(clients, &slots), WALKER, 7, "knight-near-level8").await?;
    Ok(slots)
}

/// Whether the new character must be refused here: `None` without a refusal, `Some(true)` when
/// only the used item is missing. Another row on the same trigger may let him pass.
fn refusal_expected(atlas: &Atlas, rows: &[Row], row: &Row) -> TestResult<Option<bool>> {
    if row.refuse_to.is_empty() {
        return Ok(None);
    }
    for other in rows {
        if other.from == row.from && other.trigger == row.trigger && atlas.unmet(other)?.is_empty()
        {
            evidence(&format!(
                "A32 row={} refusal=not-run cause=a new character passes by {}",
                row.id, other.id
            ));
            return Ok(None);
        }
    }
    let unmet = atlas.unmet(row)?;
    Ok(Some(
        unmet.iter().all(|condition| condition.starts_with("Tool")),
    ))
}

pub(super) fn here(client: &Client) -> TestResult<TilePos> {
    tile(client.world_spatial().actor_position)
}

pub(super) fn players(client: &Client) -> Vec<TilePos> {
    client
        .world_entities()
        .into_iter()
        .flat_map(|entities| {
            entities.iter().filter(move |entity| {
                entity.kind == EntityKind::Player
                    && &entity.entity.identity != entities.own_identity()
            })
        })
        .filter_map(|entity| tile(entity.position).ok())
        .collect()
}

pub(super) async fn enter(
    clients: &SeamClients<'_>,
    index: usize,
    at: TilePos,
    purpose: &str,
) -> TestResult<Client> {
    character_prep::place_released_character(clients, index, ROW, at, purpose).await?;
    let mut client =
        connect_character(clients, if index == WALKER { 0x32 } else { 0x33 }, index).await?;
    let start = here(&client)?;
    if start != at {
        harness_support::seed_logout(&mut client).await?;
        return Err(format!("{purpose}: expected start {at:?}, actual {start:?}").into());
    }
    Ok(client)
}

/// Log out, if need be from the nearest tile that allows it. A session that stays is dropped:
/// the next placement waits for the server to release it.
pub(super) async fn leave(atlas: &Atlas, mut client: Client) {
    let left: TestResult = async {
        let at = here(&client)?;
        if !atlas.may_leave(at)
            && let Some(path) = route_avoiding(
                atlas.world,
                at,
                |goal| atlas.clear(goal) && atlas.may_leave(goal),
                |next| atlas.clear(next),
            )
        {
            walk(&mut client, atlas.world, &path).await?;
        }
        if harness_support::seed_logout(&mut client).await.is_err() {
            full_row_p05::logout_after_combat(&mut client).await?;
        }
        Ok(())
    }
    .await;
    if let Err(error) = left {
        evidence(&format!("A32 logout=dropped cause={error}"));
    }
}

/// Write the quest state of the accepted case. Every named track is written each time, so an
/// earlier row leaves nothing behind.
async fn remember(clients: &SeamClients<'_>, atlas: &Atlas, row: &Row) -> TestResult {
    for seed in &row.seeds {
        let (track, value) = match *seed {
            Seed::Track(track, low, high) => {
                let initial = atlas.track(track)?.2;
                let value = if (low..=high).contains(&initial) {
                    initial
                } else {
                    low
                };
                (track, value)
            }
            Seed::Now(track) => {
                let now = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)?
                    .as_secs();
                (track, i64::try_from(now)?)
            }
            Seed::Old(track) => (track, atlas.track(track)?.2),
            Seed::Quest(quest) => {
                character_prep::seed_quest_completed(clients, WALKER, quest).await?;
                continue;
            }
            _ => continue,
        };
        let (key, quest, _) = atlas.track(track)?;
        character_prep::seed_quest_track(clients, WALKER, quest, &key, value).await?;
    }
    Ok(())
}

/// The player beside the teleport with every item of the row, worn and laid out as it asks.
async fn equipped(
    clients: &SeamClients<'_>,
    atlas: &Atlas,
    row: &Row,
    stand: TilePos,
    all: bool,
) -> TestResult<Client> {
    let mut client = enter(clients, WALKER, stand, "beside the teleport").await?;
    let prepared = supply(clients, &mut client, row, all).await;
    match prepared {
        Ok(Some(fresh)) => client = fresh,
        Ok(None) => {}
        Err(error) => {
            leave(atlas, client).await;
            return Err(error);
        }
    }
    if let Err(error) = lay_out(&mut client, row, all).await {
        leave(atlas, client).await;
        return Err(error);
    }
    Ok(client)
}

/// Grant what is missing, then enter again, because only an admission shows granted items.
async fn supply(
    clients: &SeamClients<'_>,
    client: &mut Client,
    row: &Row,
    all: bool,
) -> TestResult<Option<Client>> {
    let mut wanted: BTreeMap<u32, u32> = BTreeMap::new();
    for seed in &row.seeds {
        let (id, count) = match *seed {
            Seed::Tool(id, count) => (id, count),
            Seed::Carried(id, count) | Seed::Floor(id, count, _) if all => (id, count),
            Seed::Worn(id) if all => (id, 1),
            _ => continue,
        };
        *wanted.entry(id).or_default() += count;
    }
    let carried = full_row_w19b::carried(client)?;
    let missing: Vec<(u32, u32)> = wanted
        .into_iter()
        .filter(|(id, count)| {
            carried
                .get(id)
                .is_none_or(|carried| *carried < u64::from(*count))
        })
        .collect();
    if missing.is_empty() {
        return Ok(None);
    }
    character_prep::grant_items(client, &missing).await?;
    harness_support::seed_logout(client).await?;
    wait_character_released(clients, WALKER).await?;
    Ok(Some(connect_character(clients, 0x32, WALKER).await?))
}

async fn lay_out(client: &mut Client, row: &Row, all: bool) -> TestResult {
    if !all {
        return Ok(());
    }
    for seed in &row.seeds {
        match *seed {
            Seed::Worn(id) => wear(client, id).await?,
            Seed::Floor(id, _, at) => {
                let handle = full_row_w19b::handle(client, id)?;
                client.service_liveness(Duration::from_millis(200)).await?;
                let outcome = ground::post(client, handle, at).await?;
                require(
                    outcome == ItemMoveOutcome::Moved,
                    (
                        "expected item",
                        id,
                        "on the floor at",
                        at,
                        "actual",
                        outcome,
                    ),
                )?;
            }
            _ => {}
        }
    }
    Ok(())
}

fn worn(client: &Client, definition: NonZeroU32) -> bool {
    client.inventory().is_some_and(|inventory| {
        inventory
            .equipment
            .iter()
            .any(|slot| slot.item.item_definition_ref == definition)
    })
}

async fn wear(client: &mut Client, id: u32) -> TestResult {
    let definition: NonZeroU32 = provisioning::item_reference(&provisioning::item_index()?, id)?;
    if worn(client, definition) {
        return Ok(());
    }
    let (_, reply, _) = character_prep::equip_unless_busy(client, definition).await?;
    let until = tokio::time::Instant::now() + ARRIVAL;
    while !worn(client, definition) {
        require(
            tokio::time::Instant::now() < until,
            ("expected worn item", id, "reply", &reply),
        )?;
        client.service_liveness(Duration::from_millis(50)).await?;
    }
    Ok(())
}

/// The object of the row in the map that the player sees: its ordinal, appearance and revision.
fn object(atlas: &Atlas, client: &mut Client, row: &Row) -> TestResult<(TilePos, u8, u16, u64)> {
    let mut at = Some(row.from);
    let (mut ordinal, mut appearance, mut unique, mut action) = (None, None, None, None);
    for field in row.selector.split(',').filter(|field| !field.is_empty()) {
        let (name, value) = field
            .split_once('=')
            .ok_or_else(|| format!("unreadable selector {field:?}"))?;
        match name {
            "at" => at = Some(point(value)?),
            "ordinal" => ordinal = Some(value.parse::<u8>()?),
            "appearance" => appearance = Some(value.parse::<u16>()?),
            "unique" => unique = Some(value.parse::<u32>()?),
            "action" => action = Some(value.parse::<u32>()?),
            _ => return Err(format!("unknown selector {field:?}").into()),
        }
    }
    // The prison statues stand near the tile the player uses them from.
    if row.kind == "crystal_only" && appearance.is_some() {
        at = None;
    }
    let tiles = client
        .session_mut()
        .world_map_snapshot()
        .ok_or("expected a world map, absent")?
        .tiles;
    let mut found = Vec::new();
    for shown in &tiles {
        let place = tile(shown.position)?;
        if at.is_some_and(|at| at != place) || (at.is_none() && !within(place, row.from, 2)) {
            continue;
        }
        let base = atlas.world.base().tile(place.x, place.y, place.floor);
        for item in &shown.items {
            let MapOrigin::BaseOrdinal {
                ordinal: number,
                object_revision,
            } = item.origin
            else {
                continue;
            };
            // The bundle holds the original appearance; an open door shows another one.
            let original = base.and_then(|base| base.appearance(number));
            if ordinal.is_none_or(|wanted| wanted == number)
                && appearance
                    .is_none_or(|wanted| original == Some(wanted) || item.appearance_id == wanted)
                && unique.is_none_or(|wanted| {
                    base.and_then(|base| base.unique(number))
                        .is_some_and(|entry| u64::from(entry.unique) == u64::from(wanted))
                })
                && action.is_none_or(|wanted| {
                    crate::map::view::placement_key(place, number)
                        .and_then(|key| atlas.world.facts().action_at(key))
                        .is_some_and(|action| u32::from(action) == wanted)
                })
            {
                found.push((place, number, item.appearance_id, object_revision));
            }
        }
    }
    // Without a selector the player uses what lies on top.
    found.last().copied().ok_or_else(|| {
        format!(
            "expected an object at {:?} selector {:?}, absent from the shown map",
            row.from, row.selector
        )
        .into()
    })
}

/// Use the object of the row, with its tool where it has one.
async fn use_object(
    atlas: &Atlas,
    client: &mut Client,
    row: &Row,
    seen: &mut Seen,
) -> TestResult<String> {
    let (at, ordinal, appearance, revision) = object(atlas, client, row)?;
    let target = full_row_m08::target(
        atlas.world,
        full_row_m08::Object {
            at,
            ordinal,
            appearance,
        },
        revision,
    )?;
    let tool = row.seeds.iter().find_map(|seed| match *seed {
        Seed::Tool(id, _) => Some(id),
        _ => None,
    });
    let (target, use_with_map_item) = match tool {
        None => (UseTarget::WorldObject(target), None),
        Some(id) => (
            UseTarget::Item(full_row_w19b::handle(client, id)?),
            Some(MapUseTarget::Object(target)),
        ),
    };
    let payload = encode_item_use_intent(&UseIntent {
        target,
        use_with: None,
        use_with_map_item,
        use_with_position: None,
    })
    .map_err(|error| format!("use intent: {error:?}"))?;
    let answer = character_prep::use_payload_unless_busy(client, &payload).await?;
    if let Ok((_, Some(detail))) =
        oteryn_protocol_oteryn::refusal_detail::split_refusal_detail(&answer.payload)
    {
        seen.answered(detail.reference_message());
    }
    Ok(format!("use of {appearance} answered {:?}", answer.status))
}

/// The tested step or use. Returns what the server answered.
async fn act(
    atlas: &Atlas,
    client: &mut Client,
    row: &Row,
    direction: StepDirection,
    seen: &mut Seen,
) -> TestResult<String> {
    if row.trigger == Trigger::Use {
        return use_object(atlas, client, row, seen).await;
    }
    let answer = client.step_retrying(direction).await?;
    if let Some(gate) = answer.gate_message_id {
        seen.answered(format!("gate message {gate}"));
    }
    Ok(format!("step answered {:?}", answer.disposition))
}

/// Record until the player stands on the tile, or the time is over.
pub(super) async fn arrive(
    client: &mut Client,
    seen: &mut Seen,
    at: TilePos,
) -> TestResult<TilePos> {
    let until = tokio::time::Instant::now() + ARRIVAL;
    loop {
        let events = client.take_events();
        seen.note(&events);
        let now = here(client)?;
        if now == at || tokio::time::Instant::now() >= until {
            return Ok(now);
        }
        client.service_liveness(Duration::from_millis(50)).await?;
    }
}

/// The expected effects that none of the players saw.
fn unseen(
    row: &Row,
    cues: &[(&'static str, u32)],
    stand: TilePos,
    records: &[&Seen],
) -> Vec<String> {
    cues.iter()
        .filter_map(|&(place, effect)| {
            let at = match place {
                "from" => row.from,
                "to" => row.to,
                _ => stand,
            };
            let shown = records.iter().any(|seen| {
                seen.effects
                    .iter()
                    .any(|&(position, id)| id == effect && tile(position).ok() == Some(at))
            });
            (!shown).then(|| format!("effect {effect} at {place} {at:?} not shown"))
        })
        .collect()
}

fn shown(seen: &Seen) -> String {
    let effects: Vec<_> = seen
        .effects
        .iter()
        .filter_map(|&(at, id)| Some((tile(at).ok()?, id)))
        .collect();
    format!("texts {:?} effects {effects:?}", seen.texts)
}

fn verdict_of(row: &Row, faults: &[String], context: &str) -> TestResult {
    if faults.is_empty() {
        return Ok(());
    }
    Err(format!(
        "{} {:?} from {:?} to {:?}: {}; {context}; oracle: {}",
        row.id,
        row.trigger,
        row.from,
        row.to,
        faults.join("; "),
        row.oracle
    )
    .into())
}

/// The prepared player goes through, a second player at the origin looks on, and the player
/// returns where the world has a way back.
async fn accepted(clients: &SeamClients<'_>, atlas: &Atlas, row: &Row) -> TestResult {
    let (stand, direction) = atlas.stand(row)?;
    wait_character_released(clients, WALKER).await?;
    remember(clients, atlas, row).await?;
    // The second player must not stand on the one free tile or on the way.
    let spot = character_prep::nearby_start(atlas.world, row.from, |at| {
        at != stand && at != row.from && atlas.clear(at) && atlas.may_leave(at)
    });
    let mut witness = match spot {
        Some(at) => Some(enter(clients, WITNESS, at, "second player at the teleport").await?),
        None => None,
    };
    let walker = match &mut witness {
        Some(parked) => {
            full_e2ef4::keep_alive(parked, equipped(clients, atlas, row, stand, true)).await
        }
        None => equipped(clients, atlas, row, stand, true).await,
    };
    let mut walker = match walker {
        Ok(walker) => walker,
        Err(error) => {
            if let Some(witness) = witness {
                leave(atlas, witness).await;
            }
            return Err(format!("{} at {:?}, preparation: {error}", row.id, row.from).into());
        }
    };
    let result = Box::pin(pass(
        atlas,
        row,
        (stand, direction),
        &mut walker,
        witness.as_mut(),
    ))
    .await;
    leave(atlas, walker).await;
    if let Some(witness) = witness {
        leave(atlas, witness).await;
    }
    result
}

async fn pass(
    atlas: &Atlas,
    row: &Row,
    (stand, direction): (TilePos, StepDirection),
    walker: &mut Client,
    mut witness: Option<&mut Client>,
) -> TestResult {
    let mut faults = Vec::new();
    let mut other = Seen::default();
    if let Some(witness) = &mut witness {
        witness.service_liveness(Duration::from_millis(200)).await?;
        other = Seen::start(witness);
        if !players(witness).contains(&stand) {
            faults.push(format!("the second player does not see him at {stand:?}"));
        }
    }
    let mut seen = Seen::start(walker);
    let answer = act(atlas, walker, row, direction, &mut seen).await?;
    let landed = arrive(walker, &mut seen, row.to).await?;
    seen.watch(walker, SHOWN).await?;
    if let Some(witness) = &mut witness {
        other.watch(witness, SHOWN).await?;
        let left = players(witness);
        for place in [stand, row.from] {
            if place != row.to && left.contains(&place) {
                faults.push(format!("the second player still sees him at {place:?}"));
            }
        }
    } else if row.effects.iter().any(|(place, _)| *place != "to") {
        faults.push("no free tile for a second player, origin effect unseen".to_owned());
    }
    if landed != row.to {
        faults.push(format!("expected landing {:?}, actual {landed:?}", row.to));
    }
    faults.extend(unseen(row, &row.effects, stand, &[&seen, &other]));
    if landed == row.to
        && let Some((trigger, landing)) = row.back
        && let Err(error) = back(atlas, walker, trigger, landing).await
    {
        faults.push(format!("way back: {error}"));
    }
    verdict_of(
        row,
        &faults,
        &format!(
            "from {stand:?} {answer}; player {}; second player {}",
            shown(&seen),
            shown(&other)
        ),
    )
}

async fn back(
    atlas: &Atlas,
    client: &mut Client,
    trigger: TilePos,
    landing: TilePos,
) -> TestResult {
    let path = route_avoiding(
        atlas.world,
        here(client)?,
        |at| {
            at != trigger
                && atlas.clear(at)
                && at.floor == trigger.floor
                && at.x.abs_diff(trigger.x) + at.y.abs_diff(trigger.y) == 1
        },
        |next| atlas.clear(next),
    )
    .ok_or_else(|| format!("no walk from {:?} to {trigger:?}", here(client)))?;
    walk(client, atlas.world, &path).await?;
    let beside = here(client)?;
    let direction = SIDES
        .iter()
        .find(|&&(_, dx, dy)| town_actions::offset(beside, dx, dy) == Some(trigger))
        .map(|&(direction, _, _)| direction)
        .ok_or_else(|| format!("expected a tile beside {trigger:?}, actual {beside:?}"))?;
    let mut seen = Seen::start(client);
    let answer = client.step_retrying(direction).await?;
    let landed = arrive(client, &mut seen, landing).await?;
    require(
        landed == landing,
        (
            "through",
            trigger,
            "expected landing",
            landing,
            "actual",
            landed,
            answer.disposition,
        ),
    )
}

/// The new character is sent back, told why, and stays where Crystal puts him.
async fn refused(clients: &SeamClients<'_>, atlas: &Atlas, row: &Row) -> TestResult {
    let (stand, direction) = atlas.stand(row)?;
    let expected = match row.refuse_to {
        "stand" => stand,
        "from" => row.from,
        place => point(place)?,
    };
    let mut client = equipped(clients, atlas, row, stand, false).await?;
    let result: TestResult = async {
        let mut seen = Seen::start(&mut client);
        let answer = act(atlas, &mut client, row, direction, &mut seen).await?;
        // A refused player may not move at all, so there is nothing to wait for but the time.
        seen.watch(&mut client, SHOWN).await?;
        let stands = arrive(&mut client, &mut seen, expected).await?;
        let mut faults = Vec::new();
        if stands != expected {
            faults.push(format!(
                "expected to stay at {expected:?}, actual {stands:?}"
            ));
        }
        if !row.refuse_text.is_empty()
            && !seen.texts.iter().any(|(_, text)| text == row.refuse_text)
        {
            faults.push(format!("expected text {:?}, not shown", row.refuse_text));
        }
        faults.extend(unseen(row, &row.refuse_effects, stand, &[&seen]));
        verdict_of(
            row,
            &faults,
            &format!(
                "refusal from {stand:?} unmet {:?} {answer}; {}",
                atlas.unmet(row)?,
                shown(&seen)
            ),
        )
    }
    .await;
    leave(atlas, client).await;
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn qualification_a32_table_is_complete() -> TestResult {
        let rows = rows()?;
        assert_eq!(rows.iter().filter(|row| row.kind == "map").count(), 886);
        assert_eq!(
            rows.iter().filter(|row| row.kind == "crystal_only").count(),
            30
        );
        let names: BTreeSet<_> = rows.iter().map(|row| row.id).collect();
        assert_eq!(names.len(), rows.len());
        Ok(())
    }
}
