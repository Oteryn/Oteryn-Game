//! Shared-room puzzle effects: a timed tile swap, its close and requirement,
//! a room-wide ejection, source-form rules and stored-phase branches.
use super::{ActorKind, Callback, Position, Trigger};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

/// The most tiles one timed swap replaces.
use crate::quest::native_facts::facts;
facts! {
    "../../../../../../content/quests/native-facts/puzzle-fuses.json",
    BURNING: u16,
    LIT: u16,
}

#[test]
fn loads_puzzle_fuses() -> Result<(), serde_json::Error> {
    let parsed: serde_json::Value = serde_json::from_str(include_str!(
        "../../../../../../content/quests/native-facts/puzzle-fuses.json"
    ))?;
    assert_eq!(parsed, serde_json::json!({"BURNING":BURNING,"LIT":LIT}));
    Ok(())
}

pub const MAX_SWAP_TILES: usize = 256;
/// The most items one swapped tile lists.
pub const MAX_SWAP_ITEMS: usize = 8;
const MAX_SWAP_DURATION_MS: u32 = 3_600_000;
const MAX_EJECT_SPAN: u16 = 64;
/// The farthest a committed Use credits other players.
const MAX_CREDIT_RADIUS: u8 = 8;
const MAX_GATHERING: usize = 8;
/// The items of the `fuse` rows, burning and lit. The map facts know them without a base tile.
pub const FUSE_ITEMS: [u16; 2] = [BURNING, LIT];
const MAX_BLAST_RADIUS: u8 = 6;
const MAX_FUSE_TEXT: usize = 64;
const MAX_DEATH_LINES: usize = 8;
const MAX_DEATH_LINE: usize = 255;

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct SwapTile {
    pub position: Position,
    /// Appearance ids, bottom first. Without a leading ground the authored ground stays.
    pub items: Vec<u16>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub blocked: bool,
}

/// Replaces the listed tiles for a bounded time; the authored map returns after it.
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct TimedSwap {
    pub swap: String,
    pub duration_ms: u32,
    /// Refuse the whole callback while this swap is open instead of keeping it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub refuse_while_open: bool,
    pub tiles: Vec<SwapTile>,
}

impl TimedSwap {
    fn valid(&self) -> bool {
        valid_name(&self.swap)
            && (1_000..=MAX_SWAP_DURATION_MS).contains(&self.duration_ms)
            && (1..=MAX_SWAP_TILES).contains(&self.tiles.len())
            && self
                .tiles
                .iter()
                .map(|tile| tile.position)
                .collect::<BTreeSet<_>>()
                .len()
                == self.tiles.len()
            && self.tiles.iter().all(|tile| {
                valid_floor(tile.position)
                    && (1..=MAX_SWAP_ITEMS).contains(&tile.items.len())
                    && tile.items.iter().all(|item| *item != 0)
            })
    }
}

/// Moves every player inside the single-floor rectangle to `destination`.
#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct EjectPlayers {
    pub minimum: Position,
    pub maximum: Position,
    pub destination: Position,
    /// Monsters inside go to the destination too, or to a free tile beside it.
    #[serde(default, skip_serializing_if = "super::is_false")]
    pub creatures: bool,
}

impl EjectPlayers {
    #[must_use]
    pub fn contains(&self, position: Position) -> bool {
        self.minimum.floor == position.floor
            && (self.minimum.x..=self.maximum.x).contains(&position.x)
            && (self.minimum.y..=self.maximum.y).contains(&position.y)
    }

    fn valid(&self) -> bool {
        valid_floor(self.minimum)
            && valid_floor(self.destination)
            && self.minimum.floor == self.maximum.floor
            && self
                .maximum
                .x
                .checked_sub(self.minimum.x)
                .is_some_and(|span| span < MAX_EJECT_SPAN)
            && self
                .maximum
                .y
                .checked_sub(self.minimum.y)
                .is_some_and(|span| span < MAX_EJECT_SPAN)
            && !self.contains(self.destination)
    }
}

fn valid_floor(position: Position) -> bool {
    (-15..=0).contains(&position.floor)
}

/// Where one player of a gathering stands and where it goes.
#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct GatheringStation {
    pub from: Position,
    pub to: Position,
}

