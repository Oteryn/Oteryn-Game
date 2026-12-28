//! Conditions with their own refusal, timed locks and delayed steps around a quest object: the
//! `quest_script` rows of `content/quests/mechanic-tables`. No row of this kind is needed.
//!
//! A script is Channel memory. What a player keeps comes from the callback row that the script
//! belongs to, or from a row that a `credit` action names; both have their own transaction.
use super::mechanic_tables;
use super::step_hazards::on_map;
use super::world_callbacks::{Harm, HarmElement, Position};
use serde::de::{DeserializeOwned, Error};
use serde::{Deserialize, Deserializer};
use serde_json::{Map, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::OnceLock;

const MAX_CONDITIONS: usize = 24;
const MAX_STEPS: usize = 32;
const MAX_ACTIONS: usize = 32;
const MAX_POSITIONS: usize = 256;
const MAX_NAMES: usize = 32;
const MAX_TEXT: usize = 255;
/// The callback rows that one `credit` with dice can choose from.
const MAX_CHOICES: usize = 4_096;
/// How far a wave reaches.
const MAX_WAVE: usize = 14;
/// The longest side of an area.
const MAX_SIDE: u16 = 256;
/// The latest delayed step, and the longest lock.
const MAX_DELAY_MS: u32 = 3_600_000;
const MAX_LOCK_MS: u32 = 86_400_000;
/// The tiles, the different stacks and the objects of one stack of a map swap.
const MAX_SWAP_TILES: usize = 4_096;
const MAX_SWAP_STACKS: usize = 1_024;
const MAX_SWAP_ITEMS: usize = 8;
/// The longest retry time of a boss: 30 days, as the ledger allows.
const MAX_COOLDOWN_S: u32 = 2_592_000;

/// `{"kind": "message", "text": ..}` is another way to write `{"message": {"text": ..}}`.
fn by_name(value: Value) -> Value {
    let mut fields = match value {
        Value::Object(fields) => fields,
        other => return other,
    };
    match fields.remove("kind") {
        Some(Value::String(kind)) => Value::Object(Map::from_iter([(kind, Value::Object(fields))])),
        Some(kind) => {
            fields.insert("kind".to_owned(), kind);
            Value::Object(fields)
        }
        None => Value::Object(fields),
    }
}

fn named<'de, D: Deserializer<'de>, T: DeserializeOwned>(deserializer: D) -> Result<T, D::Error> {
    let value = by_name(Value::deserialize(deserializer)?);
    serde_json::from_value(value).map_err(D::Error::custom)
}

fn all_named<'de, D: Deserializer<'de>, T: DeserializeOwned>(
    deserializer: D,
) -> Result<Vec<T>, D::Error> {
    Vec::<Value>::deserialize(deserializer)?
        .into_iter()
        .map(|value| serde_json::from_value(by_name(value)).map_err(D::Error::custom))
        .collect()
}

/// A condition that only checks may be written as the check itself.
fn conditions<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Vec<Condition>, D::Error> {
    Vec::<Value>::deserialize(deserializer)?
        .into_iter()
        .map(|value| {
            let value = if value.get("check").is_some() {
                value
            } else {
                Value::Object(Map::from_iter([("check".to_owned(), value)]))
            };
            serde_json::from_value(value).map_err(D::Error::custom)
        })
        .collect()
}

/// An empty text and a zero mean the same as a field that is left out.
fn written<'de, D: Deserializer<'de>, T: Deserialize<'de> + Default + PartialEq>(
    deserializer: D,
) -> Result<Option<T>, D::Error> {
    Ok(Option::<T>::deserialize(deserializer)?.filter(|value| *value != T::default()))
}

/// A box of tiles, both corners included. `floor` is negative below ground, and `from` holds the
/// lower number of each axis.
#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Area {
    pub from: Position,
    pub to: Position,
}

/// Whose lock a name means.
#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum LockScope {
    /// One lock for everybody.
    #[default]
    Shared,
    /// One lock for each tile that triggers a script.
    Tile,
    /// One lock for each player.
    Player,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum Check {
    /// The stored value lies between both bounds. A missing bound is open.
    Track {
        track: String,
        #[serde(default)]
        minimum: Option<i64>,
        #[serde(default)]
        maximum: Option<i64>,
    },
    /// The track holds a time in seconds since 1970, and `after_s` more seconds went by. A track
    /// that holds no time passes.
    Timer {
        track: String,
        #[serde(default)]
        after_s: u32,
    },
    Level {
        #[serde(default)]
        minimum: Option<u32>,
        #[serde(default)]
        maximum: Option<u32>,
    },
    /// The player of the script stands here.
    Inside(Area),
    /// The creature that the item was used on, or that started the script, is here. After it is
    /// gone its last known tile counts. Without a creature the check fails.
    TargetInside(Area),
    /// The first living creature of these kinds in the area has so much life left.
    CreatureHealth {
        creatures: Vec<String>,
        area: Area,
        #[serde(default)]
        minimum: Option<u32>,
        #[serde(default)]
        maximum: Option<u32>,
    },
    /// The tile shows this object or ground. No position means the tile of the trigger.
    Object {
        #[serde(default)]
        position: Option<Position>,
        appearance: u16,
    },
    /// So many living creatures of these kinds are in the area. No kind means every monster.
    Creatures {
        #[serde(default)]
        creatures: Vec<String>,
        area: Area,
        at_least: u16,
    },
    Players {
        area: Area,
        at_least: u16,
    },
    /// Nobody holds this lock now.
    Unlocked {
        lock: String,
        #[serde(default)]
        scope: LockScope,
    },
    /// One draw in `1..=of` lies in the band. All bands of one trigger with the same `of` and
    /// `die` read the same draw, so they divide one roll. Another `die` rolls on its own.
    Roll {
        from: u16,
        to: u16,
        of: u16,
        #[serde(default)]
        die: u8,
    },
    /// The player looks this way.
    Facing(Direction),
    /// The player wears one of these temporary looks.
    Outfit {
        looks: Vec<u32>,
    },
    /// The player had one of these items in a bag or on the body when the script started.
    Carries {
        items: Vec<String>,
    },
    /// The player wears one of these items now.
    Wears {
        items: Vec<String>,
    },
    /// The player stands in a protection zone.
    ProtectionZone {},
    /// The player attacked or killed another player shortly before and may not enter a
    /// protection zone.
    ZoneLocked {},
    /// The player has current Premium.
    Premium {},
    /// The player has one of these vocations, promoted ones named on their own.
    Vocation {
        any_of: Vec<String>,
    },
    /// The player has learned one of these spells.
    KnowsSpell {
        any_of: Vec<String>,
    },
    /// The player may fight this boss again. Only in `require`.
    BossReady {
        boss: String,
        /// Asked only on these server-save weekdays, Monday is 0. Empty means every day.
        #[serde(default)]
        days: Vec<u8>,
    },
    /// At least one of these holds.
    Any(#[serde(deserialize_with = "all_named")] Vec<Check>),
}

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Direction {
    North,
    East,
    South,
    West,
}

/// One condition. The first one that fails gives the refusal.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Condition {
    #[serde(deserialize_with = "named")]
    pub check: Check,
    /// The condition holds when the check does not.
    #[serde(default)]
    pub not: bool,
    /// None or an empty text refuses in silence.
    #[serde(default, deserialize_with = "written")]
    pub message: Option<String>,
    /// The magic effect on the refused player.
    #[serde(default, deserialize_with = "written")]
    pub effect: Option<u16>,
    /// The magic effect on the tile that `to` takes the refused player from.
    #[serde(default, deserialize_with = "written")]
    pub leave_effect: Option<u16>,
    /// What the refused player says aloud.
    #[serde(default, deserialize_with = "written")]
    pub say: Option<String>,
    /// The speech stands above this tile, not above the player.
    #[serde(default)]
    pub say_at: Option<Position>,
    /// The refused player turns this way.
    #[serde(default)]
    pub face: Option<Direction>,
    /// Where the refused player goes, on any floor. Only for `on.step`; a callback row has its own
    /// `failure_teleport`. The effect shows on the arrival.
    #[serde(default)]
    pub to: Option<Position>,
}

