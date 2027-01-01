//! Crystal Task Board rules. The durable owner supplies calendar, balances and random draws.
//!
//! Reference: Crystal `201189f871d23597b82caf88fd611454a2ddefb8`,
//! `src/io/ioweeklytasks.cpp` and `src/io/iobountytasks.cpp`.

use std::{
    collections::{BTreeMap, BTreeSet},
    sync::OnceLock,
};

use serde::{Deserialize, Serialize};

use super::{BOUNTY_POINTS, ELITE_BOUNTY_POINTS, POINTS, TALISMAN_PATHS};

#[path = "task_board_catalogue.rs"]
mod catalogue;
pub use catalogue::{
    DELIVERY_ITEMS, RETIRED_DELIVERY_ITEMS, SHOP_OFFERS, TaskBoardShopKind, TaskBoardShopOffer,
    WeeklyDeliveryItem,
};

#[path = "task_board_elite.rs"]
pub mod elite;

pub const SOULSEALS: &str = super::DATA.soulseals;
pub const BOARD_REVISION: &str = super::DATA.board_revision;
/// Crystal iobountytasks.hpp:143; PR #2764 ANSWER 6543406906 rejects wrapping.
pub const MAX_BOUNTY_POINTS: u32 = u32::MAX;
/// Crystal ioweeklytasks.hpp:148; independent of the historical 1e9 track bound.
pub const MAX_SOULSEALS: u32 = u32::MAX;
/// Winter Update 2026 client: "You can store up to 10 Reroll Tokens at a time."
/// Credits stop at this balance; a larger historical balance is kept, not clawed back.
pub const MAX_REROLL_TOKENS: u64 = 10;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct TaskBoardData {
    pub weekly: Option<WeeklyBoard>,
    pub bounty: BountyBoard,
    pub expansion: bool,
    /// An index of this shop's completed one-time purchases, not cosmetic authority.
    pub shop_purchases: BTreeSet<u16>,
    /// Paid bonus points read by the existing Wheel allocation owner.
    pub promotion_points: u16,
    /// Committed server-save day of the most recent Task Board token claim.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub daily_bounty_claim_day: Option<i64>,
    /// Oldest first. Unknown acquisition days cover legacy stock and grants
    /// from the separate reward wall. The shared ledger still owns quantity.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub reroll_token_days: Vec<Option<i64>>,
}

impl TaskBoardData {
    /// A claim on or ahead of the committed day blocks another daily claim.
    #[must_use]
    pub fn daily_bounty_claimed_for_committed_reset(&self, reset_day: i64) -> bool {
        self.daily_bounty_claim_day
            .is_some_and(|previous| previous >= reset_day)
    }