/// The players on the stations pass when the last one steps on. The first station is the
/// native source of the row.
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Gathering {
    pub stations: Vec<GatheringStation>,
    /// A player without the storage values must carry this item. Nobody loses it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub carries: Option<String>,
    /// The magic effect on every destination.
    pub effect: u16,
}

impl Gathering {
    pub fn stands_at(&self, position: Position) -> bool {
        self.stations.iter().any(|station| station.from == position)
    }

    fn valid(&self, callback: &Callback) -> bool {
        let native = callback.selector.native.as_ref();
        (2..=MAX_GATHERING).contains(&self.stations.len())
            && self.stations.iter().enumerate().all(|(index, station)| {
                valid_floor(station.from)
                    && valid_floor(station.to)
                    && !self.stands_at(station.to)
                    && !self.stations[..index]
                        .iter()
                        .any(|other| other.from == station.from)
            })
            && native.is_some_and(|native| native.position == self.stations[0].from)
            && self.carries.as_deref().is_none_or(|item| {
                item.starts_with("oteryn:item.") && crate::quest::valid_quest_key(item)
            })
            && (1..=super::MAX_MAGIC_EFFECT).contains(&self.effect)
            && !callback.return_on_failure
            && credits_only_storage(callback, Trigger::StepIn, false)
            && callback.storage.iter().any(|state| state.at_least)
    }
}

/// An item without an owner that burns down where the players push it, such as the
/// barrels of the Dangerous Depths.
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct FuseItem {
    pub item: u16,
    /// What it turns into for the last `lit_ms`.
    pub lit: u16,
    pub position: Position,
    pub burn_ms: u32,
    pub lit_ms: u32,
    pub radius: u8,
    pub effect: u16,
    pub lit_text: String,
    pub blast_text: String,
}

impl FuseItem {
    fn valid(&self, callback: &Callback) -> bool {
        let text = |text: &str| (1..=MAX_FUSE_TEXT).contains(&text.len());
        FUSE_ITEMS.contains(&self.item)
            && FUSE_ITEMS.contains(&self.lit)
            && self.item != self.lit
            && valid_floor(self.position)
            && (1_000..=600_000).contains(&self.burn_ms)
            && (1_000..=10_000).contains(&self.lit_ms)
            && self.radius <= MAX_BLAST_RADIUS
            && (1..=super::MAX_MAGIC_EFFECT).contains(&self.effect)
            && text(&self.lit_text)
            && text(&self.blast_text)
            && callback.actor_kind == ActorKind::Player
            && callback.trigger == Trigger::Use
            && callback.selector.native.is_some()
            && !callback.storage.is_empty()
    }
}

/// The room between the native source of its row and `to`, both inclusive.
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct BlastRoom {
    /// The key of the row with the `fuse`.
    pub fuse: String,
    pub to: Position,
}

impl BlastRoom {
    #[must_use]
    pub fn contains(&self, callback: &Callback, position: Position) -> bool {
        callback.selector.native.as_ref().is_some_and(|native| {
            let from = native.position;
            position.floor == from.floor
                && (from.x..=self.to.x).contains(&position.x)
                && (from.y..=self.to.y).contains(&position.y)
        })
    }

    fn valid(&self, callback: &Callback) -> bool {
        self.contains(callback, self.to)
            && crate::quest::valid_quest_key(&self.fuse)
            && self.fuse != callback.key
            && !callback.return_on_failure
            && credits_only_storage(callback, Trigger::StepIn, true)
            && callback.storage.iter().any(|state| !state.preserve)
    }
}

/// The player leaves a body, reads the lines and wakes at the home temple with full life and
/// mana. Nothing is lost.
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct StagedDeath {
    pub corpse: u16,
    pub corpse_ms: u32,
    pub lines: Vec<String>,
}