/// What one step does. An empty `positions` means the tile that triggered the script.
#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum Action {
    Effect {
        effect: u16,
        #[serde(default)]
        positions: Vec<Position>,
        /// Also on the tile where the player is now.
        #[serde(default)]
        on_player: bool,
    },
    /// A notice to the player of the script, or to every player in the area.
    Message {
        text: String,
        #[serde(default)]
        area: Option<Area>,
    },
    /// Orange speech above a tile.
    Say {
        text: String,
        #[serde(default)]
        position: Option<Position>,
    },
    Transform {
        #[serde(default)]
        positions: Vec<Position>,
        from: u16,
        to: u16,
    },
    Place {
        #[serde(default)]
        positions: Vec<Position>,
        appearance: u16,
        /// None or zero keeps it until a restart.
        #[serde(default, deserialize_with = "written")]
        for_ms: Option<u32>,
    },
    /// Takes away every object of this kind, also of the map file, but never the ground.
    Remove {
        #[serde(default)]
        positions: Vec<Position>,
        appearance: u16,
    },
    /// One creature for each position, on the nearest free tile.
    Spawn {
        creature: String,
        #[serde(default)]
        positions: Vec<Position>,
    },
    /// No death, no loot and no experience.
    RemoveCreatures {
        #[serde(default)]
        creatures: Vec<String>,
        area: Area,
        #[serde(default)]
        limit: Option<u16>,
        /// Each creature goes with this chance, with a roll of its own.
        #[serde(default)]
        percent: Option<u8>,
        #[serde(default)]
        effect: Option<u16>,
    },
    Harm {
        harm: Harm,
        #[serde(default)]
        area: Option<Area>,
    },
    /// This part of the victim's maximum life, past every protection.
    HarmPercent {
        element: HarmElement,
        percent: u8,
        #[serde(default)]
        effect: Option<u16>,
        #[serde(default)]
        area: Option<Area>,
    },
    Wave(Wave),
    /// Holds the lock from now on. Zero opens it.
    Lock {
        lock: String,
        #[serde(default)]
        scope: LockScope,
        for_ms: u32,
    },
    /// Writes the storage of this callback row for the player or for every player in the area.
    Credit {
        callback: String,
        /// `{1}` in `callback` stands for the draw of die 1 in `1..=dice[0]`, `{2}` for die 2 in
        /// `1..=dice[1]`: the same draws as `roll` with this `die` and `of`. So one row, and one
        /// transaction, takes all results of the trigger.
        #[serde(default)]
        dice: Vec<u16>,
        #[serde(default)]
        area: Option<Area>,
        /// The players on the tile that the trigger's creature came from.
        #[serde(default)]
        behind: bool,
        /// The players who hurt the creature that died. Only for `on.death`.
        #[serde(default)]
        killers: Option<Killers>,
        /// Only players who wear one of these items.
        #[serde(default)]
        wearing: Vec<String>,
    },
    /// The player, every player in the area or the killers may fight this boss again only after
    /// this time. It takes the place of an earlier time and stays over a restart.
    Cooldown {
        boss: String,
        /// The boss as a creature, for the boosted boss of the day.
        creature: String,
        for_s: u32,
        #[serde(default)]
        area: Option<Area>,
        #[serde(default)]
        killers: Option<Killers>,
    },
    /// The item `from` that the player, a player in the area or a killer wears becomes `to` in its
    /// place. Durable, once for each trigger. Who does not wear it is left out.
    ExchangeWorn {
        from: String,
        to: String,
        #[serde(default)]
        area: Option<Area>,
        #[serde(default)]
        killers: Option<Killers>,
    },
    /// One of these items that the player wears falls to the tile under the player.
    DropWorn {
        items: Vec<String>,
    },
    /// Takes the player, or every player in the area, to another tile on any floor.
    Move {
        to: Landing,
        #[serde(default)]
        area: Option<Area>,
        #[serde(default)]
        effect: Option<u16>,
    },
    /// The creature that started the script goes back to the tile that it came from.
    SendBack {
        #[serde(default)]
        effect: Option<u16>,
    },
    /// Living creatures of these kinds in the area take another form in place.
    Become {
        creatures: Vec<String>,
        area: Area,
        to: String,
        #[serde(default)]
        health: FormHealth,
        #[serde(default)]
        effect: Option<u16>,
    },
    /// Living creatures of these kinds in the area go to this tile, or to a free one next to it.
    MoveCreatures {
        creatures: Vec<String>,
        area: Area,
        to: Position,
        /// They take over the life of this creature first.
        #[serde(default)]
        health_of: Option<Living>,
        /// Shows on the arrival.
        #[serde(default)]
        effect: Option<u16>,
    },
    /// The creature that the item was used on, or that started the script, goes away. No death,
    /// no loot and no experience.
    RemoveTarget {
        #[serde(default)]
        effect: Option<u16>,
    },
    /// Living creatures of these kinds in the area get so much life back.
    HealCreatures {
        creatures: Vec<String>,
        area: Area,
        amount: u32,
        #[serde(default)]
        effect: Option<u16>,
    },
    /// The player looks dead and lives on: every condition ends, the body of the player's sex
    /// lies on the tile, the player looks like it until the look is removed, and one point of
    /// life stays. No loss of any kind.
    FeignDeath {
        male: u16,
        female: u16,
        /// How long the body on the tile stays.
        for_ms: u32,
    },
    /// The player looks like this creature look for a while, as a costume does. An earlier
    /// temporary look is replaced.
    Disguise {
        look: u16,
        for_ms: u32,
    },
    /// Ends the temporary look of the player.
    Undisguise {},
    /// Another picture of the map for a while: every listed tile shows its new stack in one
    /// step, and the authored one after `for_ms`. Items and creatures on it stay. An open swap
    /// of the same name goes on; it ends early when the player dies or leaves.
    Swap {
        swap: String,
        for_ms: u32,
        stacks: Vec<SwapStack>,
        lines: Vec<SwapLine>,
    },
}

