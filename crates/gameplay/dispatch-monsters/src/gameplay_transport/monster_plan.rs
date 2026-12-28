//! Runs [`CreaturePlanner`] on the Tokio worker pool, beside the Channel owner.
//!
//! A turn leaves at most one set of questions behind and goes on. A bounded number of tasks
//! answers it in batches of neighbours. A later turn takes the answers when all are there; until
//! then it runs without them, and it never waits. A set that takes too long is given up: its
//! unread batches are dropped and the next turn asks afresh. Tasks hold copies and shared
//! immutable content, no guard and no connection.

use oteryn_gameplay_dispatch_core::gameplay_transport::monster_plan::{MonsterPlanning, PLANNING};

/// Fixes the setting before the first Channel runs. Returns what is in force, the first setting
/// when one was there before; zero counts as one.
pub fn set_monster_planning(planning: MonsterPlanning) -> MonsterPlanning {
    *PLANNING.get_or_init(|| planning.bounded())
}
