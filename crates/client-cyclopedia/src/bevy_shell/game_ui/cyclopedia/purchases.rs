//! The lines of the store summary that other answers of the server hold
//! (`Cyclopedia.onParseCyclopediaStoreSummary`). A line appears once its answer is known.
use super::{CyclopediaCharacterPanel, widgets::localized};
use crate::play::PlayLink;
use oteryn_client_runtime::potion_durations::PotionDuration;

/// The boosts of the potion durations by their source.
const STORE_BOOST: u8 = 3;
const DAILY_BOOST: u8 = 4;

/// The hours and minutes left of the boost of this source.
fn left(active: &[PotionDuration], source: u8, elapsed_ms: u64) -> String {
    let minutes = active
        .iter()
        .find(|boost| boost.source == source)
        .map_or(0, |boost| boost.remaining_ms.saturating_sub(elapsed_ms))
        .div_ceil(60_000);
    format!("{:02}:{:02}", minutes / 60, minutes % 60)
}

fn owned(value: bool) -> String {
    if value {
        localized("Yes", "Tak").into()
    } else {
        localized("No", "Nie").into()
    }
}

/// The label and value of each known purchase of the own character.
pub(super) fn read(link: &PlayLink, panel: &CyclopediaCharacterPanel) -> Vec<(String, String)> {
    let mut lines = Vec::new();
    let mut line = |label: &str, value: String| lines.push((label.to_owned(), value));
    let potions = link.potion_durations_panel();
    if let Some((snapshot, at)) = potions.snapshot.zip(potions.received_at) {
        let elapsed = u64::try_from(at.elapsed().as_millis()).unwrap_or(u64::MAX);
        line(
            localized(
                "Remaining Store XP Boost Time",
                "Pozostała premia PD ze sklepu",
            ),
            left(&snapshot.active, STORE_BOOST, elapsed),
        );
        line(
            localized(
                "Remaining Daily Reward XP Boost Time",
                "Pozostała premia PD z nagrody dziennej",
            ),
            left(&snapshot.active, DAILY_BOOST, elapsed),
        );
    }
    for (name, copies) in panel.blessings.store_copies() {
        line(&name, format!("x{copies}"));
    }
    if let Some(board) = link.task_board_panel().weekly {
        line(
            localized(
                "Permanent Weekly Task Expansion",
                "Stałe rozszerzenie zadań tygodniowych",
            ),
            owned(board.weekly.expanded),
        );
    }
    if let Some(access) = link.daily_reward_panel().access {
        line(
            localized("Instant Reward Access", "Natychmiastowy dostęp do nagród"),
            access.instant_access_tokens.to_string(),
        );
    }
    if let Some(reply) = link.charm_progression_panel().reply {
        // With the expansion the server names no limit of assigned charms.
        line(
            localized("Charm Expansion", "Rozszerzenie amuletów"),
            owned(reply.charms.assignment_slot_limit.is_none()),
        );
    }
    lines
}