/// The objects of a swapped tile by appearance, the lowest first. Without a ground as the first
/// one the authored ground stays.
#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct SwapStack {
    pub items: Vec<u16>,
    #[serde(default)]
    pub blocked: bool,
}

/// Tiles from `from` to the east, each with the number of its stack.
#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct SwapLine {
    pub from: Position,
    pub stacks: Vec<u16>,
}

impl SwapLine {
    fn positions(&self) -> impl Iterator<Item = Position> {
        let Position { x, y, floor } = self.from;
        (x..=u16::MAX)
            .take(self.stacks.len())
            .map(move |x| Position { x, y, floor })
    }

    /// The tiles of the line with their stacks.
    pub fn tiles<'a>(
        &'a self,
        stacks: &'a [SwapStack],
    ) -> impl Iterator<Item = (Position, &'a SwapStack)> {
        self.positions()
            .zip(&self.stacks)
            .filter_map(|(position, stack)| Some((position, stacks.get(usize::from(*stack))?)))
    }
}

fn swap_valid(stacks: &[SwapStack], lines: &[SwapLine]) -> bool {
    let mut seen = BTreeSet::new();
    (1..=MAX_SWAP_STACKS).contains(&stacks.len())
        && stacks.iter().all(|stack| {
            (1..=MAX_SWAP_ITEMS).contains(&stack.items.len()) && !stack.items.contains(&0)
        })
        && !lines.is_empty()
        && lines.iter().map(|line| line.stacks.len()).sum::<usize>() <= MAX_SWAP_TILES
        && lines.iter().all(|line| {
            !line.stacks.is_empty()
                && line
                    .stacks
                    .iter()
                    .all(|stack| usize::from(*stack) < stacks.len())
                && line.positions().count() == line.stacks.len()
                && line.positions().all(|at| on_map(&at) && seen.insert(at))
        })
}

/// Which players a death credits.
#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Killers {
    /// Everybody who hurt the creature.
    All,
    /// The one who hurt it most.
    Top,
    /// The one who hurt it most, with the party.
    TopParty,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Living {
    pub creatures: Vec<String>,
    pub area: Area,
}

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum Landing {
    Position(Position),
    /// So many tiles away from the player. A positive `floors` goes up.
    Shift {
        #[serde(default)]
        x: i16,
        #[serde(default)]
        y: i16,
        #[serde(default)]
        floors: i8,
    },
}

impl Landing {
    #[must_use]
    pub fn resolve(self, at: Position) -> Option<Position> {
        let to = match self {
            Self::Position(to) => to,
            Self::Shift { x, y, floors } => Position {
                x: at.x.checked_add_signed(x)?,
                y: at.y.checked_add_signed(y)?,
                floor: at.floor.checked_add(floors)?,
            },
        };
        on_map(&to).then_some(to)
    }

    fn valid(self) -> bool {
        match self {
            Self::Position(to) => on_map(&to),
            Self::Shift { x, y, floors } => {
                (x, y, floors) != (0, 0, 0) && floors.unsigned_abs() <= 15
            }
        }
    }
}

/// Every living creature of this kind in the area strikes the players in the shape before it.
/// Something that stops a missile also stops the wave.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Wave {
    pub creature: String,
    pub area: Area,
    /// How many tiles wide the wave is, from the tile before the creature on. Odd numbers.
    pub widths: Vec<u8>,
    /// The magic effect on every tile that the wave reaches.
    #[serde(default)]
    pub effect: Option<u16>,
    pub harm: Harm,
    #[serde(default)]
    pub text: Option<String>,
    #[serde(default)]
    pub guard: Option<WaveGuard>,
}

/// What a wave does to a player who holds this player lock.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WaveGuard {
    pub lock: String,
    /// Each strike uses the lock once. The strike that uses it up is not weakened any more.
    pub uses: u16,
    pub harm: Harm,
    #[serde(default)]
    pub text: Option<String>,
}

impl Wave {
    fn valid(&self) -> bool {
        name(&self.creature, "oteryn:creature.")
            && self.area.valid()
            && (1..=MAX_WAVE).contains(&self.widths.len())
            && self
                .widths
                .iter()
                .all(|width| width % 2 == 1 && usize::from(*width) <= 2 * MAX_WAVE + 1)
            && magic(self.effect)
            && self.harm.valid()
            && self.text.as_deref().is_none_or(text)
            && self.guard.as_ref().is_none_or(|guard| {
                lock_name(&guard.lock)
                    && guard.uses != 0
                    && guard.harm.valid()
                    && guard.text.as_deref().is_none_or(text)
            })
    }

    /// The tiles of the shape for a creature that stands here and looks this way.
    pub fn tiles(&self, from: Position, look: Direction) -> impl Iterator<Item = Position> {
        (1_i16..).zip(&self.widths).flat_map(move |(ahead, width)| {
            let side = i16::from(*width / 2);
            (-side..=side).filter_map(move |across| {
                let (x, y) = match look {
                    Direction::North => (across, -ahead),
                    Direction::East => (ahead, across),
                    Direction::South => (across, ahead),
                    Direction::West => (-ahead, across),
                };
                Landing::Shift { x, y, floors: 0 }.resolve(from)
            })
        })
    }
}

/// The life of a creature in its new form.
#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum FormHealth {
    #[default]
    Full,
    /// The points stay, at most the new maximum.
    Keep,
}

#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Otherwise {
    /// Goes on with the next step.
    #[default]
    Skip,
    /// Ends the script.
    Cancel,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Step {
    /// Counted from the trigger.
    #[serde(default)]
    pub after_ms: u32,
    #[serde(default, deserialize_with = "conditions")]
    pub only_if: Vec<Condition>,
    #[serde(default)]
    pub otherwise: Otherwise,
    #[serde(rename = "do", deserialize_with = "all_named")]
    pub actions: Vec<Action>,
}

/// An item used on an object that no callback row of this item takes.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ToolOnOther {
    pub items: Vec<String>,
    /// The objects that answer. None means every object.
    #[serde(default)]
    pub targets: Vec<u16>,
    #[serde(default)]
    pub area: Option<Area>,
    /// The item answers only while it holds this fluid. None means full or empty.
    #[serde(default)]
    pub fluid: Option<u8>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StepOn {
    /// Spawn on the entering player's tile after admission. Only success starts the steps.
    #[serde(default)]
    pub spawn: Option<String>,
    #[serde(default)]
    pub positions: Vec<Position>,
    /// Every tile here that shows `appearance`, in place of `positions`.
    #[serde(default)]
    pub area: Option<Area>,
    #[serde(default)]
    pub appearance: Option<u16>,
}

/// A living creature enters one of these tiles.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CreatureOn {
    /// None means every creature that is not a player.
    #[serde(default)]
    pub creatures: Vec<String>,
    #[serde(default)]
    pub positions: Vec<Position>,
    /// Every tile here that shows `appearance`, in place of `positions`.
    #[serde(default)]
    pub area: Option<Area>,
    #[serde(default)]
    pub appearance: Option<u16>,
}

