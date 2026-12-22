//! Quest journeys as data: `tools/content-schema/quest-authoring/journeys/<name>.json`.
//! This file reads the documents and refuses the ones that would prove too little; the
//! runner is `quest_journey_runner_fixtures`.
#![allow(
    dead_code,
    reason = "the document tests are mounted in only their PostgreSQL shard"
)]

use super::TestResult;
use super::fixture::{debug, id};
use crate::content::ContentActivationController;
use crate::content::world_reward_claims::REWARD_CLAIM_SHARDS;
use crate::map::overlay::TilePos;
use crate::map::view::placement_of;
use oteryn_gameplay_quests::quest::QuestStateCatalogue;
use oteryn_gameplay_quests::quest::authored_bindings::{
    Trigger as BoundTrigger, compiled_quest_documents,
};
use oteryn_gameplay_quests::quest::death_objectives;
use oteryn_gameplay_quests::quest::native_kills;
use oteryn_gameplay_quests::quest::reward_callbacks::{self, ItemReward, RewardCallback};
use oteryn_gameplay_quests::quest::world_callbacks::{self, Callback, Position, Storage, Trigger};
use oteryn_protocol_oteryn::npc_service::NpcIntentDisposition;
use oteryn_protocol_oteryn::world_object::UseDisposition;
use oteryn_protocol_oteryn::world_spatial::{StepDirection, StepDisposition};
use serde::Deserialize;
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;

pub(super) const DIRECTORY: &str = "tools/content-schema/quest-authoring/journeys";
/// Fixed: changing it moves every document to another test.
pub(super) const SLICES: u32 = 32;
/// Documents of one slice share its nextest timeout.
const SLICE_LIMIT: usize = 4;
/// Source features of a reward-only quest that move the player or give the reward. Any other
/// one names a part of the quest that comes before its claims.
const CLAIM_FEATURES: [&str; 5] = [
    "reward_claim",
    "teleport",
    "trigger_step",
    "trigger_use",
    "world_object",
];
/// Words before the last ones of a talk. With the greeting these are the four intents that the
/// server takes in one second.
const OPENING_LIMIT: usize = 2;
/// The level of the fixture Character when the document states none.
const FIXTURE_LEVEL: u64 = 1;
const KINDS: [&str; 10] = [
    "step", "walk", "use", "take", "key", "claim", "talk", "kill", "seed", "travel",
];

pub(super) type Tracks = BTreeMap<String, i64>;

pub(super) struct Document {
    pub(super) name: String,
    pub(super) quest: String,
    /// `coverage: journey`; false is a `slice`, which proves a part of the quest.
    pub(super) journey: bool,
    /// The level that the Character reaches before the start.
    pub(super) level: Option<u32>,
    /// From the quest, not from the document: a premium quest has a premium Character.
    pub(super) premium: bool,
    pub(super) start: Position,
    sites: Vec<(u16, u16)>,
    npcs: BTreeMap<String, Position>,
    /// Items from outside the quest that the Character has before the start.
    pub(super) carries: Vec<Gift>,
    pub(super) steps: Vec<Step>,
    pub(super) completes: bool,
    pub(super) tracks: Tracks,
    /// The line that answers the last talk once more, for an NPC that does not refuse it.
    pub(super) again: Option<String>,
}

pub(super) struct Step {
    /// The kind and its value, as the failure report prints them.
    pub(super) label: String,
    pub(super) action: Action,
    pub(super) at: Option<Position>,
    pub(super) tracks: Option<Tracks>,
    pub(super) completed: Option<bool>,
    pub(super) gives: Vec<Gift>,
    /// Items that leave the backpack.
    pub(super) takes: Vec<Gift>,
}

/// Words that open the topic of the next ones, and the line that answers them.
#[derive(Clone, Debug, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub(super) struct Opening {
    pub(super) say: String,
    pub(super) reply: String,
}