    /// Crystal iobountytasks.cpp:760-780: bonuses end at the completing kill.
    #[must_use]
    pub fn active_talisman_bonuses(
        &self,
        tracks: &BTreeMap<String, i64>,
        race: &str,
        equipped: bool,
    ) -> [i64; 4] {
        if !equipped
            || self.bounty.state != BountyStatus::Active
            || !self
                .bounty
                .active
                .as_ref()
                .is_some_and(|task| task.race == race)
        {
            return [0; 4];
        }
        std::array::from_fn(|path| {
            super::talisman_bonus(path, tracks.get(TALISMAN_PATHS[path]).copied().unwrap_or(0))
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WeeklyBoard {
    pub period: i64,
    pub difficulty: u8,
    pub any_required: u32,
    pub any_kills: u32,
    pub kills: Vec<WeeklyKillTask>,
    pub deliveries: Vec<WeeklyDeliveryTask>,
    /// The server-save owner paid this week's points and soulseals.
    pub finished: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WeeklyKillTask {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub content_generation: Option<[u8; 32]>,
    pub race: String,
    pub required: u32,
    pub current: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WeeklyDeliveryTask {
    pub item_id: u16,
    pub required: u32,
    pub delivered: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum BountyStatus {
    #[default]
    None,
    Selection,
    Active,
    Completed,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BountyBoard {
    #[serde(default)]
    pub selection_serial: u64,
    #[serde(default)]
    pub elite: bool,
    #[serde(default)]
    pub rarity: BTreeMap<String, u16>,
    pub state: BountyStatus,
    pub difficulty: u8,
    pub offers: Vec<BountyTask>,
    pub active: Option<BountyTask>,
    pub lists: [BountyListSlot; 5],
}

impl Default for BountyBoard {
    fn default() -> Self {
        let mut lists = std::array::from_fn(|_| BountyListSlot::default());
        lists[0].unlocked = true;
        Self {
            selection_serial: 0,
            elite: false,
            rarity: BTreeMap::new(),
            state: BountyStatus::None,
            difficulty: 0,
            offers: Vec::new(),
            active: None,
            lists,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct BountyListSlot {
    pub unlocked: bool,
    pub preferred: Option<String>,
    pub unwanted: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BountyTask {
    /// Server artifact digest of the generation that supplied this offer.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub content_generation: Option<[u8; 32]>,
    /// Unknown on legacy offers. A known value compares both grades on the same draw.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rarity_bonus_raised_grade: Option<bool>,
    #[serde(default)]
    pub elite: bool,
    #[serde(default)]
    pub dust: u32,
    pub race: String,
    pub required: u32,
    pub current: u32,
    pub experience: u64,
    pub points: u32,
    /// 0 ordinary, 1 silver, 2 gold, 3 platinum.
    pub grade: u8,
    pub difficulty: u8,
    pub slot: u8,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct TaskBoardBalances {
    pub points: i64,
    pub bounty_points: i64,
    #[serde(default)]
    pub elite_bounty_points: i64,
    pub soulseals: i64,
    pub talisman_levels: [i64; 4],
}

impl TaskBoardBalances {
    #[must_use]
    pub fn from_tracks(tracks: &BTreeMap<String, i64>) -> Self {
        let value = |key: &str| tracks.get(key).copied().unwrap_or(0);
        Self {
            points: value(POINTS),
            bounty_points: value(BOUNTY_POINTS),
            elite_bounty_points: value(ELITE_BOUNTY_POINTS),
            soulseals: value(SOULSEALS),
            talisman_levels: TALISMAN_PATHS.map(value),
        }
    }

    pub fn store_into_tracks(&self, tracks: &mut BTreeMap<String, i64>) {
        for (key, value) in [
            (POINTS, self.points),
            (BOUNTY_POINTS, self.bounty_points),
            (ELITE_BOUNTY_POINTS, self.elite_bounty_points),
            (SOULSEALS, self.soulseals),
        ] {
            tracks.insert(key.to_owned(), value);
        }
        for (key, value) in TALISMAN_PATHS.into_iter().zip(self.talisman_levels) {
            tracks.insert(key.to_owned(), value);
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TaskBoardCreature {
    pub race: String,
    pub bestiary_stars: u8,
    pub experience: u64,
    pub preyable: bool,
    pub prey_exclusive: bool,
}

pub struct TaskBoardContext<'a> {
    pub level: u32,
    /// Existing durable build owner; absence and the no-vocation state are false.
    pub has_vocation: bool,
    /// Database time, never a caller or node clock.
    pub now_unix_seconds: i64,
    /// Current weekly period supplied by the server-save owner.
    pub period: i64,
    pub reset_day: Option<i64>,
    pub creatures: &'a [TaskBoardCreature],
    /// Existing durable bounty-reroll resource balance.
    pub reroll_tokens: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum TaskBoardAction {
    Query,
    StartWeekly {
        difficulty: u8,
    },
    Deliver {
        slot: u8,
    },
    OpenBounty,
    SetElite {
        enabled: bool,
    },
    SelectBounty {
        slot: u8,
    },
    ClaimBounty,
    ChangeBountyDifficulty {
        difficulty: u8,
    },
    RerollBounty,
    /// Historical serialized action retained only to refuse old durable callers.
    #[serde(rename = "ClaimDailyReroll")]
    RetiredDailyReroll,
    ClaimDailyBountyToken,
    ReplaceOldestBountyToken,
    SetPreferred {
        slot: u8,
        race: Option<String>,
    },
    SetUnwanted {
        slot: u8,
        race: Option<String>,
    },
    UnlockList,
    BuyShop {
        offer: u16,
    },
    /// Preserve the action identity for historical purchase receipts.
    #[serde(rename = "BuyTalisman")]
    RetiredTalismanPurchase,
    UpgradeTalisman {
        path: u8,
    },
    CreditKill {
        race: String,
    },
    /// Internal Store-delivery entitlement; never accepted from the client wire.
    GrantExpansion,
    RefuseLegacy {
        action: u8,
        task: u8,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum TaskBoardRefusal {
    InvalidInput,
    WrongState,
    LevelTooLow,
    InsufficientResources,
    Cooldown,
    LimitReached,
    AlreadyPurchased,
    RequiresOutfit,
    InvalidRandomDraw,
    MissingCatalogue,
    ArithmeticOverflow,
    RetiredAction,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct TaskBoardItemQuantity {
    pub item_id: u16,
    pub amount: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct TaskBoardEffects {
    pub experience: u64,
    /// Ordered weekly awards: any-creature completion precedes the specific race.
    /// The durable progression planner replaces `experience` using the admitted
    /// level policy after each award; one kill may cross a level between the two.
    #[serde(default)]
    pub weekly_completions: u8,
    pub consume_items: Vec<TaskBoardItemQuantity>,
    pub grant_items: Vec<TaskBoardItemQuantity>,
    pub reroll_tokens_spent: u32,
    pub reroll_tokens_granted: u32,
    pub outfit: Option<(u16, u8)>,
    pub mount: Option<u16>,
    pub promotion_points: u16,
}

/// Weekly and Bounty difficulty gates from TibiaWiki BR revisions 450081 and 450784.
#[must_use]
pub const fn minimum_level(difficulty: u8) -> Option<u32> {
    match difficulty {
        0 => Some(super::DATA.levels[0]), // Beginner has no level requirement above the starting level.
        1 => Some(super::DATA.levels[1]),
        2 => Some(super::DATA.levels[2]),
        3 => Some(super::DATA.levels[3]),
        _ => None,
    }
}

/// Crystal ioweeklytasks.cpp:989-1029, with exact positive rounding in the middle band.
pub fn weekly_experience(level: u32, difficulty: u8) -> Result<u64, TaskBoardRefusal> {
    let cap = match difficulty {
        0 => super::DATA.caps[0],
        1 => super::DATA.caps[1],
        2 => super::DATA.caps[2],
        3 => u64::MAX,
        _ => return Err(TaskBoardRefusal::InvalidInput),
    };
    if level == 0 {
        return Err(TaskBoardRefusal::InvalidInput);
    }
    let level = u64::from(level);
    let experience = if level <= 82 {
        25 * level * level + 100 - 75 * level
    } else if level < 1_000 {
        (1_994_008 * level + 500) / 1_000
    } else {
        level
            .checked_mul(level)
            .and_then(|square| square.checked_mul(2))
            .and_then(|value| value.checked_sub(6 * level))
            .and_then(|value| value.checked_add(8))
            .ok_or(TaskBoardRefusal::ArithmeticOverflow)?
    };
    Ok(experience.min(cap))
}

/// Weekly reward multiplier for the adopted completion thresholds.
#[must_use]
pub const fn completion_multiplier(completed: u8) -> u32 {
    match completed {
        16.. => 8,
        12..=15 => 5,
        8..=11 => 3,
        4..=7 => 2,
        _ => 1,
    }
}

impl WeeklyBoard {
    #[must_use]
    pub fn completed_kills(&self) -> u8 {
        u8::from(self.any_required > 0 && self.any_kills >= self.any_required).saturating_add(
            u8::try_from(
                self.kills
                    .iter()
                    .filter(|task| task.current >= task.required)
                    .count(),
            )
            .unwrap_or(u8::MAX),
        )
    }

    #[must_use]
    pub fn completed_deliveries(&self) -> u8 {
        u8::try_from(self.deliveries.iter().filter(|task| task.delivered).count())
            .unwrap_or(u8::MAX)
    }

    /// Completed weekly rows and their Crystal streak multiplier.
    ///
    /// Keeping the checked total here makes the reset award and client projection use the same
    /// bounded calendar snapshot, including malformed durable rows from an older deployment.
    pub fn completion_summary(&self) -> Result<(u8, u8, u32), TaskBoardRefusal> {
        let kills = self.completed_kills();
        let deliveries = self.completed_deliveries();
        let total = kills
            .checked_add(deliveries)
            .ok_or(TaskBoardRefusal::ArithmeticOverflow)?;
        Ok((kills, deliveries, completion_multiplier(total)))
    }

    /// Points and soulseals are due only at the reset owner's calendar boundary.
    pub fn rewards(&self) -> Result<(u32, u32), TaskBoardRefusal> {
        let per_kill = match self.difficulty {
            0 => 25,
            1 => 50,
            2 => 100,
            3 => 110,
            _ => return Err(TaskBoardRefusal::InvalidInput),
        };
        let (kills, deliveries, multiplier) = self.completion_summary()?;
        Ok((
            (u32::from(kills) * per_kill + u32::from(deliveries) * 75) * multiplier,
            u32::from(kills) + u32::from(deliveries),
        ))
    }
}

/// A refusal leaves both objects untouched. The writer persists effects and the new state in
/// one fenced transaction and returns its immutable receipt on replay before calling this.
pub fn apply_action(
    data: &mut TaskBoardData,
    balances: &mut TaskBoardBalances,
    action: &TaskBoardAction,
    context: &TaskBoardContext<'_>,
    draw: &mut impl FnMut(u32) -> u32,
) -> Result<TaskBoardEffects, TaskBoardRefusal> {
    if context.now_unix_seconds < 0
        || context.period < 0
        || balances.points < 0
        || balances.bounty_points < 0
        || balances.elite_bounty_points < 0
        || balances.soulseals < 0
        || balances.talisman_levels.iter().any(|level| *level < 0)
    {
        return Err(TaskBoardRefusal::InvalidInput);
    }
    if data.bounty.rarity.len() > elite::MAX_RARITY_CREATURES {
        return Err(TaskBoardRefusal::LimitReached);
    }
    let mut next = data.clone();
    let mut funds = balances.clone();
    settle_period(&mut next, &mut funds, context.period)?;
    let result = apply_inner(&mut next, &mut funds, action, context, draw)?;
    if result.reroll_tokens_spent != 0 || result.reroll_tokens_granted != 0 {
        // Only the Task Board spends tokens. Any balance increase between
        // commands is an external grant, appended after existing stock.
        let days = &mut next.reroll_token_days;
        if context.reroll_tokens > MAX_REROLL_TOKENS {
            // Historical excess is spendable, never extended or replaced.
            days.clear();
        } else {
            let count = usize::try_from(context.reroll_tokens)
                .map_err(|_| TaskBoardRefusal::InvalidInput)?;
            if days.len() > count {
                days.drain(..days.len() - count);
            }
            days.resize(count, None);
            if result.reroll_tokens_spent == 1 {
                if days.is_empty() {
                    return Err(TaskBoardRefusal::InsufficientResources);
                }
                days.remove(0);
            }
            if result.reroll_tokens_granted == 1 {
                days.push(context.reset_day);
            }
        }
    }
    *data = next;
    *balances = funds;
    Ok(result)
}

fn settle_period(
    data: &mut TaskBoardData,
    balances: &mut TaskBoardBalances,
    period: i64,
) -> Result<(), TaskBoardRefusal> {
    if let Some(weekly) = data.weekly.as_mut() {
        if weekly.period > period {
            return Err(TaskBoardRefusal::WrongState);
        }
        if weekly.period < period && !weekly.finished {
            let (points, seals) = weekly.rewards()?;
            balances.points = balances
                .points
                .checked_add(i64::from(points))
                .ok_or(TaskBoardRefusal::ArithmeticOverflow)?;
            balances.soulseals = balances
                .soulseals
                .checked_add(i64::from(seals))
                .filter(|sum| *sum <= i64::from(MAX_SOULSEALS))
                .ok_or(TaskBoardRefusal::ArithmeticOverflow)?;
            weekly.finished = true;
        }
    }
    Ok(())
}

fn apply_inner(
    data: &mut TaskBoardData,
    balances: &mut TaskBoardBalances,
    action: &TaskBoardAction,
    context: &TaskBoardContext<'_>,
    draw: &mut impl FnMut(u32) -> u32,
) -> Result<TaskBoardEffects, TaskBoardRefusal> {
    let mut effects = TaskBoardEffects::default();
    match action {
        TaskBoardAction::SetElite { enabled } => {
            let board = &mut data.bounty;
            if matches!(board.state, BountyStatus::Active | BountyStatus::Completed) {
                return Err(TaskBoardRefusal::WrongState);
            }
            let policy = elite::Policy::checked_in()?;
            for offer in &mut board.offers {
                offer.set_elite(*enabled, policy)?;
            }
            board.elite = *enabled;
        }
        TaskBoardAction::Query => {}
        TaskBoardAction::RetiredTalismanPurchase | TaskBoardAction::RefuseLegacy { .. } => {
            return Err(TaskBoardRefusal::RetiredAction);
        }
        TaskBoardAction::StartWeekly { difficulty } => {
            require_level(context.level, *difficulty)?;
            if data.weekly.as_ref().is_some_and(|board| !board.finished) {
                return Err(TaskBoardRefusal::WrongState);
            }
            let mut board = WeeklyBoard {
                period: context.period,
                difficulty: *difficulty,
                any_required: (u32::from(*difficulty) + 1) * 1_000,
                any_kills: 0,
                kills: Vec::new(),
                deliveries: Vec::new(),
                finished: false,
            };
            fill_weekly(&mut board, data.expansion, false, context.creatures, draw)?;
            data.weekly = Some(board);
        }
        TaskBoardAction::Deliver { slot } => {
            let board = data
                .weekly
                .as_mut()
                .filter(|board| !board.finished)
                .ok_or(TaskBoardRefusal::WrongState)?;
            let task = board
                .deliveries
                .get_mut(usize::from(*slot))
                .ok_or(TaskBoardRefusal::InvalidInput)?;
            if task.delivered {
                return Err(TaskBoardRefusal::WrongState);
            }
            effects.consume_items.push(TaskBoardItemQuantity {
                item_id: task.item_id,
                amount: task.required,
            });
            effects.experience = weekly_experience(context.level, board.difficulty)?;
            effects.weekly_completions = 1;
            task.delivered = true;
        }
        TaskBoardAction::OpenBounty => {
            // Crystal game.cpp:9995-9998 gates Rookgaard, not the current level.
            if !context.has_vocation {
                return Err(TaskBoardRefusal::WrongState);
            }
            if data.bounty.state == BountyStatus::None {
                generate_bounty(&mut data.bounty, context, draw)?;
            }
        }
        TaskBoardAction::SelectBounty { slot } => {
            if !context.has_vocation || data.bounty.state != BountyStatus::Selection {
                return Err(TaskBoardRefusal::WrongState);
            }
            let mut task = data
                .bounty
                .offers
                .get(usize::from(*slot))
                .ok_or(TaskBoardRefusal::InvalidInput)?
                .clone();
            // Crystal iobountytasks.cpp:299: selection records the currently chosen
            // difficulty without recalculating the already generated offer's rewards.
            task.difficulty = data.bounty.difficulty;
            elite::remember_offers(&mut data.bounty, Some(usize::from(*slot)))?;
            data.bounty.selection_serial = data
                .bounty
                .selection_serial
                .checked_add(1)
                .ok_or(TaskBoardRefusal::ArithmeticOverflow)?;
            data.bounty.active = Some(task);
            data.bounty.offers.clear();
            data.bounty.state = BountyStatus::Active;
        }
        TaskBoardAction::ClaimBounty => {
            if data.bounty.state != BountyStatus::Completed {
                return Err(TaskBoardRefusal::WrongState);
            }
            let task = data
                .bounty
                .active
                .as_ref()
                .ok_or(TaskBoardRefusal::WrongState)?;
            effects.experience = task.experience;
            if task.elite {
                let award = elite::Policy::checked_in()?.point_reward(task)?;
                balances.elite_bounty_points = balances
                    .elite_bounty_points
                    .checked_add(i64::from(award))
                    .filter(|sum| *sum <= i64::from(MAX_BOUNTY_POINTS))
                    .ok_or(TaskBoardRefusal::ArithmeticOverflow)?;
            }
            balances.bounty_points = balances
                .bounty_points
                .checked_add(i64::from(task.points))
                .filter(|sum| *sum <= i64::from(MAX_BOUNTY_POINTS))
                .ok_or(TaskBoardRefusal::ArithmeticOverflow)?;
            effects.reroll_tokens_granted = u32::from(context.reroll_tokens < MAX_REROLL_TOKENS);
            if master_roll_locked(task.difficulty, context.level)
                || master_roll_locked(data.bounty.difficulty, context.level)
            {
                // Settle the earned reward independently of the next roll after level loss.
                data.bounty.difficulty = (0..=data.bounty.difficulty.min(2))
                    .rev()
                    .find(|&tier| require_level(context.level, tier).is_ok())
                    .unwrap_or(0);
                data.bounty.active = None;
                data.bounty.offers.clear();
                data.bounty.state = BountyStatus::None;
            } else {
                generate_bounty(&mut data.bounty, context, draw)?;
            }
        }
        TaskBoardAction::ChangeBountyDifficulty { difficulty } => {
            require_level(context.level, *difficulty)?;
            data.bounty.difficulty = *difficulty;
        }
        TaskBoardAction::RerollBounty => {
            // Keep completed rewards available to ClaimBounty.
            if !context.has_vocation || data.bounty.state == BountyStatus::Completed {
                return Err(TaskBoardRefusal::WrongState);
            }
            // Preserve the saved difficulty. New Master rolls enforce the winter level gate.
            if context.reroll_tokens == 0 {
                return Err(TaskBoardRefusal::InsufficientResources);
            }
            effects.reroll_tokens_spent = 1;
            generate_bounty(&mut data.bounty, context, draw)?;
        }
        TaskBoardAction::RetiredDailyReroll => return Err(TaskBoardRefusal::RetiredAction),
        TaskBoardAction::ClaimDailyBountyToken | TaskBoardAction::ReplaceOldestBountyToken => {
            let day = context.reset_day.ok_or(TaskBoardRefusal::WrongState)?;
            if matches!(action, TaskBoardAction::ReplaceOldestBountyToken) {
                if context.reroll_tokens != MAX_REROLL_TOKENS {
                    return Err(TaskBoardRefusal::WrongState);
                }
                effects.reroll_tokens_spent = 1;
            } else if context.reroll_tokens >= MAX_REROLL_TOKENS {
                return Err(TaskBoardRefusal::LimitReached);
            }
            if data.daily_bounty_claimed_for_committed_reset(day) {
                return Err(TaskBoardRefusal::Cooldown);
            }
            data.daily_bounty_claim_day = Some(day);
            effects.reroll_tokens_granted = 1;
        }
        TaskBoardAction::SetPreferred { slot, race }
        | TaskBoardAction::SetUnwanted { slot, race } => {
            let preferred = matches!(action, TaskBoardAction::SetPreferred { .. });
            set_list(
                &mut data.bounty,
                balances,
                *slot,
                race.as_deref(),
                preferred,
                context.creatures,
            )?;
        }
        TaskBoardAction::UnlockList => {
            let (index, slot) = data
                .bounty
                .lists
                .iter_mut()
                .enumerate()
                .find(|(_, slot)| !slot.unlocked)
                .ok_or(TaskBoardRefusal::LimitReached)?;
            let cost = i64::try_from(index).map_err(|_| TaskBoardRefusal::InvalidInput)? * 300;
            spend(&mut balances.bounty_points, cost)?;
            slot.unlocked = true;
        }
        TaskBoardAction::BuyShop { offer } => buy_shop(data, balances, *offer, &mut effects)?,
        TaskBoardAction::UpgradeTalisman { path } => {
            let level = balances
                .talisman_levels
                .get_mut(usize::from(*path))
                .ok_or(TaskBoardRefusal::InvalidInput)?;
            let cost = super::talisman_upgrade_cost_for_path(usize::from(*path), *level)
                .ok_or(TaskBoardRefusal::LimitReached)?;
            spend(&mut balances.bounty_points, cost)?;
            *level += 1;
        }
        TaskBoardAction::CreditKill { race } => credit_kill(data, race, context, &mut effects)?,
        TaskBoardAction::GrantExpansion => {
            if data.expansion {
                return Err(TaskBoardRefusal::AlreadyPurchased);
            }
            data.expansion = true;
            if let Some(board) = data.weekly.as_mut().filter(|board| !board.finished) {
                fill_weekly(board, true, true, context.creatures, draw)?;
            }
        }
    }
    Ok(effects)
}

fn require_level(level: u32, difficulty: u8) -> Result<(), TaskBoardRefusal> {
    let minimum = minimum_level(difficulty).ok_or(TaskBoardRefusal::InvalidInput)?;
    if level < minimum {
        return Err(TaskBoardRefusal::LevelTooLow);
    }
    Ok(())
}

fn spend(balance: &mut i64, cost: i64) -> Result<(), TaskBoardRefusal> {
    if *balance < cost {
        return Err(TaskBoardRefusal::InsufficientResources);
    }
    *balance -= cost;
    Ok(())
}

fn random(draw: &mut impl FnMut(u32) -> u32, low: u32, high: u32) -> Result<u32, TaskBoardRefusal> {
    let width = high
        .checked_sub(low)
        .and_then(|n| n.checked_add(1))
        .ok_or(TaskBoardRefusal::InvalidInput)?;
    let value = draw(width);
    if value >= width {
        return Err(TaskBoardRefusal::InvalidRandomDraw);
    }
    Ok(low + value)
}

fn eligible(creature: &TaskBoardCreature) -> bool {
    creature.experience > 0 && creature.preyable && !creature.prey_exclusive
}

impl BountyTask {
    fn set_elite(&mut self, enabled: bool, policy: &elite::Policy) -> Result<(), TaskBoardRefusal> {
        if self.elite == enabled {
            return Ok(());
        }
        if enabled {
            let dust = policy
                .dust_by_difficulty
                .get(usize::from(self.difficulty))
                .filter(|_| self.grade <= 3)
                .ok_or(TaskBoardRefusal::InvalidInput)?;
            self.dust = dust
                .checked_mul(1 << self.grade)
                .ok_or(TaskBoardRefusal::ArithmeticOverflow)?;
            self.experience = self
                .experience
                .checked_mul(2)
                .ok_or(TaskBoardRefusal::ArithmeticOverflow)?;
        } else {
            // Generated Elite XP is exactly double. Refuse an inconsistent snapshot
            // instead of silently rounding away a previously stored reward.
            if !self.experience.is_multiple_of(2) {
                return Err(TaskBoardRefusal::InvalidInput);
            }
            self.experience /= 2;
            self.dust = 0;
        }
        self.elite = enabled;
        Ok(())
    }
}

fn stars_match(difficulty: u8, stars: u8, expansion_fill: bool) -> bool {
    match difficulty {
        0 => stars <= 1,
        1 => stars <= 3,
        // Crystal's expansion fill is wider than initial generation: cpp:1189 vs cpp:161.
        2 if expansion_fill => (2..=5).contains(&stars),
        2 => (3..=4).contains(&stars),
        3 => stars >= 4,
        _ => false,
    }
}

fn required_kills(
    difficulty: u8,
    draw: &mut impl FnMut(u32) -> u32,
) -> Result<u32, TaskBoardRefusal> {
    match difficulty {
        0 => random(draw, 50, 100),
        1 => random(draw, 100, 200),
        2 => random(draw, 200, 300),
        3 => random(draw, 300, 600),
        _ => Err(TaskBoardRefusal::InvalidInput),
    }
}

/// Global Weekly Tasks: Master draws from its own creature table, not from Prey stars.
pub(in crate::quest) fn master_creatures() -> &'static BTreeSet<&'static str> {
    static MASTER_CREATURES: OnceLock<BTreeSet<&str>> = OnceLock::new();
    MASTER_CREATURES.get_or_init(|| {
        include_str!("../../../../../content/quests/weekly-master-creatures.txt")
            .lines()
            .filter(|line| !line.starts_with('#'))
            .collect()
    })
}

fn fill_weekly(
    board: &mut WeeklyBoard,
    expansion: bool,
    expansion_fill: bool,
    creatures: &[TaskBoardCreature],
    draw: &mut impl FnMut(u32) -> u32,
) -> Result<(), TaskBoardRefusal> {
    let kill_slots = if expansion { 8 } else { 5 };
    let delivery_slots = if expansion { 9 } else { 6 };
    let master = (board.difficulty == 3).then(master_creatures);
    let mut candidates: Vec<_> = creatures
        .iter()
        .filter(|creature| {
            let eligible = master.map_or_else(
                || {
                    eligible(creature)
                        && stars_match(board.difficulty, creature.bestiary_stars, expansion_fill)
                },
                |pool| pool.contains(creature.race.as_str()),
            );
            eligible && !board.kills.iter().any(|task| task.race == creature.race)
        })
        .collect();
    if candidates.len() < kill_slots - board.kills.len() {
        return Err(TaskBoardRefusal::MissingCatalogue);
    }
    while board.kills.len() < kill_slots {
        let max =
            u32::try_from(candidates.len() - 1).map_err(|_| TaskBoardRefusal::MissingCatalogue)?;
        let index = usize::try_from(random(draw, 0, max)?)
            .map_err(|_| TaskBoardRefusal::InvalidRandomDraw)?;
        let creature = candidates.swap_remove(index);
        board.kills.push(WeeklyKillTask {
            content_generation: None,
            race: creature.race.clone(),
            required: required_kills(board.difficulty, draw)?,
            current: 0,
        });
    }
    let mut available: Vec<_> = DELIVERY_ITEMS
        .iter()
        .filter(|item| {
            !board
                .deliveries
                .iter()
                .any(|task| task.item_id == item.item_id)
        })
        .collect();
    if available.len() < delivery_slots - board.deliveries.len() {
        return Err(TaskBoardRefusal::MissingCatalogue);
    }
    while board.deliveries.len() < delivery_slots {
        let max =
            u32::try_from(available.len() - 1).map_err(|_| TaskBoardRefusal::MissingCatalogue)?;
        let index = usize::try_from(random(draw, 0, max)?)
            .map_err(|_| TaskBoardRefusal::InvalidRandomDraw)?;
        let item = available.swap_remove(index);
        board.deliveries.push(WeeklyDeliveryTask {
            item_id: item.item_id,
            required: random(draw, *item.quantity.start(), *item.quantity.end())?,
            delivered: false,
        });
    }
    Ok(())
}

fn master_roll_locked(difficulty: u8, level: u32) -> bool {
    difficulty == 3 && require_level(level, 3).is_err()
}

fn generate_bounty(
    board: &mut BountyBoard,
    context: &TaskBoardContext<'_>,
    draw: &mut impl FnMut(u32) -> u32,
) -> Result<(), TaskBoardRefusal> {
    if master_roll_locked(board.difficulty, context.level) {
        return Err(TaskBoardRefusal::LevelTooLow);
    }
    let mut candidates: Vec<_> = context
        .creatures
        .iter()
        .filter(|creature| {
            eligible(creature)
                && !board
                    .lists
                    .iter()
                    .any(|slot| slot.unlocked && slot.unwanted.as_deref() == Some(&creature.race))
                && (stars_match(board.difficulty, creature.bestiary_stars, false)
                    || board.lists.iter().any(|slot| {
                        slot.unlocked && slot.preferred.as_deref() == Some(&creature.race)
                    }))
        })
        .collect();
    if candidates.len() < 3 {
        return Err(TaskBoardRefusal::MissingCatalogue);
    }
    let policy = elite::Policy::checked_in()?;
    elite::remember_offers(board, None)?;
    board.offers.clear();
    for slot in 0..3 {
        let max =
            u32::try_from(candidates.len() - 1).map_err(|_| TaskBoardRefusal::MissingCatalogue)?;
        let index = usize::try_from(random(draw, 0, max)?)
            .map_err(|_| TaskBoardRefusal::InvalidRandomDraw)?;
        let creature = candidates.swap_remove(index);
        let required = if board.difficulty == 2 {
            // Archived TibiaWiki Task Board: Expert bounties require 200–400 kills.
            random(draw, 200, 400)?
        } else {
            required_kills(board.difficulty, draw)?
        };
        let (min, max) = match board.difficulty {
            0 => (30, 50),
            1 => (70, 100),
            2 => (150, 200),
            3 => (300, 400),
            _ => return Err(TaskBoardRefusal::InvalidInput),
        };
        let points = elite::BASE_BOUNTY_POINTS[usize::from(board.difficulty)];
        let experience_multiplier = random(draw, min, max)?;
        let rarity_draw = random(draw, 1, 10_000)?;
        let (grade, raised_grade) = policy.grade_with_bonus(
            board.rarity.get(&creature.race).copied().unwrap_or(0),
            rarity_draw,
        );
        let grade_multiplier = 1_u32 << grade;
        let experience = creature
            .experience
            .checked_mul(u64::from(experience_multiplier))
            .and_then(|value| value.checked_mul(u64::from(grade_multiplier)))
            .ok_or(TaskBoardRefusal::ArithmeticOverflow)?;
        let mut offer = BountyTask {
            content_generation: None,
            rarity_bonus_raised_grade: Some(raised_grade),
            elite: false,
            dust: 0,
            race: creature.race.clone(),
            required,
            current: 0,
            experience,
            points: (points * grade_multiplier).min(255),
            grade,
            difficulty: board.difficulty,
            slot,
        };
        offer.set_elite(board.elite, policy)?;
        board.offers.push(offer);
    }
    board.active = None;
    board.state = BountyStatus::Selection;
    Ok(())
}

fn set_list(
    board: &mut BountyBoard,
    balances: &mut TaskBoardBalances,
    index: u8,
    race: Option<&str>,
    preferred: bool,
    creatures: &[TaskBoardCreature],
) -> Result<(), TaskBoardRefusal> {
    let slot = board
        .lists
        .get_mut(usize::from(index))
        .ok_or(TaskBoardRefusal::InvalidInput)?;
    if !slot.unlocked {
        return Err(TaskBoardRefusal::WrongState);
    }
    if race.is_some_and(|race| !creatures.iter().any(|creature| creature.race == race)) {
        return Err(TaskBoardRefusal::InvalidInput);
    }
    let target = if preferred {
        &mut slot.preferred
    } else {
        &mut slot.unwanted
    };
    if race.is_none() && target.is_some() {
        spend(&mut balances.bounty_points, 10)?;
    }
    *target = race.map(str::to_owned);
    Ok(())
}

/// The kills that a board still counts, see [`credit_kill`]. It may name a kill that changes
/// nothing, but never leaves out one that does.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct WantedKills {
    any: bool,
    races: BTreeSet<String>,
}

impl WantedKills {
    #[must_use]
    pub fn contains(&self, race: &str) -> bool {
        self.any || self.races.contains(race)
    }
}

impl TaskBoardData {
    /// `period` is the running week, see [`settle_period`].
    #[must_use]
    pub fn wanted_kills(&self, period: Option<i64>) -> WantedKills {
        let mut wanted = WantedKills::default();
        if let Some(board) = self.weekly.as_ref().filter(|board| !board.finished) {
            // Any kill in a later week pays this board.
            wanted.any = period != Some(board.period) || board.any_kills < board.any_required;
            let open = board
                .kills
                .iter()
                .filter(|task| task.current < task.required);
            wanted.races.extend(open.map(|task| task.race.clone()));
        }
        if self.bounty.state == BountyStatus::Active {
            match &self.bounty.active {
                Some(task) if task.current < task.required => {
                    wanted.races.insert(task.race.clone());
                }
                Some(_) => {}
                // The credit refuses such a board.
                None => wanted.any = true,
            }
        }
        wanted
    }
}

fn credit_kill(
    data: &mut TaskBoardData,
    race: &str,
    context: &TaskBoardContext<'_>,
    effects: &mut TaskBoardEffects,
) -> Result<(), TaskBoardRefusal> {
    if let Some(board) = data.weekly.as_mut().filter(|board| !board.finished) {
        let mut completed = 0_u8;
        if context
            .creatures
            .iter()
            .any(|creature| creature.race == race && eligible(creature))
            && board.any_kills < board.any_required
        {
            board.any_kills += 1;
            if board.any_kills == board.any_required {
                completed += 1;
            }
        }
        if let Some(task) = board
            .kills
            .iter_mut()
            .find(|task| task.race == race && task.current < task.required)
        {
            task.current += 1;
            if task.current == task.required {
                completed += 1;
            }
        }
        effects.weekly_completions = completed;
        effects.experience = weekly_experience(context.level, board.difficulty)?
            .checked_mul(u64::from(completed))
            .ok_or(TaskBoardRefusal::ArithmeticOverflow)?;
    }
    if data.bounty.state == BountyStatus::Active {
        let task = data
            .bounty
            .active
            .as_mut()
            .ok_or(TaskBoardRefusal::WrongState)?;
        if task.race == race && task.current < task.required {
            task.current += 1;
            if task.current == task.required {
                data.bounty.state = BountyStatus::Completed;
            }
        }
    }
    Ok(())
}

pub fn shop_price(
    offer: &TaskBoardShopOffer,
    promotion_points: u16,
) -> Result<u32, TaskBoardRefusal> {
    if offer.kind == TaskBoardShopKind::Promotion {
        if promotion_points >= 50 {
            return Err(TaskBoardRefusal::LimitReached);
        }
        let next = u32::from(promotion_points) + 1;
        Ok(100 + 50 * next * (next - 1))
    } else {
        Ok(offer.points)
    }
}

fn buy_shop(
    data: &mut TaskBoardData,
    balances: &mut TaskBoardBalances,
    id: u16,
    effects: &mut TaskBoardEffects,
) -> Result<(), TaskBoardRefusal> {
    let offer = SHOP_OFFERS
        .iter()
        .find(|offer| offer.id == id)
        .ok_or(TaskBoardRefusal::InvalidInput)?;
    let one_time = matches!(
        offer.kind,
        TaskBoardShopKind::Mount | TaskBoardShopKind::Outfit
    );
    if one_time && data.shop_purchases.contains(&id) {
        return Err(TaskBoardRefusal::AlreadyPurchased);
    }
    if offer.kind == TaskBoardShopKind::Outfit && offer.addon > 0 {
        let base = SHOP_OFFERS
            .iter()
            .find(|base| {
                base.kind == TaskBoardShopKind::Outfit
                    && base.appearance_or_item == offer.appearance_or_item
                    && base.addon == 0
            })
            .ok_or(TaskBoardRefusal::MissingCatalogue)?;
        if !data.shop_purchases.contains(&base.id) {
            return Err(TaskBoardRefusal::RequiresOutfit);
        }
    }
    spend(
        &mut balances.points,
        i64::from(shop_price(offer, data.promotion_points)?),
    )?;
    match offer.kind {
        TaskBoardShopKind::Item | TaskBoardShopKind::ItemDouble => {
            effects.grant_items.push(TaskBoardItemQuantity {
                item_id: offer.appearance_or_item,
                amount: 1,
            })
        }
        TaskBoardShopKind::Mount => effects.mount = Some(offer.appearance_or_item),
        TaskBoardShopKind::Outfit => effects.outfit = Some((offer.appearance_or_item, offer.addon)),
        TaskBoardShopKind::Promotion => {
            data.promotion_points += 1;
            effects.promotion_points = 1;
        }
    }
    if one_time {
        data.shop_purchases.insert(id);
    }
    Ok(())
}

#[cfg(test)]
#[path = "task_board_full_tests.rs"]
mod tests;