/// A creature dies, everywhere or in the area.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DeathOf {
    pub creatures: Vec<String>,
    #[serde(default)]
    pub area: Option<Area>,
}

/// A creature in the area loses life. Each hit starts the script once.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HurtOf {
    pub creatures: Vec<String>,
    pub area: Area,
    /// Only while it has at most this much life left.
    #[serde(default)]
    pub at_most_health: Option<u32>,
}

/// A player uses one of these carried or worn items, on nothing.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct UsedItem {
    pub items: Vec<String>,
}

/// A player wears one of these items and did not a moment ago.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WornItem {
    pub items: Vec<String>,
    /// Not when the item is put on, but each time after so long while it stays on.
    #[serde(default)]
    pub every_ms: Option<u32>,
}

/// `exchange_worn` just made `to` of `from` for a player.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Exchange {
    pub from: String,
    pub to: String,
}

/// Which way a bank visit moved the balance of the player.
#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum BalanceMove {
    Raised,
    Lowered,
}

/// This banker just changed the balance of a player.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BankVisit {
    pub npc: String,
    pub balance: BalanceMove,
}

/// Again and again while a player is in the area.
#[derive(Clone, Copy, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Every {
    pub every_ms: u32,
    pub near: Area,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum On {
    /// `require` runs before this callback row, `then` after its commit.
    Callback(String),
    /// The same around an NPC-callback row, which a talk or a carried item starts.
    Reward(String),
    Tool(ToolOnOther),
    Use(UsedItem),
    /// This callback row was just credited to a player by a script.
    Credited(String),
    /// The tool of this callback row missed: its `success_percent` was not met. The tile of the
    /// trigger is the object's.
    Missed(String),
    Exchanged(Exchange),
    Banked(BankVisit),
    /// A step that belongs to no callback row.
    Step(StepOn),
    CreatureStep(CreatureOn),
    Death(DeathOf),
    Hurt(HurtOf),
    Worn(WornItem),
    Every(Every),
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Script {
    pub key: String,
    pub on: On,
    #[serde(default, deserialize_with = "conditions")]
    pub require: Vec<Condition>,
    #[serde(default)]
    pub then: Vec<Step>,
    pub sources: Vec<String>,
    /// The document that holds the row.
    #[serde(skip)]
    pub(super) file: String,
}

fn name(key: &str, family: &str) -> bool {
    key.strip_prefix(family)
        .is_some_and(|tail| !tail.is_empty() && key.len() <= 160)
        && super::valid_quest_key(key)
}

fn creature_names(names: &[String]) -> bool {
    names.len() <= MAX_NAMES && names.iter().all(|key| name(key, "oteryn:creature."))
}

fn item_names(names: &[String]) -> bool {
    names.len() <= MAX_NAMES && names.iter().all(|key| name(key, "oteryn:item.tibia.i"))
}

fn exchange(from: &str, to: &str) -> bool {
    from != to
        && [from, to]
            .iter()
            .all(|key| name(key, "oteryn:item.tibia.i"))
}

/// Tiles by position, or by an area and what they show.
fn tiles_of(positions: &[Position], area: &Option<Area>, appearance: Option<u16>) -> bool {
    appearance != Some(0)
        && match area {
            Some(area) => positions.is_empty() && area.valid() && appearance.is_some(),
            None => !positions.is_empty() && places(positions),
        }
}

fn text(text: &str) -> bool {
    !text.trim().is_empty() && text.len() <= MAX_TEXT
}

fn lock_name(lock: &str) -> bool {
    (1..=64).contains(&lock.len())
        && lock.bytes().all(|b| {
            b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'-' | b'_' | b'/' | b':')
        })
}

fn magic(effect: Option<u16>) -> bool {
    effect.is_none_or(|effect| (1..=super::world_callbacks::MAX_MAGIC_EFFECT).contains(&effect))
}

fn places(positions: &[Position]) -> bool {
    positions.len() <= MAX_POSITIONS && positions.iter().all(on_map)
}

fn area_or_none(area: &Option<Area>) -> bool {
    area.is_none_or(|area| area.valid())
}

impl Area {
    #[must_use]
    pub fn contains(&self, at: Position) -> bool {
        (self.from.x..=self.to.x).contains(&at.x)
            && (self.from.y..=self.to.y).contains(&at.y)
            && (self.from.floor..=self.to.floor).contains(&at.floor)
    }

    fn valid(&self) -> bool {
        on_map(&self.from)
            && on_map(&self.to)
            && self.from.floor <= self.to.floor
            && self
                .to
                .x
                .checked_sub(self.from.x)
                .is_some_and(|side| side < MAX_SIDE)
            && self
                .to
                .y
                .checked_sub(self.from.y)
                .is_some_and(|side| side < MAX_SIDE)
    }
}

/// The vocation keys that a condition may name.
const VOCATIONS: [&str; 11] = [
    "none",
    "druid",
    "elder_druid",
    "sorcerer",
    "master_sorcerer",
    "knight",
    "elite_knight",
    "paladin",
    "royal_paladin",
    "monk",
    "exalted_monk",
];

impl Check {
    fn valid(&self) -> bool {
        match self {
            Self::Track {
                track,
                minimum,
                maximum,
            } => {
                name(track, super::KEY_PREFIX)
                    && (minimum.is_some() || maximum.is_some())
                    && minimum.zip(*maximum).is_none_or(|(low, high)| low <= high)
            }
            Self::Timer { track, .. } => name(track, super::KEY_PREFIX),
            Self::Level { minimum, maximum } => {
                (minimum.is_some() || maximum.is_some())
                    && minimum.zip(*maximum).is_none_or(|(low, high)| low <= high)
            }
            Self::Inside(area) | Self::TargetInside(area) => area.valid(),
            Self::CreatureHealth {
                creatures,
                area,
                minimum,
                maximum,
            } => {
                !creatures.is_empty()
                    && creature_names(creatures)
                    && area.valid()
                    && (minimum.is_some() || maximum.is_some())
                    && minimum.zip(*maximum).is_none_or(|(low, high)| low <= high)
            }
            Self::Carries { items } | Self::Wears { items } => {
                !items.is_empty() && item_names(items)
            }
            Self::Object {
                position,
                appearance,
            } => position.as_ref().is_none_or(on_map) && *appearance != 0,
            Self::Creatures {
                creatures,
                area,
                at_least,
            } => creature_names(creatures) && area.valid() && *at_least != 0,
            Self::Players { area, at_least } => area.valid() && *at_least != 0,
            Self::Unlocked { lock, .. } => lock_name(lock),
            Self::Roll { from, to, of, .. } => {
                *from != 0 && from <= to && to <= of && !(*from == 1 && to == of)
            }
            Self::Facing(_) | Self::ProtectionZone {} | Self::ZoneLocked {} | Self::Premium {} => {
                true
            }
            Self::Vocation { any_of } => {
                !any_of.is_empty()
                    && any_of.iter().enumerate().all(|(at, key)| {
                        VOCATIONS.contains(&key.as_str()) && !any_of[..at].contains(key)
                    })
            }
            Self::KnowsSpell { any_of } => {
                (1..=MAX_NAMES).contains(&any_of.len())
                    && any_of.iter().enumerate().all(|(at, key)| {
                        (1..=MAX_TEXT).contains(&key.len()) && !any_of[..at].contains(key)
                    })
            }
            Self::Outfit { looks } => (1..=MAX_NAMES).contains(&looks.len()) && !looks.contains(&0),
            Self::BossReady { boss, days } => {
                name(boss, "oteryn:boss.")
                    && days.len() < 7
                    && days.is_sorted_by(|day, next| day < next)
                    && days.iter().all(|day| *day < 7)
            }
            Self::Any(checks) => {
                (2..=MAX_CONDITIONS).contains(&checks.len())
                    && checks.iter().all(|check| {
                        !matches!(check, Self::Any(_) | Self::BossReady { .. }) && check.valid()
                    })
            }
        }
    }

