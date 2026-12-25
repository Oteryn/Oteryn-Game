//! Shared-room puzzle effects: a timed tile swap, its close and requirement,
//! a room-wide ejection, source-form rules and stored-phase branches.
use super::{ActorKind, Callback, Position, Trigger};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

/// The most tiles one timed swap replaces.
pub const MAX_SWAP_TILES: usize = 256;
/// The most items one swapped tile lists.
pub const MAX_SWAP_ITEMS: usize = 8;
const MAX_SWAP_DURATION_MS: u32 = 3_600_000;
const MAX_EJECT_SPAN: u16 = 64;
/// The farthest a committed Use credits other players.
const MAX_CREDIT_RADIUS: u8 = 8;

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
/// nothing but raised storage values.
fn credits_only_storage(callback: &Callback) -> bool {
    callback.actor_kind == ActorKind::Player
        && callback.trigger == Trigger::Use
        && !callback.storage.is_empty()
        && callback.storage.iter().all(|state| {
            state.at_least
                && state.set_if.is_none()
                && state.add.is_none()
                && !state.increment
                && !state.preserve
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
            && matches!(callback.trigger, Trigger::Use | Trigger::StepIn)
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
            (1..=MAX_CREDIT_RADIUS).contains(&radius) && credits_only_storage(callback)
        })
        && effects
            .reset_to
            .is_none_or(|appearance| appearance != 0 && effects.reset_after_ms.is_some())
        && (!effects.storage_branch
            || (callback.actor_kind == ActorKind::Player
                && callback.trigger == Trigger::Use
                && !callback.storage.is_empty()))
}