pub(super) enum Action {
    Step(StepDirection, StepDisposition),
    Walk(Position, u16),
    Use(Position, u8, UseDisposition),
    /// Move the map item of `gives` from this cell to the backpack.
    Take(Position),
    Key(Position, u16),
    Claim(Position, u8),
    Talk {
        npc: String,
        after: Vec<Opening>,
        text: String,
        expected: NpcIntentDisposition,
        reply: String,
    },
    /// Defeat this creature so many times beside the player.
    Kill(String, u16),
    Seed(Tracks),
    Travel(Position),
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq, Eq, PartialOrd, Ord)]
#[serde(deny_unknown_fields)]
pub(super) struct Gift {
    pub(super) item: String,
    pub(super) quantity: i64,
    #[serde(default)]
    pub(super) contents: Vec<Gift>,
    pub(super) fluid: Option<i64>,
    pub(super) charges: Option<i64>,
    pub(super) text: Option<String>,
    pub(super) key: Option<i64>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct File {
    schema: u32,
    quest: String,
    coverage: Coverage,
    scope: String,
    level: Option<u32>,
    /// Content floors: ground is -7 and one below is -8.
    start: Position,
    #[serde(default)]
    sites: Vec<(u16, u16)>,
    #[serde(default)]
    npcs: BTreeMap<String, Position>,
    #[serde(default)]
    carries: Vec<Gift>,
    steps: Vec<Value>,
    end: End,
}

#[derive(Deserialize, PartialEq)]
#[serde(rename_all = "lowercase")]
enum Coverage {
    Journey,
    Slice,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct End {
    completes: bool,
    tracks: Tracks,
    again: Option<String>,
}

#[derive(Default, Deserialize, PartialEq)]
#[serde(default, deny_unknown_fields)]
struct Fields {
    step: Option<String>,
    walk: Option<Position>,
    #[serde(rename = "use")]
    used: Option<Position>,
    take: Option<Position>,
    key: Option<Position>,
    claim: Option<Position>,
    talk: Option<String>,
    kill: Option<String>,
    count: Option<u16>,
    seed: Option<Tracks>,
    travel: Option<Position>,
    expect: Option<String>,
    reach: Option<u16>,
    ordinal: Option<u8>,
    number: Option<u16>,
    npc: Option<String>,
    after: Option<Vec<Opening>>,
    reply: Option<String>,
    at: Option<Position>,
    tracks: Option<Tracks>,
    completed: Option<bool>,
    gives: Vec<Gift>,
    takes: Vec<Gift>,
}

fn refused<T>(rule: u8, reason: impl std::fmt::Display) -> TestResult<T> {
    Err(format!("rule {rule}: {reason}").into())
}

fn parsed<T: serde::de::DeserializeOwned>(value: &Value) -> TestResult<T> {
    T::deserialize(value).or_else(|error| refused(1, error))
}

fn direction(name: &str) -> Option<StepDirection> {
    Some(match name {
        "north" => StepDirection::North,
        "east" => StepDirection::East,
        "south" => StepDirection::South,
        "west" => StepDirection::West,
        "northeast" => StepDirection::NorthEast,
        "southeast" => StepDirection::SouthEast,
        "southwest" => StepDirection::SouthWest,
        "northwest" => StepDirection::NorthWest,
        _ => return None,
    })
}

/// The action of a step. It takes its fields, so that a field of another kind stays behind.
fn action(fields: &mut Fields) -> Option<Action> {
    let expect = fields.expect.take();
    let expect = expect.as_deref();
    Some(if let Some(name) = fields.step.take() {
        let expected = match expect {
            None | Some("moved") => StepDisposition::Moved,
            Some("blocked") => StepDisposition::Blocked,
            Some(_) => return None,
        };
        Action::Step(direction(&name)?, expected)
    } else if let Some(cell) = fields.used.take() {
        let expected = match expect? {
            "committed" => UseDisposition::Committed,
            "locked" => UseDisposition::Locked,
            _ => return None,
        };
        Action::Use(cell, fields.ordinal.take()?, expected)
    } else if let Some(text) = fields.talk.take() {
        let expected = match expect? {
            "ok" => NpcIntentDisposition::Ok,
            "rejected" => NpcIntentDisposition::Rejected,
            _ => return None,
        };
        Action::Talk {
            npc: fields.npc.take()?,
            after: match fields.after.take() {
                Some(after) if (1..=OPENING_LIMIT).contains(&after.len()) => after,
                Some(_) => return None,
                None => Vec::new(),
            },
            text,
            expected,
            reply: fields.reply.take()?,
        }
    } else if expect.is_some() {
        return None;
    } else if let Some(cell) = fields.walk.take() {
        Action::Walk(cell, fields.reach.take()?)
    } else if let Some(cell) = fields.take.take() {
        Action::Take(cell)
    } else if let Some(cell) = fields.key.take() {
        Action::Key(cell, fields.number.take()?)
    } else if let Some(cell) = fields.claim.take() {
        Action::Claim(cell, fields.ordinal.take()?)
    } else if let Some(creature) = fields.kill.take() {
        Action::Kill(creature, fields.count.take().filter(|count| *count > 0)?)
    } else if let Some(tracks) = fields.seed.take() {
        Action::Seed(tracks)
    } else {
        Action::Travel(fields.travel.take()?)
    })
}

fn sort(gifts: &mut [Gift]) {
    for gift in gifts.iter_mut() {
        sort(&mut gift.contents);
    }
    gifts.sort();
}

fn step(value: &Value) -> TestResult<Step> {
    let mut fields: Fields = parsed(value)?;
    let action = action(&mut fields);
    let mut step = Step {
        label: KINDS
            .iter()
            .filter_map(|kind| Some(format!("{kind} {}", value.get(kind)?)))
            .collect(),
        action: match action {
            Some(action) => action,
            None => return refused(1, format!("{value} lacks a field or has a bad value")),
        },
        at: fields.at.take(),
        tracks: fields.tracks.take(),
        completed: fields.completed.take(),
        gives: std::mem::take(&mut fields.gives),
        takes: std::mem::take(&mut fields.takes),
    };
    if fields != Fields::default() {
        return refused(1, format!("{value} mixes the fields of several kinds"));
    }
    sort(&mut step.gives);
    sort(&mut step.takes);
    Ok(step)
}

pub(super) fn parse(name: &str, value: &Value) -> TestResult<Document> {
    let file: File = parsed(value)?;
    if file.schema != 1 || file.scope.is_empty() {
        return refused(1, "schema must be 1 and scope must be a sentence");
    }
    let document = Document {
        name: name.to_owned(),
        quest: file.quest,
        journey: file.coverage == Coverage::Journey,
        level: file.level,
        premium: false,
        start: file.start,
        sites: file.sites,
        npcs: file.npcs,
        carries: file.carries,
        steps: file
            .steps
            .iter()
            .map(step)
            .collect::<TestResult<Vec<_>>>()?,
        completes: file.end.completes,
        tracks: file.end.tracks,
        again: file.end.again,
    };
    if let Some(cell) = document
        .cells()
        .chain(document.npcs.values().copied())
        .find(|cell| !(-15..=0).contains(&cell.floor))
    {
        return refused(1, format!("{cell:?} is not a content floor"));
    }
    match document.steps.last() {
        None => refused(1, "steps must not be empty"),
        Some(last) if last.tracks.is_some() || last.completed.is_some() => refused(
            1,
            "end states the tracks and the completion of the last step",
        ),
        Some(last) if document.again.is_some() && !matches!(last.action, Action::Talk { .. }) => {
            refused(1, "only a last talk is answered again")
        }
        Some(_) => Ok(document),
    }
}

fn directory() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../..")
        .join(DIRECTORY)
}

/// Every document name, sorted. An empty or missing directory is an error.
pub(super) fn names() -> TestResult<Vec<String>> {
    let mut names = Vec::new();
    for entry in std::fs::read_dir(directory()).map_err(|error| format!("{DIRECTORY}: {error}"))? {
        let file = entry?.file_name();
        let file = file.to_string_lossy();
        let name = file
            .strip_suffix(".json")
            .ok_or_else(|| format!("{DIRECTORY}/{file} is not a journey document"))?;
        names.push(name.to_owned());
    }
    if names.is_empty() {
        return Err(format!("{DIRECTORY} has no journey documents").into());
    }
    names.sort();
    Ok(names)
}

fn read(name: &str) -> TestResult<Document> {
    let known = |byte: u8| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'_';
    if name.is_empty() || !name.bytes().all(known) {
        return Err("not a journey document name".into());
    }
    let bytes = std::fs::read(directory().join(format!("{name}.json")))?;
    let value: Value = serde_json::from_slice(&bytes)?;
    parse(name, &value)
}

/// The only way from a file to a document, so that nothing plays or counts one that
/// `validate` refuses. The error names every refused file.
fn validated(names: &[String]) -> TestResult<(Facts, Vec<Document>)> {
    let (facts, items) = (Facts::load()?, items()?);
    let mut found = Vec::new();
    let mut refusals = Vec::new();
    for name in names {
        let document = read(name).and_then(|mut document| {
            validate(&document, &facts, &items)?;
            document.premium = facts.premium(&document.quest);
            Ok(document)
        });
        match document {
            Ok(document) => found.push(document),
            Err(error) => refusals.push(format!("{DIRECTORY}/{name}.json: {error}")),
        }
    }
    if !refusals.is_empty() {
        return Err(refusals.join("\n").into());
    }
    check_set(&found)?;
    Ok((facts, found))
}

pub(super) fn load(name: &str) -> TestResult<Document> {
    let (_, mut documents) = validated(&[name.to_owned()])?;
    documents
        .pop()
        .ok_or_else(|| "no validated document".into())
}

pub(super) fn documents() -> TestResult<Vec<Document>> {
    let names = names()?;
    Ok(validated(&names)?.1)
}

/// FNV-1a of the file name, so that a new document moves no other one.
pub(super) fn slice_of(name: &str) -> u32 {
    let hash = name
        .bytes()
        .chain(*b".json")
        .fold(0x811c_9dc5_u32, |hash, byte| {
            (hash ^ u32::from(byte)).wrapping_mul(0x0100_0193)
        });
    hash % SLICES
}

pub(super) fn toward(from: Position, direction: StepDirection) -> Option<Position> {
    let (x, y) = match direction {
        StepDirection::North => (0, -1),
        StepDirection::East => (1, 0),
        StepDirection::South => (0, 1),
        StepDirection::West => (-1, 0),
        StepDirection::NorthEast => (1, -1),
        StepDirection::SouthEast => (1, 1),
        StepDirection::SouthWest => (-1, 1),
        StepDirection::NorthWest => (-1, -1),
    };
    Some(Position {
        x: from.x.checked_add_signed(x)?,
        y: from.y.checked_add_signed(y)?,
        floor: from.floor,
    })
}

pub(super) fn beside(left: Position, right: Position) -> bool {
    left.floor == right.floor && left.x.abs_diff(right.x) <= 1 && left.y.abs_diff(right.y) <= 1
}

impl Step {
    /// Where the player stands afterwards, as far as the document tells.
    pub(super) fn leaves(&self, from: Option<Position>) -> Option<Position> {
        self.at.or(match self.action {
            Action::Step(direction, StepDisposition::Moved) => {
                from.and_then(|from| toward(from, direction))
            }
            Action::Walk(to, 0) | Action::Travel(to) => Some(to),
            Action::Walk(..) => None,
            _ => from,
        })
    }
}

impl Document {
    fn cells(&self) -> impl Iterator<Item = Position> {
        let named = self.steps.iter().flat_map(|step| {
            let target = match step.action {
                Action::Walk(cell, _)
                | Action::Use(cell, ..)
                | Action::Take(cell)
                | Action::Key(cell, _)
                | Action::Claim(cell, _)
                | Action::Travel(cell) => Some(cell),
                Action::Step(..) | Action::Talk { .. } | Action::Kill(..) | Action::Seed(_) => None,
            };
            step.at.into_iter().chain(target)
        });
        std::iter::once(self.start).chain(named)
    }