    fn uses_trigger_tile(&self) -> bool {
        match self {
            Self::Object { position, .. } => position.is_none(),
            Self::Unlocked { scope, .. } => *scope == LockScope::Tile,
            Self::Any(checks) => checks.iter().any(Self::uses_trigger_tile),
            _ => false,
        }
    }

    /// Whether the check asks about the player who started the script.
    fn needs_player(&self) -> bool {
        match self {
            Self::Track { .. }
            | Self::Timer { .. }
            | Self::Level { .. }
            | Self::Inside(_)
            | Self::Facing(_)
            | Self::Outfit { .. }
            | Self::Carries { .. }
            | Self::Wears { .. }
            | Self::ProtectionZone {}
            | Self::ZoneLocked {}
            | Self::Premium {}
            | Self::Vocation { .. }
            | Self::KnowsSpell { .. }
            | Self::BossReady { .. } => true,
            Self::Unlocked { scope, .. } => *scope == LockScope::Player,
            Self::Any(checks) => checks.iter().any(Self::needs_player),
            Self::Object { .. }
            | Self::Creatures { .. }
            | Self::Players { .. }
            | Self::TargetInside(_)
            | Self::CreatureHealth { .. }
            | Self::Roll { .. } => false,
        }
    }

    /// Whether this check, or one that it is made of, is wanted.
    fn has(&self, wanted: fn(&Self) -> bool) -> bool {
        wanted(self)
            || match self {
                Self::Any(checks) => checks.iter().any(|check| check.has(wanted)),
                _ => false,
            }
    }

    fn asks_carried(&self) -> bool {
        self.has(|check| matches!(check, Self::Carries { .. }))
    }

    fn asks_premium(&self) -> bool {
        self.has(|check| matches!(check, Self::Premium {}))
    }

    fn asks_target(&self) -> bool {
        self.has(|check| matches!(check, Self::TargetInside(_)))
    }
}

impl Condition {
    fn valid(&self) -> bool {
        self.check.valid()
            && self.message.as_deref().is_none_or(text)
            && self.say.as_deref().is_none_or(text)
            && (self.say_at.is_none() || self.say.is_some())
            && self.say_at.as_ref().is_none_or(on_map)
            && magic(self.effect)
            && magic(self.leave_effect)
            && (self.leave_effect.is_none() || self.to.is_some())
            && self.to.as_ref().is_none_or(on_map)
    }
}

impl Action {
    fn valid(&self) -> bool {
        match self {
            Self::Effect {
                effect, positions, ..
            } => magic(Some(*effect)) && places(positions),
            Self::Message { text: line, area } => text(line) && area_or_none(area),
            Self::Say {
                text: line,
                position,
            } => text(line) && position.as_ref().is_none_or(on_map),
            Self::Transform {
                positions,
                from,
                to,
            } => places(positions) && *from != 0 && *to != 0 && from != to,
            Self::Place {
                positions,
                appearance,
                for_ms,
            } => {
                places(positions)
                    && *appearance != 0
                    && for_ms.is_none_or(|ms| (1..=MAX_LOCK_MS).contains(&ms))
            }
            Self::Remove {
                positions,
                appearance,
            } => places(positions) && *appearance != 0,
            Self::Spawn {
                creature,
                positions,
            } => name(creature, "oteryn:creature.") && positions.len() <= 32 && places(positions),
            Self::RemoveCreatures {
                creatures,
                area,
                limit,
                percent,
                effect,
            } => {
                creature_names(creatures)
                    && area.valid()
                    && *limit != Some(0)
                    && percent.is_none_or(|percent| (1..=99).contains(&percent))
                    && magic(*effect)
            }
            Self::Harm { harm, area } => harm.valid() && area_or_none(area),
            Self::HarmPercent {
                percent,
                effect,
                area,
                ..
            } => (1..=100).contains(percent) && magic(*effect) && area_or_none(area),
            Self::Wave(wave) => wave.valid(),
            Self::Lock { lock, for_ms, .. } => lock_name(lock) && *for_ms <= MAX_LOCK_MS,
            Self::Credit {
                callback,
                dice,
                area,
                behind,
                killers,
                wearing,
            } => {
                dice_valid(callback, dice)
                    && choices(callback, dice)
                        .iter()
                        .all(|key| name(key, "oteryn:quest-callback/"))
                    && area_or_none(area)
                    && usize::from(*behind)
                        + usize::from(area.is_some())
                        + usize::from(killers.is_some())
                        <= 1
                    && item_names(wearing)
            }
            Self::Cooldown {
                boss,
                creature,
                for_s,
                area,
                killers,
            } => {
                name(boss, "oteryn:boss.")
                    && name(creature, "oteryn:creature.")
                    && (1..=MAX_COOLDOWN_S).contains(for_s)
                    && area_or_none(area)
                    && (area.is_none() || killers.is_none())
            }
            Self::ExchangeWorn {
                from,
                to,
                area,
                killers,
            } => exchange(from, to) && area_or_none(area) && (area.is_none() || killers.is_none()),
            Self::DropWorn { items } => !items.is_empty() && item_names(items),
            Self::Move { to, area, effect } => to.valid() && area_or_none(area) && magic(*effect),
            Self::SendBack { effect } => magic(*effect),
            Self::Become {
                creatures,
                area,
                to,
                effect,
                ..
            } => {
                !creatures.is_empty()
                    && creature_names(creatures)
                    && area.valid()
                    && name(to, "oteryn:creature.")
                    && !creatures.contains(to)
                    && magic(*effect)
            }
            Self::MoveCreatures {
                creatures,
                area,
                to,
                health_of,
                effect,
            } => {
                !creatures.is_empty()
                    && creature_names(creatures)
                    && area.valid()
                    && on_map(to)
                    && health_of.as_ref().is_none_or(|other| {
                        !other.creatures.is_empty()
                            && creature_names(&other.creatures)
                            && other.area.valid()
                    })
                    && magic(*effect)
            }
            Self::RemoveTarget { effect } => magic(*effect),
            Self::HealCreatures {
                creatures,
                area,
                amount,
                effect,
            } => {
                !creatures.is_empty()
                    && creature_names(creatures)
                    && area.valid()
                    && *amount != 0
                    && magic(*effect)
            }
            Self::FeignDeath {
                male,
                female,
                for_ms,
            } => *male != 0 && *female != 0 && (1..=MAX_LOCK_MS).contains(for_ms),
            Self::Disguise { look, for_ms } => *look != 0 && (1..=MAX_LOCK_MS).contains(for_ms),
            Self::Undisguise {} => true,
            Self::Swap {
                swap,
                for_ms,
                stacks,
                lines,
            } => {
                lock_name(swap)
                    && (1_000..=MAX_DELAY_MS).contains(for_ms)
                    && swap_valid(stacks, lines)
            }
        }
    }