impl StagedDeath {
    fn valid(&self, callback: &Callback) -> bool {
        self.corpse != 0
            && (1_000..=600_000).contains(&self.corpse_ms)
            && (1..=MAX_DEATH_LINES).contains(&self.lines.len())
            && self
                .lines
                .iter()
                .all(|line| (1..=MAX_DEATH_LINE).contains(&line.len()))
            && callback.actor_kind == ActorKind::Player
            && callback.trigger == Trigger::StepIn
            && callback.selector.native.is_some()
            && callback.return_on_failure
            && callback.teleport.is_none()
            && !callback.effects.return_home
            // Without a stored change every step would be a new death.
            && callback.storage.iter().any(|state| {
                !state.preserve
                    && !state.read_only
                    && !state.at_least
                    && !(state.minimum..=state.maximum).contains(&state.set)
            })
    }
}

fn valid_name(name: &str) -> bool {
    (1..=64).contains(&name.len())
        && name
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b"-_/".contains(&b))
}

/// Rows of one source that need different forms of it never match together.
pub(super) fn distinct_forms(left: &Callback, right: &Callback) -> bool {
    left.trigger == Trigger::Use
        && right.trigger == Trigger::Use
        && left
            .effects
            .requires_form
            .zip(right.effects.requires_form)
            .is_some_and(|(left, right)| left != right)
}

/// A credited bystander meets no price, reward or world check, so the row may hold
/// nothing but raised and checked storage values, and counters where the row allows them.
fn credits_only_storage(callback: &Callback, trigger: Trigger, counters: bool) -> bool {
    callback.actor_kind == ActorKind::Player
        && callback.trigger == trigger
        && !callback.storage.is_empty()
        && callback.storage.iter().all(|state| {
            [state.at_least, state.preserve, counters && state.increment]
                .iter()
                .filter(|set| **set)
                .count()
                == 1
                && state.set_if.is_none()
                && state.add.is_none()
                && (counters || !state.increment)
                && !state.read_only
        })
        && callback.operation_count() == 0
        && callback.offerings.is_empty()
        && callback.present.is_empty()
        && callback.item_on_target.is_none()
        && callback.item_reward.is_none()
        && callback.achievements.is_empty()
        && callback.experience.is_none()
        && !callback.completes
        && !callback.effects.completes_quest
        && callback.effects.quest_completion.is_none()
        && callback.native_rule.is_none()
        && callback.world_change.is_none()
        && callback.minimum_level.is_none()
        && callback.character_requirements.is_none()
        && !callback.requires_premium
        && !callback.premium_required
        && matches!(super::gated_binding(callback), Ok(None))
}

pub(super) fn valid(callback: &Callback) -> bool {
    let effects = &callback.effects;
    let puzzle = effects.timed_swap.is_some()
        || effects.timed_swap_close.is_some()
        || effects.eject_players.is_some();
    (!puzzle
        || (callback.actor_kind == ActorKind::Player
            && (matches!(callback.trigger, Trigger::Use | Trigger::StepIn)
                || (callback.trigger == Trigger::StepOut
                    && effects.timed_swap.is_none()
                    && effects.timed_swap_close.is_none()))
            && effects.scene.is_none()))
        && effects.timed_swap.as_ref().is_none_or(TimedSwap::valid)
        && effects.timed_swap_close.as_deref().is_none_or(valid_name)
        && effects.requires_swap.as_deref().is_none_or(valid_name)
        && effects
            .requires_form
            .is_none_or(|form| form != 0 && callback.selector.native.is_some())
        && effects
            .eject_players
            .as_ref()
            .is_none_or(EjectPlayers::valid)
        && effects.credit_radius.is_none_or(|radius| {
            (1..=MAX_CREDIT_RADIUS).contains(&radius)
                && credits_only_storage(callback, Trigger::Use, false)
        })
        && effects
            .gathering
            .as_ref()
            .is_none_or(|gathering| gathering.valid(callback))
        && effects
            .fuse
            .as_ref()
            .is_none_or(|fuse| fuse.valid(callback))
        && effects
            .blast_room
            .as_ref()
            .is_none_or(|room| room.valid(callback))
        && effects
            .staged_death
            .as_ref()
            .is_none_or(|death| death.valid(callback))
        && effects
            .reset_to
            .is_none_or(|appearance| appearance != 0 && effects.reset_after_ms.is_some())
        && (!effects.storage_branch
            || (callback.actor_kind == ActorKind::Player
                && callback.trigger == Trigger::Use
                && !callback.storage.is_empty()))
}