    /// Map points whose surroundings the runner loads.
    pub(super) fn map_points(&self) -> TestResult<Vec<(u16, u16)>> {
        let mut points = self.sites.clone();
        points.extend(self.cells().map(|cell| (cell.x, cell.y)));
        for npc in self.talks_to() {
            let cell = self.npc_cell(npc)?;
            points.push((cell.x, cell.y));
        }
        Ok(points)
    }

    pub(super) fn talks_to(&self) -> BTreeSet<&str> {
        self.steps
            .iter()
            .filter_map(|step| match &step.action {
                Action::Talk { npc, .. } => Some(npc.as_str()),
                _ => None,
            })
            .collect()
    }

    /// The published cell. A document may place an NPC only when the World does not.
    pub(super) fn npc_cell(&self, npc: &str) -> TestResult<Position> {
        let published = super::npc_placement_fixtures::published(npc)?;
        match (self.npcs.get(npc), published) {
            (Some(cell), None) => Ok(*cell),
            (None, Some(placement)) => published_cell(&placement["cell"], "floor"),
            (Some(_), Some(_)) => refused(1, format!("{npc} has a published cell")),
            (None, None) => refused(1, format!("{npc} has no cell")),
        }
    }
}

/// World content counts the floors downwards.
fn published_cell(cell: &Value, floor: &str) -> TestResult<Position> {
    let part = |key: &str| cell[key].as_i64().ok_or("published cell");
    Ok(Position {
        x: u16::try_from(part("x")?)?,
        y: u16::try_from(part("y")?)?,
        floor: i8::try_from(-part(floor)?)?,
    })
}

/// Every item that a reward callback of a quest hands out.
fn reward_items(reward: &ItemReward) -> impl Iterator<Item = &str> {
    std::iter::once(reward.item.as_str()).chain(
        reward
            .contents
            .iter()
            .chain(&reward.backpack_outputs)
            .chain(&reward.additional)
            .map(|item| item.item.as_str()),
    )
}

struct Definition {
    claims: Vec<String>,
    /// The source has only the way to the claims and the claims.
    claim_only: bool,
    min_level: u64,
    premium: bool,
}

fn definitions() -> TestResult<BTreeMap<String, Definition>> {
    let mut found = BTreeMap::new();
    for (path, shard) in compiled_quest_documents() {
        let shard: Value = serde_json::from_str(shard)?;
        for record in shard["records"].as_array().ok_or("quest records")? {
            let definition = &record["definition"];
            let quest = definition["identity"]["key"]
                .as_str()
                .ok_or_else(|| format!("{path}: quest key"))?;
            let claims = definition["claims"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|claim| claim["key"].as_str().map(str::to_owned))
                .collect();
            let claim_only = definition["kind"] == "reward_only"
                && definition["reported_source_readiness"]["features"]
                    .as_array()
                    .is_some_and(|features| {
                        features.iter().all(|feature| {
                            feature
                                .as_str()
                                .is_some_and(|feature| CLAIM_FEATURES.contains(&feature))
                        })
                    });
            let requirements = &definition["requirements"];
            found.insert(
                quest.to_owned(),
                Definition {
                    claims,
                    claim_only,
                    min_level: requirements["min_level"].as_u64().unwrap_or(0),
                    premium: requirements["premium"] == true,
                },
            );
        }
    }
    Ok(found)
}

/// A counter of a quest that goes up with each defeated creature.
struct Kill {
    transition: String,
    quest: String,
    creature: String,
    goal: i64,
}

fn kills(catalogue: &QuestStateCatalogue) -> TestResult<Vec<Kill>> {
    let mut found = Vec::new();
    for own in death_objectives::load()? {
        found.push(Kill {
            transition: own.key.clone(),
            quest: own.quest.clone(),
            creature: own.creature.clone(),
            goal: i64::from(own.required),
        });
    }
    for own in native_kills::COUNTERS {
        found.push(Kill {
            transition: own.transition.to_owned(),
            quest: own.quest.to_owned(),
            creature: own.creature.to_owned(),
            goal: own.maximum,
        });
    }
    for quest in catalogue
        .authored_bindings()
        .into_iter()
        .flat_map(|own| &own.quests)
    {
        for stage in &quest.stages {
            if let BoundTrigger::Kill { counter } = &stage.trigger {
                found.push(Kill {
                    transition: counter.key.clone(),
                    quest: quest.quest.clone(),
                    creature: counter.creature.clone(),
                    goal: counter.maximum - counter.minimum,
                });
            }
        }
    }
    Ok(found)
}

/// The composed quest content that the documents are compared with.
pub(super) struct Facts {
    pub(super) catalogue: Arc<QuestStateCatalogue>,
    pub(super) world: Vec<Callback>,
    pub(super) dialogue: Vec<RewardCallback>,
    definitions: BTreeMap<String, Definition>,
    /// Interchangeable claims, one list per group.
    alternatives: Vec<BTreeSet<String>>,
    /// Reward claim, source cell and, when the source has one, stack ordinal.
    claims: Vec<(String, Position, Option<u8>)>,
    /// Reward claim and one item of its reward.
    claim_items: Vec<(String, String)>,
    kills: Vec<Kill>,
}

/// A callback that writes quest state, for the entry rules.
pub(super) struct Writer<'a> {
    pub(super) key: &'a str,
    pub(super) storage: &'a [Storage],
    pub(super) completes: bool,
}