    /// Whether the action reaches the player who started the script.
    fn needs_player(&self) -> bool {
        match self {
            Self::Effect { on_player, .. } => *on_player,
            Self::Message { area, .. }
            | Self::Harm { area, .. }
            | Self::HarmPercent { area, .. }
            | Self::Move { area, .. } => area.is_none(),
            Self::Credit {
                area,
                behind,
                killers,
                ..
            } => area.is_none() && !behind && killers.is_none(),
            Self::Cooldown { area, killers, .. } | Self::ExchangeWorn { area, killers, .. } => {
                area.is_none() && killers.is_none()
            }
            Self::Lock { scope, .. } => *scope == LockScope::Player,
            Self::FeignDeath { .. }
            | Self::DropWorn { .. }
            | Self::Disguise { .. }
            | Self::Undisguise {}
            | Self::Swap { .. } => true,
            _ => false,
        }
    }
}

/// The row that these draws choose.
#[must_use]
pub fn chosen_row(callback: &str, draws: &[u16]) -> String {
    draws
        .iter()
        .enumerate()
        .fold(callback.to_owned(), |key, (number, draw)| {
            key.replace(&format!("{{{}}}", number + 1), &draw.to_string())
        })
}

fn dice_valid(callback: &str, dice: &[u16]) -> bool {
    dice.len() <= 4
        && dice.iter().all(|of| *of >= 2)
        && dice
            .iter()
            .try_fold(1_usize, |all, of| all.checked_mul(usize::from(*of)))
            .is_some_and(|all| all <= MAX_CHOICES)
        && (1..=dice.len()).all(|number| callback.contains(&format!("{{{number}}}")))
}

/// Every row that a `credit` can choose.
fn choices(callback: &str, dice: &[u16]) -> Vec<String> {
    let mut keys = vec![callback.to_owned()];
    for (number, of) in dice.iter().enumerate() {
        let place = format!("{{{}}}", number + 1);
        keys = keys
            .iter()
            .flat_map(|key| (1..=*of).map(|draw| key.replace(&place, &draw.to_string())))
            .collect();
    }
    keys
}

impl Step {
    fn valid(&self) -> bool {
        self.after_ms <= MAX_DELAY_MS
            && self.only_if.len() <= MAX_CONDITIONS
            && self.only_if.iter().all(|condition| {
                condition.valid()
                    && condition.to.is_none()
                    && !matches!(condition.check, Check::BossReady { .. })
            })
            && (1..=MAX_ACTIONS).contains(&self.actions.len())
            && self.actions.iter().all(Action::valid)
    }
}

impl On {
    fn valid(&self) -> bool {
        match self {
            Self::Callback(key) => name(key, "oteryn:quest-callback/"),
            Self::Tool(tool) => {
                (1..=MAX_NAMES).contains(&tool.items.len())
                    && tool
                        .items
                        .iter()
                        .all(|key| name(key, "oteryn:item.tibia.i"))
                    && tool.targets.len() <= MAX_POSITIONS
                    && area_or_none(&tool.area)
                    && (tool.area.is_some() || !tool.targets.is_empty())
                    && tool.fluid.is_none_or(|fluid| (1..=20).contains(&fluid))
            }
            Self::Step(step) => {
                tiles_of(&step.positions, &step.area, step.appearance)
                    && step
                        .spawn
                        .as_deref()
                        .is_none_or(|key| name(key, "oteryn:creature."))
            }
            Self::Reward(key) => name(key, "oteryn:quest-reward/"),
            Self::Use(on) => !on.items.is_empty() && item_names(&on.items),
            Self::Credited(key) | Self::Missed(key) => name(key, "oteryn:quest-callback/"),
            Self::Exchanged(on) => exchange(&on.from, &on.to),
            Self::Banked(on) => name(&on.npc, "oteryn:npc."),
            Self::CreatureStep(on) => {
                creature_names(&on.creatures) && tiles_of(&on.positions, &on.area, on.appearance)
            }
            Self::Death(on) => {
                !on.creatures.is_empty() && creature_names(&on.creatures) && area_or_none(&on.area)
            }
            Self::Hurt(on) => {
                !on.creatures.is_empty()
                    && creature_names(&on.creatures)
                    && on.area.valid()
                    && on.at_most_health != Some(0)
            }
            Self::Worn(on) => {
                !on.items.is_empty()
                    && item_names(&on.items)
                    && on
                        .every_ms
                        .is_none_or(|ms| (1_000..=MAX_DELAY_MS).contains(&ms))
            }
            Self::Every(on) => (1_000..=MAX_DELAY_MS).contains(&on.every_ms) && on.near.valid(),
        }
    }
}

impl Script {
    pub(super) fn check(&self) -> Result<(), String> {
        let ordered = self
            .then
            .windows(2)
            .all(|pair| pair[0].after_ms <= pair[1].after_ms);
        let valid = self.on.valid()
            && !(self.require.is_empty() && self.then.is_empty())
            && self.require.len() <= MAX_CONDITIONS
            && self.require.iter().all(Condition::valid)
            && self.then.len() <= MAX_STEPS
            && self.then.iter().all(Step::valid)
            && ordered
            && self.fits_its_trigger()
            && !self.sources.is_empty()
            && self.credits_once();
        if valid {
            Ok(())
        } else {
            Err(format!("invalid quest script {}", self.key))
        }
    }

    /// One trigger writes one row once, so a second credit of the same row would be lost.
    fn credits_once(&self) -> bool {
        let mut seen = BTreeSet::new();
        self.credited().all(|callback| {
            let own = matches!(&self.on, On::Callback(own) | On::Credited(own) if *own == callback);
            !own && seen.insert(callback)
        })
    }

