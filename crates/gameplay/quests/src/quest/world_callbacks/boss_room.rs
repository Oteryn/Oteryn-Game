//! Boss lever fights described by content rows: one rule list per fight, run by the
//! shared encounter owner (Crystal data/libs/functions/boss_lever.lua plus the fight's
//! own creature scripts).
use super::effects::{Encounter, EncounterMonster, EncounterPhase};
use super::{Callback, Position};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Mutex;

const MAX_LIMIT_MS: u32 = 3_600_000;
const MAX_COOLDOWN_S: u32 = 30 * 24 * 60 * 60;
const MAX_RULES: usize = 64;
const MAX_ACTIONS: usize = 16;
const MAX_SPOTS: usize = 256;
/// Most creatures one fight may own at the same time.
pub const MAX_FIGHT_CREATURES: u16 = 64;

/// When the donor writes the boss cooldown.
#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum BossCharge {
    /// For the whole team, with its teleport into the room.
    #[default]
    Entry,
    /// For everyone who damaged the boss, with its death.
    Kill,
}

/// A quest track every team member needs.
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct BossGate {
    pub quest: String,
    pub track: String,
    pub minimum: i64,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct BossRoom {
    pub exit: Position,
    /// Nobody is brought in or sent out: whoever stands in the room when the object is
    /// used fights, others may join, and the fight always lasts `limit_ms`.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub open: bool,
    pub limit_ms: u32,
    /// How long the winners may stay.
    pub after_kill_ms: u32,
    pub cooldown_s: u32,
    #[serde(default)]
    pub charge: BossCharge,
    #[serde(default = "one")]
    pub minimum_players: u8,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gate: Option<BossGate>,
    /// Further areas of the room, for example on another floor.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub annexes: Vec<[Position; 2]>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fight: Option<BossFight>,
    /// Another boss per server-save weekday, in place of `fight` and the room's monsters.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub rotation: Vec<BossDay>,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct BossDay {
    /// Monday is 0.
    pub days: Vec<u8>,
    pub monsters: Vec<EncounterMonster>,
    pub fight: BossFight,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct BossFight {
    /// Cooldown ledger key, `oteryn:boss.<name>`.
    pub boss_key: String,
    /// The creature the lever names; its quest guardian gives way to this fight.
    pub boss: String,
    /// The fight is won when every entry has its deaths.
    pub win: Vec<BossWin>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub portal: Option<BossPortal>,
    /// Creatures that the server's own creature scripts bring into this room (the next
    /// Thorn Knight, the returning Anomaly). They join the fight when they appear.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub native: Vec<String>,
    /// Creatures that come by other ways, such as the summons of the boss. They join the
    /// fight as soon as they stand in the room.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub joins: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub rules: Vec<BossRule>,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct BossWin {
    pub creature: String,
    #[serde(default = "one")]
    pub deaths: u8,
    /// Other forms of this creature; the death of any form counts.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub forms: Vec<String>,
}

impl BossWin {
    pub fn names(&self, creature: &str) -> bool {
        self.creature == creature || self.forms.iter().any(|form| form == creature)
    }
}

/// The way out that opens with the victory.
#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct BossPortal {
    pub at: Position,
    pub to: Position,
    pub item: u16,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct BossRule {
    pub when: BossWhen,
    #[serde(default)]
    pub delay_ms: u32,
    /// A random part added to `delay_ms`.
    #[serde(default)]
    pub jitter_ms: u32,
    /// Run again after this time.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub every_ms: Option<u32>,
    /// How many runs one trigger starts with `every_ms`; 0 has no end.
    #[serde(default)]
    pub times: u16,
    /// Every condition must hold when the rule runs; a run without them is skipped.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub only_if: Vec<BossCondition>,
    pub actions: Vec<BossAction>,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum BossWhen {
    /// The team arrives.
    Start,
    /// Every `count`-th death of the creature.
    Death {
        creature: String,
        #[serde(default = "one_u16")]
        count: u16,
    },
    /// Once, the first time the creature stands at or below this health.
    Below { creature: String, percent: u8 },
    /// The same mark in health points.
    BelowPoints { creature: String, health: u32 },
    /// Each time the last living one of these creatures is gone.
    Cleared { creatures: Vec<String> },
    /// Each time one of these creatures is there after none was.
    Appears { creatures: Vec<String> },
    /// Each time the creature came to a tile that holds the object `item`.
    Step { creature: String, item: u16 },
    /// Each time the creature is back at full health.
    Full { creature: String },
    /// Each time the creature lost this part of its maximum health; healing gives none back.
    Lost { creature: String, percent: u8 },
    /// Each second in which the creature lost health.
    Hurt { creature: String },
    /// Once, when participants used the object `item` on every one of these tiles. The
    /// place of the event is the tile used last.
    Used { positions: Vec<Position>, item: u16 },
    /// Each time the time of this mark ran out; ending the mark early does not count.
    Faded { mark: String },
    /// Each time a participant uses one of these carried items on the creature. The use takes
    /// one of the item. Rules with the same words here share the use, in their order.
    UsedOn {
        creature: String,
        tools: Vec<BossTool>,
        /// The first of these whose condition holds stops the use with its text.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        refusals: Vec<BossRefusal>,
        /// The answer to a player whose vocation does not fit the item.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        wrong_vocation: Option<String>,
    },
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct BossTool {
    /// `oteryn:item.tibia.i<id>`.
    pub item: String,
    /// One of [`VOCATIONS`]: only players of it, promoted or not, may use the item.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub vocation: Option<String>,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct BossRefusal {
    pub when: BossCondition,
    pub text: String,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum BossCondition {
    Alive {
        creature: String,
    },
    Absent {
        creature: String,
    },
    /// A living one stands inside this rectangle.
    Within {
        creature: String,
        min: Position,
        max: Position,
    },
    /// A living one stands on a tile that holds the object `item`.
    On {
        creature: String,
        item: u16,
    },
    /// The health part of `creature` is more than `points` percent below that of `other`.
    Behind {
        creature: String,
        other: String,
        points: u8,
    },
    /// Both live, at most `tiles` tiles from each other.
    Near {
        creature: String,
        other: String,
        tiles: u8,
    },
    /// A living one has between `min` and `max` health points.
    Health {
        creature: String,
        min: u32,
        max: u32,
    },
    /// The tile of the event lies in this rectangle.
    Place {
        min: Position,
        max: Position,
    },
    /// The mark is set (`on`) or not set.
    Marked {
        mark: String,
        on: bool,
    },
    /// So many of them died in this fight.
    Deaths {
        creature: String,
        min: u16,
        max: u16,
    },
    /// The counter stands in this range; a counter nobody touched stands at 0.
    Counter {
        counter: String,
        min: u16,
        max: u16,
    },
    /// So many of these creatures live now, together.
    Group {
        creatures: Vec<String>,
        min: u16,
        max: u16,
        /// Only the ones inside this rectangle.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        within: Option<[Position; 2]>,
    },
    /// A living player stands inside this rectangle.
    Visitor {
        min: Position,
        max: Position,
    },
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum BossPlace {
    /// Exactly these tiles.
    Spots(Vec<Position>),
    /// Random free tiles of this rectangle.
    Area { min: Position, max: Position },
    /// Every tile of this rectangle that holds the object `item`.
    Items {
        min: Position,
        max: Position,
        item: u16,
    },
    /// The tile of each living one.
    Creature(String),
    /// Where the creature of the trigger stood or the used object stands; with a `count`
    /// above one, random free tiles within three tiles of it.
    Here,
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum BossHealth {
    #[default]
    Full,
    /// The health points of the previous form.
    Keep,
    /// The health this creature had when it last left the fight alive; full the first time.
    Saved,
    Percent(u8),
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct BossMove {
    pub min: Position,
    pub max: Position,
    pub to: Position,
    /// Only the players on a tile that holds this object.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub item: Option<u16>,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum BossAction {
    Spawn {
        creature: String,
        /// Other creatures; each new one is `creature` or one of these, at random.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        or: Vec<String>,
        at: BossPlace,
        /// Creatures for an area; every spot gets one.
        #[serde(default = "one_u16")]
        count: u16,
        /// Never more living ones than this; 0 has no limit of its own.
        #[serde(default)]
        at_most: u16,
        #[serde(default)]
        health: BossHealth,
        /// The creature leaves without a death after this time.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        lifetime_ms: Option<u32>,
    },
    /// Every living `from` turns into `to` on its tile.
    Become {
        from: String,
        to: String,
        #[serde(default)]
        health: BossHealth,
        /// Only the one on the tile of the event.
        #[serde(default)]
        here: bool,
    },
    /// One creature per player in the room, chosen by the player's vocation, on free tiles
    /// at the place. `counter` then holds how many came.
    SpawnForPlayers {
        /// Each of [`VOCATIONS`] with its creature; a player without one brings none.
        by_vocation: BTreeMap<String, String>,
        at: BossPlace,
        counter: String,
    },
    /// Every living one leaves without a death; its health is saved.
    Remove {
        creature: String,
        /// Only the ones inside this rectangle.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        within: Option<[Position; 2]>,
    },
    Heal {
        creature: String,
        amount: [u32; 2],
    },
    /// Each living healer heals the first hurt one of `targets` at most `tiles` tiles away.
    Mend {
        healer: String,
        targets: Vec<String>,
        tiles: u8,
        amount: [u32; 2],
        #[serde(default)]
        effect: u16,
    },
    /// Lower the health, at most to one point, without a kill and without credit.
    Lower {
        creature: String,
        amount: [u32; 2],
    },
    /// Give the creature as many health points as `other` has now.
    Match {
        creature: String,
        other: String,
    },
    /// Remember this name for the given time; a new run starts the time again and 0 ends it.
    Mark {
        mark: String,
        for_ms: u32,
    },
    /// Change a counter; it never falls below 0.
    Count {
        counter: String,
        by: i16,
    },
    /// Attackers take this part of their damage themselves; 0 ends it.
    Reflect {
        creature: String,
        percent: u8,
    },
    /// Damage reduction in percent; 100 is immune, 0 ends it.
    Guard {
        creature: String,
        percent: u8,
    },
    /// Forbid the creature to walk, or allow it again.
    Hold {
        creature: String,
        still: bool,
    },
    /// Damage to every player within `radius` tiles of the place.
    Strike {
        at: BossPlace,
        #[serde(default)]
        radius: u8,
        /// Random tiles of an area.
        #[serde(default = "one_u16")]
        count: u16,
        kind: String,
        amount: [u32; 2],
        #[serde(default)]
        effect: u16,
    },
    Say {
        creature: String,
        text: String,
        #[serde(default)]
        yell: bool,
    },
    /// A message to every player in the room.
    Tell {
        text: String,
    },
    Effect {
        at: BossPlace,
        effect: u16,
    },
    Relocate {
        creature: String,
        to: Position,
    },
    /// Move the players of each rectangle at the same moment.
    Carry {
        moves: Vec<BossMove>,
    },
    /// Put a fight-owned object on each tile; the end of the fight takes it away.
    Place {
        at: Vec<Position>,
        item: u16,
    },
    /// Take such an object away again.
    Take {
        at: Vec<Position>,
        item: u16,
    },
    /// Turn an object of the map on each tile into another one; the end of the fight turns
    /// it back.
    Swap {
        at: Vec<Position>,
        from: u16,
        to: u16,
        /// Only so many random ones of the tiles; 0 takes them all.
        #[serde(default)]
        pick: u16,
    },
}

const fn one() -> u8 {
    1
}

const fn one_u16() -> u16 {
    1
}

/// Base vocations as rows write them.
pub const VOCATIONS: [&str; 5] = ["sorcerer", "druid", "paladin", "knight", "monk"];

pub const STRIKE_KINDS: [&str; 10] = [
    "undefined",
    "physical",
    "energy",
    "fire",
    "earth",
    "ice",
    "holy",
    "death",
    "life_drain",
    "mana_drain",
];

impl BossRoom {
    /// The fight of a room without a rotation, or of a room resolved for its day.
    pub fn current(&self) -> Option<&BossFight> {
        self.fight.as_ref()
    }

    /// Whether any day of this room fights this creature.
    pub fn owns(&self, creature: &str) -> bool {
        self.fight
            .iter()
            .chain(self.rotation.iter().map(|day| &day.fight))
            .any(|fight| fight.boss == creature || fight.win.iter().any(|win| win.names(creature)))
    }

    pub(super) fn valid(&self, encounter: &Encounter, in_room: &dyn Fn(Position) -> bool) -> bool {
        let floor = |at: Position| (-15..=0).contains(&at.floor);
        let shared = floor(self.exit)
            && !in_room(self.exit)
            && (1..=MAX_LIMIT_MS).contains(&self.limit_ms)
            && self.after_kill_ms <= self.limit_ms
            && self.cooldown_s <= MAX_COOLDOWN_S
            && (self.cooldown_s > 0 || self.charge == BossCharge::Entry)
            && if self.open {
                // Without an entry there is nobody to check, charge or bring in.
                encounter.players.is_empty()
                    && encounter.monsters.is_empty()
                    && self.annexes.is_empty()
                    && self.rotation.is_empty()
                    && self.minimum_players == 1
                    && self.cooldown_s == 0
                    && self.charge == BossCharge::Entry
                    && self.gate.is_none()
            } else {
                (1..=encounter.players.len()).contains(&usize::from(self.minimum_players))
            }
            && self.annexes.len() <= 4
            && self
                .annexes
                .iter()
                .all(|&[min, max]| floor(min) && rectangle(min, max))
            && self.gate.as_ref().is_none_or(|gate| {
                super::super::valid_quest_key(&gate.quest)
                    && super::super::valid_quest_key(&gate.track)
                    && gate.minimum > 0
            });
        shared
            && match (&self.fight, self.rotation.is_empty()) {
                (Some(fight), true) => {
                    self.open == encounter.monsters.is_empty()
                        && fight.valid(&encounter.monsters, in_room)
                }
                (None, false) => {
                    let days: Vec<_> = self.rotation.iter().flat_map(|day| &day.days).collect();
                    encounter.monsters.is_empty()
                        && days.len() == 7
                        && days.iter().all(|day| **day < 7)
                        && days.iter().collect::<BTreeSet<_>>().len() == 7
                        && self.rotation.iter().all(|day| {
                            let spots: BTreeSet<_> =
                                day.monsters.iter().map(|m| m.position).collect();
                            !day.monsters.is_empty()
                                && spots.len() == day.monsters.len()
                                && encounter.players.iter().all(|pad| !spots.contains(&pad.to))
                                && day.monsters.iter().all(|monster| in_room(monster.position))
                                && day.fight.valid(&day.monsters, in_room)
                        })
                }
                _ => false,
            }
    }
}

impl Encounter {
    /// The rectangles of the room; the first one is `room_min` to `room_max`.
    pub fn areas(&self) -> impl Iterator<Item = [Position; 2]> + '_ {
        let annexes = match &self.phase {
            Some(EncounterPhase::BossRoom(room)) => room.annexes.as_slice(),
            _ => &[],
        };
        std::iter::once([self.room_min, self.room_max]).chain(annexes.iter().copied())
    }
}

impl Callback {
    /// This lever with the boss of the given weekday (Monday is 0) in place of its rotation.
    pub fn for_weekday(&self, day: usize) -> Option<Self> {
        let Some(EncounterPhase::BossRoom(room)) = &self.effects.encounter.as_ref()?.phase else {
            return None;
        };
        let today = room
            .rotation
            .iter()
            .find(|entry| entry.days.iter().any(|at| usize::from(*at) == day))?
            .clone();
        let mut resolved = self.clone();
        let encounter = resolved.effects.encounter.as_mut()?;
        encounter.monsters = today.monsters;
        if let Some(EncounterPhase::BossRoom(room)) = &mut encounter.phase {
            room.rotation.clear();
            room.fight = Some(today.fight);
        }
        Some(resolved)
    }
}

/// One shared copy of a text or key from a loaded row. The number of rows bounds it.
pub fn interned(text: &str) -> &'static str {
    static TEXTS: Mutex<BTreeSet<&'static str>> = Mutex::new(BTreeSet::new());
    let mut texts = TEXTS
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    if let Some(found) = texts.get(text) {
        return found;
    }
    let kept: &'static str = Box::leak(text.to_owned().into_boxed_str());
    texts.insert(kept);
    kept
}

fn rectangle(min: Position, max: Position) -> bool {
    min.floor == max.floor && min.x <= max.x && min.y <= max.y
}

fn creature_key(key: &str) -> bool {
    key.starts_with("oteryn:creature.") && super::super::valid_quest_key(key)
}

fn text(text: &str) -> bool {
    (1..=255).contains(&text.len())
}

/// The names that the rules of one fight may use.
struct Names<'a> {
    known: BTreeSet<&'a str>,
    marks: BTreeSet<&'a str>,
    counters: BTreeSet<&'a str>,
}

impl BossFight {
    fn valid(&self, monsters: &[EncounterMonster], in_room: &dyn Fn(Position) -> bool) -> bool {
        // Every creature a rule names must be able to appear, so a misspelled key refuses.
        let mut known: BTreeSet<&str> = monsters.iter().map(|m| m.creature.as_str()).collect();
        known.extend(self.native.iter().chain(&self.joins).map(String::as_str));
        let mut marks = BTreeSet::new();
        let mut counters = BTreeSet::new();
        for action in self.rules.iter().flat_map(|rule| &rule.actions) {
            known.extend(action.brings());
            match action {
                BossAction::Mark { mark, .. } => marks.insert(mark.as_str()),
                BossAction::Count { counter, .. } | BossAction::SpawnForPlayers { counter, .. } => {
                    counters.insert(counter.as_str())
                }
                _ => false,
            };
        }
        let names = Names {
            known,
            marks,
            counters,
        };
        let known = &names.known;
        // One creature belongs to one entry, or a single death would count twice.
        let mut named = BTreeSet::new();
        monsters.len() <= 16
            && self.native.len() <= 16
            && self.joins.len() <= 16
            && monsters
                .iter()
                .all(|monster| monster.alternatives.is_empty())
            && known.iter().all(|key| creature_key(key))
            && self
                .boss_key
                .strip_prefix("oteryn:boss.")
                .is_some_and(|name| !name.is_empty())
            && super::super::valid_quest_key(&self.boss_key)
            && known.contains(self.boss.as_str())
            && (1..=8).contains(&self.win.len())
            && self
                .win
                .iter()
                .flat_map(|win| std::iter::once(&win.creature).chain(&win.forms))
                .all(|creature| known.contains(creature.as_str()) && named.insert(creature))
            && self.win.iter().all(|win| win.deaths > 0)
            && self.portal.is_none_or(|portal| {
                in_room(portal.at) && (-15..=0).contains(&portal.to.floor) && portal.item > 0
            })
            && self.rules.len() <= MAX_RULES
            && self.rules.iter().all(|rule| rule.valid(&names, in_room))
    }
}

impl BossRule {
    fn valid(&self, names: &Names<'_>, in_room: &dyn Fn(Position) -> bool) -> bool {
        let known = &names.known;
        let named = |creature: &String| known.contains(creature.as_str());
        let percent = |percent: &u8| (1..100).contains(percent);
        let here = !matches!(
            self.when,
            BossWhen::Start
                | BossWhen::Cleared { .. }
                | BossWhen::Appears { .. }
                | BossWhen::Faded { .. }
        );
        self.delay_ms <= MAX_LIMIT_MS
            && self.jitter_ms <= MAX_LIMIT_MS
            && self
                .every_ms
                .is_none_or(|every| (1_000..=MAX_LIMIT_MS).contains(&every))
            && (self.every_ms.is_some() || self.times <= 1)
            && self.only_if.len() <= 16
            && (1..=MAX_ACTIONS).contains(&self.actions.len())
            && match &self.when {
                BossWhen::Start => true,
                BossWhen::Faded { mark } => names.marks.contains(mark.as_str()),
                BossWhen::Death { creature, count } => named(creature) && *count > 0,
                BossWhen::Below {
                    creature,
                    percent: at,
                }
                | BossWhen::Lost {
                    creature,
                    percent: at,
                } => named(creature) && percent(at),
                BossWhen::BelowPoints { creature, health } => named(creature) && *health > 0,
                BossWhen::Cleared { creatures } | BossWhen::Appears { creatures } => {
                    (1..=16).contains(&creatures.len()) && creatures.iter().all(named)
                }
                BossWhen::Hurt { creature } | BossWhen::Full { creature } => named(creature),
                BossWhen::Step { creature, item } => named(creature) && *item > 0,
                BossWhen::Used { positions, item } => spots(positions, 16, in_room) && *item > 0,
                BossWhen::UsedOn {
                    creature,
                    tools,
                    refusals,
                    wrong_vocation,
                } => {
                    let items: BTreeSet<_> = tools.iter().map(|tool| &tool.item).collect();
                    named(creature)
                        && (1..=16).contains(&tools.len())
                        && items.len() == tools.len()
                        && items.iter().all(|item| {
                            item.starts_with("oteryn:item.") && super::super::valid_quest_key(item)
                        })
                        && tools.iter().all(|tool| {
                            tool.vocation.as_ref().is_none_or(|vocation| {
                                VOCATIONS.contains(&vocation.as_str()) && wrong_vocation.is_some()
                            })
                        })
                        && wrong_vocation.as_deref().is_none_or(text)
                        && refusals.len() <= 8
                        && refusals.iter().all(|refusal| {
                            refusal.when.valid(names, here, in_room) && text(&refusal.text)
                        })
                }
            }
            && self
                .only_if
                .iter()
                .all(|condition| condition.valid(names, here, in_room))
            && self
                .actions
                .iter()
                .all(|action| action.valid(known, here, in_room))
    }
}

impl BossCondition {
    fn valid(&self, names: &Names<'_>, here: bool, in_room: &dyn Fn(Position) -> bool) -> bool {
        let named = |creature: &String| names.known.contains(creature.as_str());
        match self {
            Self::Alive { creature } | Self::Absent { creature } => named(creature),
            Self::Within { creature, min, max } => {
                named(creature) && in_room(*min) && in_room(*max) && rectangle(*min, *max)
            }
            Self::Deaths { creature, min, max } => named(creature) && min <= max,
            Self::Near {
                creature, other, ..
            } => named(creature) && named(other) && creature != other,
            Self::Health { creature, min, max } => named(creature) && *max > 0 && min <= max,
            Self::Place { min, max } => {
                here && in_room(*min) && in_room(*max) && rectangle(*min, *max)
            }
            Self::Marked { mark, .. } => names.marks.contains(mark.as_str()),
            Self::On { creature, item } => named(creature) && *item > 0,
            Self::Behind {
                creature,
                other,
                points,
            } => named(creature) && named(other) && creature != other && (1..100).contains(points),
            Self::Counter { counter, min, max } => {
                names.counters.contains(counter.as_str()) && min <= max
            }
            Self::Visitor { min, max } => in_room(*min) && in_room(*max) && rectangle(*min, *max),
            Self::Group {
                creatures,
                min,
                max,
                within,
            } => {
                (1..=16).contains(&creatures.len())
                    && creatures.iter().all(named)
                    && creatures.iter().collect::<BTreeSet<_>>().len() == creatures.len()
                    && min <= max
                    && within.is_none_or(|[min, max]| {
                        in_room(min) && in_room(max) && rectangle(min, max)
                    })
            }
        }
    }
}

fn spots(points: &[Position], most: usize, in_room: &dyn Fn(Position) -> bool) -> bool {
    (1..=most).contains(&points.len())
        && points.iter().all(|point| in_room(*point))
        && points.iter().collect::<BTreeSet<_>>().len() == points.len()
}

impl BossPlace {
    fn valid(
        &self,
        known: &BTreeSet<&str>,
        here: bool,
        in_room: &dyn Fn(Position) -> bool,
    ) -> bool {
        match self {
            Self::Spots(points) => spots(points, MAX_SPOTS, in_room),
            Self::Area { min, max } => in_room(*min) && in_room(*max) && rectangle(*min, *max),
            Self::Items { min, max, item } => {
                in_room(*min) && in_room(*max) && rectangle(*min, *max) && *item > 0
            }
            Self::Creature(creature) => known.contains(creature.as_str()),
            Self::Here => here,
        }
    }
}

impl BossAction {
    /// The creatures that this action brings into the room.
    pub fn brings(&self) -> impl Iterator<Item = &str> {
        let (first, more, each) = match self {
            Self::Spawn { creature, or, .. } => (Some(creature), or.as_slice(), None),
            Self::Become { to, .. } => (Some(to), &[][..], None),
            Self::SpawnForPlayers { by_vocation, .. } => (None, &[][..], Some(by_vocation)),
            _ => (None, &[][..], None),
        };
        first
            .into_iter()
            .chain(more)
            .chain(each.into_iter().flat_map(BTreeMap::values))
            .map(String::as_str)
    }

    fn valid(
        &self,
        known: &BTreeSet<&str>,
        here: bool,
        in_room: &dyn Fn(Position) -> bool,
    ) -> bool {
        let named = |creature: &String| known.contains(creature.as_str());
        let range = |[low, high]: &[u32; 2]| *low > 0 && low <= high && *high <= 10_000_000;
        let health = |health: &BossHealth| match health {
            BossHealth::Percent(percent) => (1..=100).contains(percent),
            _ => true,
        };
        match self {
            Self::Spawn {
                or,
                at,
                count,
                at_most,
                health: start,
                lifetime_ms,
                ..
            } => {
                at.valid(known, here, in_room)
                    && (1..=MAX_FIGHT_CREATURES).contains(count)
                    && *at_most <= MAX_FIGHT_CREATURES
                    && or.len() <= 8
                    && health(start)
                    && *start != BossHealth::Keep
                    && lifetime_ms.is_none_or(|life| (1_000..=MAX_LIMIT_MS).contains(&life))
            }
            Self::Become {
                from,
                to,
                health: start,
                here: only,
            } => named(from) && from != to && health(start) && (here || !only),
            Self::SpawnForPlayers {
                by_vocation,
                at,
                counter,
            } => {
                !by_vocation.is_empty()
                    && by_vocation
                        .keys()
                        .all(|vocation| VOCATIONS.contains(&vocation.as_str()))
                    && at.valid(known, here, in_room)
                    && text(counter)
            }
            Self::Remove { creature, within } => {
                named(creature)
                    && within.is_none_or(|[min, max]| {
                        in_room(min) && in_room(max) && rectangle(min, max)
                    })
            }
            Self::Mend {
                healer,
                targets,
                tiles,
                amount,
                ..
            } => {
                named(healer)
                    && (1..=16).contains(&targets.len())
                    && targets.iter().all(named)
                    && *tiles <= 15
                    && range(amount)
            }
            Self::Count { counter, by } => text(counter) && *by != 0,
            Self::Reflect { creature, percent } => named(creature) && *percent <= 100,
            Self::Heal { creature, amount } | Self::Lower { creature, amount } => {
                named(creature) && range(amount)
            }
            Self::Match { creature, other } => named(creature) && named(other) && creature != other,
            Self::Mark { mark, for_ms } => {
                text(mark) && (*for_ms == 0 || (1_000..=MAX_LIMIT_MS).contains(for_ms))
            }
            Self::Guard { creature, percent } => named(creature) && *percent <= 100,
            Self::Hold { creature, .. } => named(creature),
            Self::Strike {
                at,
                radius,
                count,
                kind,
                amount,
                ..
            } => {
                at.valid(known, here, in_room)
                    && *radius <= 15
                    && (1..=MAX_FIGHT_CREATURES).contains(count)
                    && STRIKE_KINDS.contains(&kind.as_str())
                    && range(amount)
            }
            Self::Say {
                creature,
                text: line,
                ..
            } => named(creature) && text(line),
            Self::Tell { text: line } => text(line),
            Self::Effect { at, effect } => at.valid(known, here, in_room) && *effect > 0,
            Self::Relocate { creature, to } => named(creature) && in_room(*to),
            Self::Carry { moves } => {
                (1..=8).contains(&moves.len())
                    && moves.iter().all(|step| {
                        in_room(step.min)
                            && in_room(step.max)
                            && in_room(step.to)
                            && step.item != Some(0)
                            && rectangle(step.min, step.max)
                    })
            }
            Self::Place { at, item } | Self::Take { at, item } => {
                spots(at, MAX_SPOTS, in_room) && *item > 0
            }
            Self::Swap { at, from, to, pick } => {
                spots(at, MAX_SPOTS, in_room)
                    && *from > 0
                    && *to > 0
                    && from != to
                    && usize::from(*pick) < at.len()
            }
        }
    }
}

#[cfg(test)]
#[path = "boss_room_tests.rs"]
mod tests;