pub(super) fn uses(callback: &Callback, cell: Position, ordinal: u8) -> bool {
    let selector = &callback.selector;
    callback.trigger == Trigger::Use
        && (selector
            .native
            .as_ref()
            .is_some_and(|native| native.position == cell && native.ordinal == ordinal)
            || selector.position.is_some()
                && selector.matches_position(cell)
                && selector.ordinal.is_none_or(|own| own == u16::from(ordinal)))
}

pub(super) fn enters(callback: &Callback, cell: Position) -> bool {
    let selector = &callback.selector;
    callback.trigger == Trigger::StepIn
        && (selector
            .native
            .as_ref()
            .is_some_and(|native| native.position == cell)
            || selector.position.is_some() && selector.matches_position(cell))
}

impl Facts {
    pub(super) fn load() -> TestResult<Self> {
        let catalogue = super::quest_container_chests_fixtures::embedded_catalogue()?;
        let mut claims = Vec::new();
        let mut claim_items = Vec::new();
        for shard in REWARD_CLAIM_SHARDS {
            let shard: Value = serde_json::from_str(shard)?;
            for record in shard["records"].as_array().ok_or("claim records")? {
                let definition = &record["definition"];
                let key = definition["identity"]["key"].as_str().ok_or("claim key")?;
                for placement in definition["placements"].as_array().into_iter().flatten() {
                    let source = &placement["source_binding"];
                    let cell = published_cell(&source["project_position"], "z")?;
                    let ordinal = match source["native_entry_ordinal"].as_u64() {
                        Some(ordinal) => Some(u8::try_from(ordinal)?),
                        None => None,
                    };
                    claims.push((key.to_owned(), cell, ordinal));
                    let mut parts = vec![&placement["reward"]];
                    while let Some(part) = parts.pop() {
                        if part["family"] == "Item" {
                            let item = part["key"].as_str().ok_or("claim item")?;
                            claim_items.push((key.to_owned(), item.to_owned()));
                        }
                        parts.extend(part.as_array().into_iter().flatten());
                        parts.extend(part.as_object().into_iter().flat_map(|own| own.values()));
                    }
                }
            }
        }
        let path = directory().join("../../../../content/quests/claim-sets.json");
        let sets: BTreeMap<String, Value> = serde_json::from_slice(&std::fs::read(path)?)?;
        let alternatives = sets
            .values()
            .flat_map(|set| set["groups"].as_array().into_iter().flatten())
            .map(|group| {
                group
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(Value::as_str)
                    .map(|claim| format!("oteryn:reward-claim.{}", claim.replace('/', ".")))
                    .collect()
            })
            .collect();
        Ok(Self {
            world: world_callbacks::load_for(&catalogue)?,
            dialogue: reward_callbacks::load_for(&catalogue)?,
            kills: kills(&catalogue)?,
            catalogue,
            definitions: definitions()?,
            alternatives,
            claims,
            claim_items,
        })
    }