    /// A script without a player asks and reaches nobody in particular.
    fn fits_its_trigger(&self) -> bool {
        let landing = self.require.iter().any(|condition| condition.to.is_some());
        if landing && !matches!(self.on, On::Step(_)) {
            return false;
        }
        let refused_player = |condition: &Condition| {
            condition.message.is_some()
                || condition.effect.is_some()
                || condition.say.is_some()
                || condition.face.is_some()
        };
        let knows_target = matches!(
            self.on,
            On::Reward(_) | On::CreatureStep(_) | On::Death(_) | On::Hurt(_)
        );
        let asks_target = self.checks().any(Check::asks_target)
            || self
                .actions()
                .any(|action| matches!(action, Action::RemoveTarget { .. }));
        if asks_target && !knows_target {
            return false;
        }
        // The bags and the Premium time are read before the trigger, which nobody waits for here.
        if (self.asks_carried() || self.asks_premium())
            && matches!(
                self.on,
                On::Worn(_) | On::Credited(_) | On::Missed(_) | On::Exchanged(_) | On::Banked(_)
            )
        {
            return false;
        }
        // These need the tile that a creature came from.
        let behind = self.actions().any(|action| {
            matches!(
                action,
                Action::Credit { behind: true, .. } | Action::SendBack { .. }
            )
        });
        if self.asks_killers() && !matches!(self.on, On::Death(_)) {
            return false;
        }
        match self.on {
            On::CreatureStep(_) | On::Death(_) | On::Hurt(_) | On::Every(_) => {
                !self.require.iter().any(refused_player)
                    && !self.checks().any(Check::needs_player)
                    && !self.actions().any(Action::needs_player)
                    && (!behind || matches!(self.on, On::CreatureStep(_)))
                    // The tile of the trigger is any player's place here.
                    && (!matches!(self.on, On::Every(_)) || !self.uses_trigger_tile())
            }
            // The retry times are read before the trigger, and nobody waits for them here.
            On::Worn(_) | On::Credited(_) | On::Missed(_) | On::Exchanged(_) | On::Banked(_) => {
                !behind && self.bosses().next().is_none()
            }
            _ => !behind,
        }
    }

    /// Whether a death has to remember who hurt the creature.
    #[must_use]
    pub fn asks_killers(&self) -> bool {
        self.actions().any(|action| {
            matches!(
                action,
                Action::Credit {
                    killers: Some(_),
                    ..
                } | Action::Cooldown {
                    killers: Some(_),
                    ..
                } | Action::ExchangeWorn {
                    killers: Some(_),
                    ..
                }
            )
        })
    }

    fn uses_trigger_tile(&self) -> bool {
        self.actions().any(|action| match action {
            Action::Effect { positions, .. }
            | Action::Transform { positions, .. }
            | Action::Place { positions, .. }
            | Action::Remove { positions, .. }
            | Action::Spawn { positions, .. } => positions.is_empty(),
            Action::Say { position, .. } => position.is_none(),
            Action::Lock { scope, .. } => *scope == LockScope::Tile,
            _ => false,
        }) || self.checks().any(Check::uses_trigger_tile)
    }

    fn checks(&self) -> impl Iterator<Item = &Check> {
        self.require
            .iter()
            .chain(self.then.iter().flat_map(|step| &step.only_if))
            .map(|condition| &condition.check)
    }

    /// Whether the bags of the player have to be read before the script starts.
    #[must_use]
    pub fn asks_carried(&self) -> bool {
        self.checks().any(Check::asks_carried)
    }

    /// Whether the Premium time of the player has to be read before the script starts.
    #[must_use]
    pub fn asks_premium(&self) -> bool {
        self.checks().any(Check::asks_premium)
    }

    /// The bosses whose retry time the conditions of the trigger ask for, with their weekdays.
    pub fn bosses(&self) -> impl Iterator<Item = (&str, &[u8])> {
        self.require
            .iter()
            .filter_map(|condition| match &condition.check {
                Check::BossReady { boss, days } => Some((boss.as_str(), days.as_slice())),
                _ => None,
            })
    }

    fn actions(&self) -> impl Iterator<Item = &Action> {
        self.then.iter().flat_map(|step| &step.actions)
    }

    fn credited(&self) -> impl Iterator<Item = String> + '_ {
        self.actions()
            .filter_map(|action| match action {
                Action::Credit { callback, dice, .. } => Some(choices(callback, dice)),
                _ => None,
            })
            .flatten()
    }

    /// The callback and reward rows that the script names.
    fn named_rows(&self) -> impl Iterator<Item = String> + '_ {
        let own = match &self.on {
            // A plain use starts the script directly. Its name is not a world row.
            On::Callback(key)
                if mechanic_tables::get()
                    .use_starts
                    .iter()
                    .any(|start| start.starts == *key) =>
            {
                None
            }
            On::Callback(key) | On::Reward(key) | On::Credited(key) | On::Missed(key) => {
                Some(key.clone())
            }
            _ => None,
        };
        own.into_iter().chain(self.credited())
    }

    /// Whether a part of the script runs after the trigger.
    #[must_use]
    pub fn is_delayed(&self) -> bool {
        self.then.last().is_some_and(|step| step.after_ms != 0)
    }

    /// The locks that the trigger takes at once, with their length.
    pub fn first_locks(&self) -> impl Iterator<Item = (&str, LockScope, u32)> {
        self.then
            .iter()
            .take_while(|step| step.after_ms == 0 && step.only_if.is_empty())
            .flat_map(|step| &step.actions)
            .filter_map(|action| match action {
                Action::Lock {
                    lock,
                    scope,
                    for_ms,
                } if *for_ms != 0 => Some((lock.as_str(), *scope, *for_ms)),
                _ => None,
            })
    }

    /// The appearances that the script puts on the map.
    pub(super) fn shows(&self) -> impl Iterator<Item = u16> {
        self.actions().flat_map(|action| match action {
            Action::Transform { to, .. } => vec![*to],
            Action::Place { appearance, .. } => vec![*appearance],
            Action::Swap { stacks, .. } => stacks
                .iter()
                .flat_map(|stack| stack.items.iter().copied())
                .collect(),
            _ => Vec::new(),
        })
    }
}

impl ToolOnOther {
    #[must_use]
    pub fn takes(&self, item: &str, at: Position, appearance: u16) -> bool {
        self.items.iter().any(|key| key == item) && self.answers(at, appearance)
    }

    #[must_use]
    pub fn answers(&self, at: Position, appearance: u16) -> bool {
        self.area.is_none_or(|area| area.contains(at))
            && (self.targets.is_empty() || self.targets.contains(&appearance))
    }

    /// Whether an item that holds this fluid, or none, may answer.
    #[must_use]
    pub fn accepts_fluid(&self, held: Option<u8>) -> bool {
        self.fluid.is_none() || self.fluid == held
    }
}

/// The scripts by what starts them.
#[derive(Default)]
struct Index {
    callbacks: BTreeMap<&'static str, Vec<&'static Script>>,
    steps: BTreeMap<Position, Vec<(&'static StepOn, &'static Script)>>,
    step_areas: Vec<(&'static StepOn, &'static Script)>,
    creature_steps: BTreeMap<Position, Vec<(&'static CreatureOn, &'static Script)>>,
    creature_step_areas: Vec<(&'static CreatureOn, &'static Script)>,
    hurts: Vec<(&'static HurtOf, &'static Script)>,
    worn: Vec<(&'static WornItem, &'static Script)>,
    deaths: BTreeMap<&'static str, Vec<(&'static DeathOf, &'static Script)>>,
    every: Vec<(&'static Every, &'static Script)>,
    tools: Vec<(&'static ToolOnOther, &'static Script)>,
    uses: Vec<(&'static UsedItem, &'static Script)>,
    paid: BTreeMap<&'static str, Vec<&'static Script>>,
    missed: BTreeMap<&'static str, Vec<&'static Script>>,
    exchanges: BTreeMap<(&'static str, &'static str), Vec<&'static Script>>,
    banks: BTreeMap<&'static str, Vec<(BalanceMove, &'static Script)>>,
    credited: BTreeSet<String>,
}

