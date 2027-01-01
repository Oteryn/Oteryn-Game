//! P05 upgrade through the existing full Task Board owner.
use super::{FullIntent, TaskBoardPanel};
use oteryn_client_runtime::raw_feature::FeatureCommand;

/// The highest level a Talisman path reaches; the server refuses an upgrade past it.
pub const MAX_LEVEL: u16 = 355;

/// What a path gives at this level, in hundredths of one percent, by the server's rule
/// (`talisman_bonus` of `quest/task_board.rs`). The fourth path counts double.
#[must_use]
pub const fn bonus(path: u8, level: u16) -> u16 {
    let ordinary = match level {
        0 => 0,
        1..=15 => 250 + level * 50,
        16..=55 => 1_000 + (level - 15) * 25,
        _ => 2_000 + level.saturating_sub(55).saturating_mul(10),
    };
    if path == 3 {
        ordinary.saturating_mul(2)
    } else {
        ordinary
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Intent {
    /// Damage, life leech, loot, Bestiary (zero-based, task_board_v1.md).
    Upgrade(u8),
}

pub fn request(panel: &mut TaskBoardPanel, intent: Intent) -> Option<FeatureCommand> {
    super::full_request(
        panel,
        match intent {
            Intent::Upgrade(path) => FullIntent::UpgradeTalisman(path),
        },
    )
}