    /// Whether `claim` is a reward of `quest`.
    pub(super) fn owns(&self, quest: &str, claim: &str) -> bool {
        self.definitions
            .get(quest)
            .is_some_and(|definition| definition.claims.iter().any(|own| own == claim))
            || self.dialogue.iter().any(|callback| {
                callback.quest == quest
                    && callback
                        .world_claim
                        .as_ref()
                        .is_some_and(|binding| binding.key == claim)
            })
    }

    /// Whether the quest or one of its callbacks requires Premium.
    fn premium(&self, quest: &str) -> bool {
        self.definitions
            .get(quest)
            .is_some_and(|definition| definition.premium)
            || self.world.iter().any(|callback| {
                callback.quest == quest
                    && (callback.requires_premium
                        || callback.premium_required
                        || callback.admission.as_ref().is_some_and(|own| own.premium)
                        || callback
                            .requirements
                            .as_ref()
                            .is_some_and(|own| own.premium))
            })
            || self.dialogue.iter().any(|callback| {
                callback.quest == quest
                    && (callback.requires_premium
                        || callback
                            .requirements
                            .as_ref()
                            .is_some_and(|own| own.premium))
            })
    }

    /// Whether something writes progress of `quest` before its rewards. A quest without such
    /// an entry is only the way to its claims: its source says so, or a reward completes it.
    /// Content that a step cannot run, such as a kill or a shovel, still counts: its track is
    /// declared.
    pub(super) fn has_entry(&self, quest: &str) -> bool {
        let ends_at_reward = self.world.iter().any(|callback| {
            callback.quest == quest && callback.completes && callback.item_reward().is_some()
        });
        !ends_at_reward
            && self
                .definitions
                .get(quest)
                .is_none_or(|definition| !definition.claim_only)
            || self.dialogue.iter().any(|callback| callback.quest == quest)
            || self.world.iter().any(|callback| {
                callback.quest == quest
                    && callback.has_state_writes()
                    && callback.item_reward().is_none()
            })
            || self
                .catalogue
                .declared_tracks()
                .any(|track| track.quest == quest && !self.marks_reward(quest, &track.key))
    }

    /// Whether only a reward of `quest` writes `track`.
    fn marks_reward(&self, quest: &str, track: &str) -> bool {
        track
            .strip_prefix("oteryn:quest-progress/")
            .and_then(|track| track.strip_suffix("/claimed"))
            .is_some_and(|claim| {
                let claim = format!("oteryn:reward-claim.{}", claim.replace('/', "."));
                self.owns(quest, &claim)
            })
            || self.world.iter().any(|callback| {
                callback.quest == quest
                    && callback.item_reward().is_some()
                    && callback.storage.iter().any(|state| state.track == track)
            })
    }

    /// The items that a callback of `quest` asks the player for, each with the map object
    /// that it must come from when the source names one.
    fn demands(&self, quest: &str) -> Vec<(&str, Option<u64>)> {
        let mut found = Vec::new();
        for callback in self.world.iter().filter(|own| own.quest == quest) {
            for asked in &callback.offerings {
                found.push((asked.item.as_str(), None));
            }
            for asked in &callback.present {
                found.push((asked.item.as_str(), None));
            }
            if let Some(tool) = &callback.item_on_target {
                found.push((tool.item.as_str(), None));
            }
            if let Some(needs) = &callback.requirements {
                for asked in &needs.owned_items {
                    found.push((asked.item.as_str(), asked.map_source));
                }
            }
        }
        for callback in self.dialogue.iter().filter(|own| own.quest == quest) {
            for asked in callback.take.iter().chain(&callback.present) {
                found.push((asked.item.as_str(), None));
            }
            if let Some(needs) = &callback.requirements {
                for asked in &needs.owned_items {
                    found.push((asked.item.as_str(), asked.map_source));
                }
            }
        }
        found
    }

    /// Whether `item` is part of a reward of `quest`.
    fn rewards_with(&self, quest: &str, item: &str) -> bool {
        let hands_out = |reward: &Option<ItemReward>| {
            reward
                .as_ref()
                .is_some_and(|reward| reward_items(reward).any(|own| own == item))
        };
        self.claim_items
            .iter()
            .any(|(claim, own)| own == item && self.owns(quest, claim))
            || self
                .world
                .iter()
                .any(|callback| callback.quest == quest && hands_out(callback.item_reward()))
            || self.dialogue.iter().any(|callback| {
                callback.quest == quest
                    && (hands_out(&callback.give)
                        || callback
                            .weighted_rewards
                            .iter()
                            .any(|own| reward_items(&own.reward).any(|own| own == item)))
            })
    }