fn index_of(scripts: &'static [Script]) -> Index {
    let mut index = Index::default();
    for script in scripts {
        index.credited.extend(script.credited());
        match &script.on {
            On::Callback(key) | On::Reward(key) => {
                index.callbacks.entry(key).or_default().push(script)
            }
            On::Tool(tool) => index.tools.push((tool, script)),
            On::Use(on) => index.uses.push((on, script)),
            On::Credited(key) => index.paid.entry(key).or_default().push(script),
            On::Missed(key) => index.missed.entry(key).or_default().push(script),
            On::Exchanged(on) => {
                let scripts = index.exchanges.entry((&on.from, &on.to)).or_default();
                scripts.push(script);
            }
            On::Banked(on) => {
                let scripts = index.banks.entry(&on.npc).or_default();
                scripts.push((on.balance, script));
            }
            On::Step(step) => {
                if step.area.is_some() {
                    index.step_areas.push((step, script));
                }
                for at in &step.positions {
                    index.steps.entry(*at).or_default().push((step, script));
                }
            }
            On::CreatureStep(on) => {
                if on.area.is_some() {
                    index.creature_step_areas.push((on, script));
                }
                for at in &on.positions {
                    let scripts = index.creature_steps.entry(*at).or_default();
                    scripts.push((on, script));
                }
            }
            On::Death(on) => {
                for creature in &on.creatures {
                    index.deaths.entry(creature).or_default().push((on, script));
                }
            }
            On::Hurt(on) => index.hurts.push((on, script)),
            On::Worn(on) => index.worn.push((on, script)),
            On::Every(on) => index.every.push((on, script)),
        }
    }
    index
}

fn index() -> &'static Index {
    static INDEX: OnceLock<Index> = OnceLock::new();
    INDEX.get_or_init(|| index_of(&mechanic_tables::get().quest_scripts))
}

/// The scripts around one callback row, in file order.
#[must_use]
pub fn of_callback(key: &str) -> &'static [&'static Script] {
    index()
        .callbacks
        .get(key)
        .map(Vec::as_slice)
        .unwrap_or_default()
}

/// The scripts of a step on this tile. The caller compares the appearance.
#[must_use]
pub fn at_step(at: Position) -> Vec<(&'static StepOn, &'static Script)> {
    let index = index();
    let here = index.steps.get(&at).into_iter().flatten();
    let near = index
        .step_areas
        .iter()
        .filter(|(step, _)| step.area.is_some_and(|area| area.contains(at)));
    here.chain(near).copied().collect()
}

/// The scripts of a creature that enters this tile. The caller compares creature and appearance.
#[must_use]
pub fn at_creature_step(at: Position) -> Vec<(&'static CreatureOn, &'static Script)> {
    let index = index();
    let here = index.creature_steps.get(&at).into_iter().flatten();
    let near = index
        .creature_step_areas
        .iter()
        .filter(|(on, _)| on.area.is_some_and(|area| area.contains(at)));
    here.chain(near).copied().collect()
}

/// The scripts of this creature's death. The caller compares the area.
#[must_use]
pub fn at_death(creature: &str) -> &'static [(&'static DeathOf, &'static Script)] {
    index()
        .deaths
        .get(creature)
        .map(Vec::as_slice)
        .unwrap_or_default()
}

/// Whether a creature can start a script at all.
#[must_use]
pub fn has_creature_triggers() -> bool {
    let index = index();
    !index.creature_steps.is_empty()
        || !index.creature_step_areas.is_empty()
        || !index.deaths.is_empty()
}

/// The scripts of hits on creatures.
#[must_use]
pub fn of_hurts() -> &'static [(&'static HurtOf, &'static Script)] {
    &index().hurts
}

/// The scripts of items that a player puts on.
#[must_use]
pub fn of_worn() -> &'static [(&'static WornItem, &'static Script)] {
    &index().worn
}

#[must_use]
pub fn repeated() -> &'static [(&'static Every, &'static Script)] {
    &index().every
}

/// The answers of items to the objects that they have no callback row for.
#[must_use]
pub fn of_tools() -> &'static [(&'static ToolOnOther, &'static Script)] {
    &index().tools
}

/// The answers of carried and worn items that a player uses on nothing.
#[must_use]
pub fn of_uses() -> &'static [(&'static UsedItem, &'static Script)] {
    &index().uses
}

/// The scripts after a credit of this callback row.
#[must_use]
pub fn after_credit(callback: &str) -> &'static [&'static Script] {
    index()
        .paid
        .get(callback)
        .map(Vec::as_slice)
        .unwrap_or_default()
}

/// The scripts after the tool of this callback row missed.
#[must_use]
pub fn after_miss(callback: &str) -> &'static [&'static Script] {
    index()
        .missed
        .get(callback)
        .map(Vec::as_slice)
        .unwrap_or_default()
}

/// The scripts after `exchange_worn` made `to` of `from`.
#[must_use]
pub fn after_exchange(from: &'static str, to: &'static str) -> &'static [&'static Script] {
    index()
        .exchanges
        .get(&(from, to))
        .map(Vec::as_slice)
        .unwrap_or_default()
}

/// The scripts after this banker moved the balance of a player that way.
#[must_use]
pub fn after_bank(npc: &str, balance: BalanceMove) -> Vec<&'static Script> {
    let scripts = index().banks.get(npc).map(Vec::as_slice);
    scripts
        .unwrap_or_default()
        .iter()
        .filter(|(moved, _)| *moved == balance)
        .map(|(_, script)| *script)
        .collect()
}

/// A row that a script names and that nothing provides.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct MissingRow {
    pub file: &'static str,
    pub script: &'static str,
    pub row: String,
}

fn missing_of(scripts: &'static [Script], provided: impl Fn(&str) -> bool) -> Vec<MissingRow> {
    let missing: BTreeSet<_> = scripts
        .iter()
        .flat_map(|script| {
            script.named_rows().map(move |row| MissingRow {
                file: &script.file,
                script: &script.key,
                row,
            })
        })
        .filter(|missing| !provided(&missing.row))
        .collect();
    missing.into_iter().collect()
}

/// The rows that the loaded scripts name and that `provided` does not know. Such a script never
/// starts, or never pays.
#[must_use]
pub fn missing_rows(provided: impl Fn(&str) -> bool) -> Vec<MissingRow> {
    missing_of(&mechanic_tables::get().quest_scripts, provided)
}

/// Whether a script pays this callback row. Such a row answers no use and no step itself.
#[must_use]
pub fn credits(callback: &str) -> bool {
    index().credited.contains(callback)
}

#[cfg(test)]
#[path = "quest_scripts_tests.rs"]
mod tests;