    /// Whether the callbacks of one step are everything that writes progress of `quest`, and
    /// complete it.
    fn is_whole(&self, quest: &str, writers: &[Writer<'_>]) -> bool {
        let known = |key: &str| writers.iter().any(|writer| writer.key == key);
        writers.iter().any(|writer| writer.completes)
            && self
                .world
                .iter()
                .filter(|callback| callback.quest == quest && callback.has_state_writes())
                .all(|callback| known(&callback.key))
            && self
                .dialogue
                .iter()
                .filter(|callback| {
                    callback.quest == quest
                        && callback
                            .storage
                            .iter()
                            .any(|state| !state.preserve && !state.read_only)
                })
                .all(|callback| known(&callback.key))
            && self
                .catalogue
                .declared_tracks()
                .filter(|track| track.quest == quest)
                .all(|track| {
                    writers
                        .iter()
                        .any(|writer| writer.storage.iter().any(|state| state.track == track.key))
                })
    }

    /// Whether the last step completes the quest, by the callback that it runs.
    fn completes_at(&self, document: &Document) -> bool {
        let Some((last, before)) = document.steps.split_last() else {
            return false;
        };
        // A later step can give the place back after one that leaves it unknown.
        let mut from = Some(document.start);
        for step in before {
            from = step.leaves(from);
        }
        // The runner does the step again from the same place, so it must not move the player.
        document.completes
            && last.at.is_none()
            && self
                .entries(&document.quest, last, from)
                .iter()
                .any(|writer| writer.completes)
    }

    /// Whether the quest or one of its callbacks requires exactly `level`.
    fn requires_level(&self, quest: &str, level: u32) -> bool {
        self.definitions
            .get(quest)
            .is_some_and(|definition| definition.min_level == u64::from(level))
            || self
                .world
                .iter()
                .any(|callback| callback.quest == quest && callback.minimum_level == Some(level))
            || self
                .dialogue
                .iter()
                .any(|callback| callback.quest == quest && callback.minimum_level == Some(level))
    }

    /// The rewarding USE callback of `quest` at one object.
    pub(super) fn reward_use(&self, quest: &str, cell: Position, ordinal: u8) -> Option<&Callback> {
        self.world.iter().find(|callback| {
            callback.quest == quest
                && callback.item_reward().is_some()
                && uses(callback, cell, ordinal)
        })
    }

    /// The rewards of `quest` at one object, by their source placement.
    fn rewards(&self, quest: &str, cell: Position, ordinal: u8) -> Vec<&str> {
        self.claims
            .iter()
            .filter(|(claim, at, own)| {
                *at == cell && own.is_none_or(|own| own == ordinal) && self.owns(quest, claim)
            })
            .map(|(claim, ..)| claim.as_str())
            .chain(
                self.reward_use(quest, cell, ordinal)
                    .map(|callback| callback.key.as_str()),
            )
            .collect()
    }

    fn answers<'a>(
        &'a self,
        quest: &'a str,
        npc: &'a str,
        text: &'a str,
    ) -> impl Iterator<Item = &'a RewardCallback> {
        self.dialogue.iter().filter(move |callback| {
            callback.quest == quest
                && callback.npc == npc
                && callback.carried_item.is_none()
                && callback.world_claim.is_none()
                && callback.keywords.iter().any(|word| word == text)
        })
    }

    /// The state-writing callbacks of `quest` that `step` runs from `from`.
    pub(super) fn entries(
        &self,
        quest: &str,
        step: &Step,
        from: Option<Position>,
    ) -> Vec<Writer<'_>> {
        let world = |runs: &dyn Fn(&Callback) -> bool| -> Vec<Writer<'_>> {
            self.world
                .iter()
                .filter(|callback| {
                    callback.quest == quest
                        && callback.has_state_writes()
                        && callback.item_reward().is_none()
                        && runs(callback)
                })
                .map(|callback| Writer {
                    key: &callback.key,
                    storage: &callback.storage,
                    completes: callback.completes,
                })
                .collect()
        };
        match &step.action {
            Action::Step(direction, StepDisposition::Moved) => {
                let cells = [from.and_then(|from| toward(from, *direction)), step.at];
                world(&|callback| cells.iter().flatten().any(|cell| enters(callback, *cell)))
            }
            // A walk is known to enter only the exact cell that it names.
            Action::Walk(to, 0) => world(&|callback| enters(callback, *to)),
            Action::Use(cell, ordinal, UseDisposition::Committed) => {
                world(&|callback| uses(callback, *cell, *ordinal))
            }
            Action::Talk {
                npc,
                text,
                expected: NpcIntentDisposition::Ok,
                ..
            } => self
                .dialogue
                .iter()
                .filter(|callback| {
                    callback.quest == quest
                        && callback.npc == *npc
                        && callback.keywords.contains(text)
                        && callback
                            .storage
                            .iter()
                            .any(|state| !state.preserve && !state.read_only)
                })
                .map(|callback| Writer {
                    key: &callback.key,
                    storage: &callback.storage,
                    completes: callback.completes,
                })
                .collect(),
            _ => Vec::new(),
        }
    }

    /// Whether `action` may write the receipt of `transition`.
    pub(super) fn may_write(&self, quest: &str, action: &Action, transition: &str) -> bool {
        let world = |runs: &dyn Fn(&Callback) -> bool| {
            self.world.iter().any(|callback| {
                callback.quest == quest && callback.key == transition && runs(callback)
            })
        };
        match action {
            Action::Step(..) | Action::Walk(..) => {
                world(&|callback| matches!(callback.trigger, Trigger::StepIn | Trigger::StepOut))
            }
            Action::Use(cell, ordinal, _) => world(&|callback| uses(callback, *cell, *ordinal)),
            Action::Talk { npc, text, .. } => self.dialogue.iter().any(|callback| {
                callback.quest == quest
                    && callback.key == transition
                    && callback.npc == *npc
                    && callback.keywords.contains(text)
            }),
            Action::Kill(creature, _) => self
                .counted(quest, creature)
                .any(|own| own.transition == transition),
            // The runner checks the claim itself.
            Action::Claim(..) => true,
            Action::Take(_) | Action::Key(..) | Action::Seed(_) | Action::Travel(_) => false,
        }
    }

    /// The counters of `quest` that a defeated `creature` can raise.
    fn counted<'a>(&'a self, quest: &'a str, creature: &'a str) -> impl Iterator<Item = &'a Kill> {
        self.kills
            .iter()
            .filter(move |own| own.quest == quest && own.creature == creature)
    }

    /// The cells where the player must not simply appear.
    fn is_goal(&self, quest: &str, cell: Position) -> bool {
        self.claims.iter().any(|(_, claim, _)| beside(*claim, cell))
            || self
                .world
                .iter()
                .filter(|callback| callback.quest == quest)
                .any(|callback| {
                    let selector = &callback.selector;
                    let mut own = selector
                        .position
                        .into_iter()
                        .chain(selector.position_aliases.iter().copied())
                        .chain(selector.native.as_ref().map(|native| native.position));
                    let reward = callback.item_reward().is_some();
                    own.any(|own| own == cell || reward && beside(own, cell))
                })
    }

    fn requires(&self, quest: &str, track: &str) -> bool {
        self.world
            .iter()
            .filter(|callback| callback.quest == quest)
            .any(|callback| callback.storage.iter().any(|state| state.track == track))
            || self
                .dialogue
                .iter()
                .filter(|callback| callback.quest == quest)
                .any(|callback| {
                    callback.requires.iter().any(|state| state.track == track)
                        || callback.storage.iter().any(|state| state.track == track)
                })
    }

    fn check_tracks(&self, quest: &str, tracks: &Tracks) -> TestResult {
        for track in tracks.keys() {
            if self
                .catalogue
                .track(track)
                .is_none_or(|own| own.quest != quest)
            {
                return refused(1, format!("{track} is not a track of {quest}"));
            }
        }
        Ok(())
    }
}

/// The admitted item definitions. Loading them takes most of the validation time.
pub(super) fn items() -> TestResult<ContentActivationController> {
    let world = crate::foundation::WorldId::decode(&id(42)).map_err(debug)?;
    let (content, _) =
        super::death_ml_loss_composed_fixtures::production_generation_with_pin(world, "content-1")?;
    Ok(content)
}

fn check_items(gifts: &[Gift], items: &ContentActivationController) -> TestResult {
    let index = items
        .active()
        .and_then(|active| active.native_gameplay())
        .and_then(|native| native.item_index())
        .ok_or("item index")?;
    for gift in gifts {
        if gift.quantity < 1 {
            return refused(1, format!("quantity of {}", gift.item));
        }
        if index
            .definition_ref("Item", &gift.item, "definition-r1")
            .is_none()
        {
            return refused(1, format!("unknown item {}", gift.item));
        }
        check_items(&gift.contents, items)?;
    }
    Ok(())
}

/// Refuse a document that could pass without proving its quest. The numbers are the rules
/// of the format; each has a bad document in `quest_journey_documents.rs`.
pub(super) fn validate(
    document: &Document,
    facts: &Facts,
    items: &ContentActivationController,
) -> TestResult {
    let quest = document.quest.as_str();
    let definition = facts.definitions.get(quest);
    // 1. Every name exists.
    let in_callbacks = facts.world.iter().any(|callback| callback.quest == quest)
        || facts
            .dialogue
            .iter()
            .any(|callback| callback.quest == quest);
    if definition.is_none() && (document.journey || !in_callbacks) {
        return refused(1, format!("{quest} has no definition"));
    }
    let speakers = document.talks_to();
    for npc in &speakers {
        if !facts.dialogue.iter().any(|callback| callback.npc == *npc) {
            return refused(1, format!("unknown NPC {npc}"));
        }
        document.npc_cell(npc)?;
    }
    if let Some(npc) = document
        .npcs
        .keys()
        .find(|npc| !speakers.contains(npc.as_str()))
    {
        return refused(1, format!("no step talks to {npc}"));
    }
    facts.check_tracks(quest, &document.tracks)?;
    check_items(&document.carries, items)?;
    for step in &document.steps {
        check_items(&step.gives, items)?;
        check_items(&step.takes, items)?;
        if let Some(tracks) = &step.tracks {
            facts.check_tracks(quest, tracks)?;
        }
    }
    // 2. The journey ends at its reward, its report or the callback that completes it.
    let reports = matches!(
        document.steps.last().map(|step| &step.action),
        Some(
            Action::Claim(..)
                | Action::Talk {
                    expected: NpcIntentDisposition::Ok,
                    ..
                }
        )
    );
    if !reports && !facts.completes_at(document) {
        return refused(
            2,
            "the last step must be a claim, a talk that expects ok, or a step, walk or use \
             whose callback completes the quest",
        );
    }
    // 7. Nothing of the quest itself is given for free.
    for step in &document.steps {
        match &step.action {
            Action::Seed(_) | Action::Travel(_) if document.journey => {
                return refused(7, format!("a journey has no {}", step.label));
            }
            Action::Seed(tracks) => {
                for (track, value) in tracks {
                    let foreign = facts.catalogue.track(track).is_some_and(|own| {
                        own.quest != quest && (own.min..=own.max).contains(value)
                    });
                    if !foreign || !facts.requires(quest, track) {
                        return refused(7, format!("{track}={value} cannot be seeded"));
                    }
                }
            }
            _ => {}
        }
    }
    for gift in &document.carries {
        let plain = Gift {
            item: gift.item.clone(),
            quantity: gift.quantity,
            ..Gift::default()
        };
        // An item that must come from one map object is taken there.
        let asked = facts
            .demands(quest)
            .into_iter()
            .any(|(item, source)| item == gift.item && source.is_none());
        if *gift != plain || !asked || facts.rewards_with(quest, &gift.item) {
            let item = &gift.item;
            return refused(7, format!("{item} cannot be carried before the start"));
        }
    }
    // 9 (one document), 8 and 3. Each claim is its own reward of this quest and states it.
    let mut objects = BTreeSet::new();
    let mut claimed = BTreeSet::<&str>::new();
    let mut earned = document.completes;
    for step in &document.steps {
        // A taken map item is found, not earned.
        earned |= !step.gives.is_empty() && !matches!(step.action, Action::Take(_));
        match &step.action {
            Action::Claim(cell, ordinal) => {
                if !objects.insert((*cell, *ordinal)) {
                    return refused(9, format!("{} appears twice", step.label));
                }
                if step.gives.is_empty() {
                    return refused(8, format!("{} states no gives", step.label));
                }
                let rewards = facts.rewards(quest, *cell, *ordinal);
                if rewards.is_empty() {
                    return refused(3, format!("{} is no reward of {quest}", step.label));
                }
                claimed.extend(rewards);
            }
            Action::Take(cell) => {
                let [gift] = step.gives.as_slice() else {
                    return refused(8, format!("{} must give one item", step.label));
                };
                let cell = TilePos {
                    x: cell.x,
                    y: cell.y,
                    floor: cell.floor,
                };
                let asked = facts.demands(quest).into_iter().any(|(item, source)| {
                    item == gift.item
                        && source.is_none_or(|source| {
                            placement_of(source).is_some_and(|(origin, _)| origin == cell)
                        })
                });
                if !asked {
                    let item = &gift.item;
                    return refused(3, format!("{quest} asks for no {item} of {}", step.label));
                }
            }
            Action::Kill(creature, count) => {
                let goal = facts.counted(quest, creature).map(|own| own.goal).max();
                if goal.is_none_or(|goal| i64::from(*count) > goal) {
                    let label = &step.label;
                    return refused(3, format!("{quest} does not count {count} times {label}"));
                }
            }
            Action::Talk {
                npc,
                text,
                expected: NpcIntentDisposition::Ok,
                ..
            } if facts.answers(quest, npc, text).next().is_none() => {
                return refused(3, format!("{} is no dialogue of {quest}", step.label));
            }
            _ => {}
        }
    }
    if !earned {
        return refused(8, "nothing is earned: no gives and no completion");
    }
    // 6. The player walks to the entry and to the reward.
    let arrivals = document.steps.iter().filter_map(|step| match step.action {
        Action::Travel(to) => Some(to),
        _ => None,
    });
    for cell in std::iter::once(document.start).chain(arrivals) {
        if facts.is_goal(quest, cell) {
            return refused(6, format!("{cell:?} is a callback cell or beside a claim"));
        }
    }
    if document.journey {
        // 4. No reward of the quest is left out.
        for claim in definition.into_iter().flat_map(|own| &own.claims) {
            let taken = claimed.contains(claim.as_str())
                || facts.alternatives.iter().any(|group| {
                    group.contains(claim)
                        && group.iter().any(|other| claimed.contains(other.as_str()))
                });
            if !taken {
                return refused(4, format!("{claim} is not claimed"));
            }
        }
        // 5. The entry of the quest, when it has one, runs before the last step, unless that
        // step is the whole quest.
        let mut at = Some(document.start);
        let mut entered = !facts.has_entry(quest);
        for step in &document.steps[..document.steps.len() - 1] {
            entered |= !facts.entries(quest, step, at).is_empty();
            at = step.leaves(at);
        }
        if let Some(last) = document.steps.last() {
            entered |= facts.is_whole(quest, &facts.entries(quest, last, at));
        }
        if !entered {
            return refused(
                5,
                "no step runs a state-writing entry callback of the quest",
            );
        }
    }
    // 10. The Character may start the quest, and no level is higher than the quest asks.
    let level = document.level.map_or(FIXTURE_LEVEL, u64::from);
    if let Some(own) = definition.filter(|own| own.min_level > level) {
        return refused(10, format!("{quest} needs level {}", own.min_level));
    }
    if let Some(level) = document.level
        && (u64::from(level) <= FIXTURE_LEVEL || !facts.requires_level(quest, level))
    {
        return refused(10, format!("nothing of {quest} requires level {level}"));
    }
    Ok(())
}

/// The rules between documents: one per quest, and slices that finish in time.
pub(super) fn check_set(documents: &[Document]) -> TestResult {
    let mut quests = BTreeSet::new();
    let mut slices = BTreeMap::<u32, usize>::new();
    for document in documents {
        if !quests.insert(&document.quest) {
            return refused(9, format!("two documents name {}", document.quest));
        }
        let slice = slice_of(&document.name);
        let filled = slices.entry(slice).or_default();
        *filled += 1;
        if *filled > SLICE_LIMIT {
            return Err(format!(
                "{DIRECTORY}/{}.json is document {filled} of slice {}, the limit is {SLICE_LIMIT}: \
                 choose another file name",
                document.name,
                slice + 1
            )
            .into());
        }
    }
    Ok(())
}

/// The items that the documents state for each claim, outermost first. The guards over all
/// chests read the state of filled and partly charged rewards here.
pub(super) fn stated_items() -> TestResult<BTreeMap<String, Vec<Gift>>> {
    let names = names()?;
    let (facts, documents) = validated(&names)?;
    let mut stated = BTreeMap::<String, Vec<Gift>>::new();
    for document in documents {
        for step in &document.steps {
            let Action::Claim(cell, ordinal) = &step.action else {
                continue;
            };
            for claim in facts.rewards(&document.quest, *cell, *ordinal) {
                let items = stated.entry(claim.to_owned()).or_default();
                for gift in &step.gives {
                    items.push(gift.clone());
                    items.extend(gift.contents.iter().cloned());
                }
            }
        }
    }
    Ok(stated)
}
