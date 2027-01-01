//! The lines of the store summary that other answers of the server hold
//! (`Cyclopedia.onParseCyclopediaStoreSummary`). A line appears once its answer is known.
use super::{
    CyclopediaCharacterPanel,
    draw::{Draw, grey, value_ink},
    widgets::localized,
};
use crate::play::PlayLink;
use bevy::prelude::{Entity, percent};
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

/// The parts of the summary in the order of the reference.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Part {
    Boosts,
    Blessings,
    Prey,
    TaskBoard,
    DailyReward,
    Charm,
    Hirelings,
}
impl Part {
    const ALL: [Self; 7] = [
        Self::Boosts,
        Self::Blessings,
        Self::Prey,
        Self::TaskBoard,
        Self::DailyReward,
        Self::Charm,
        Self::Hirelings,
    ];
    fn title(self) -> &'static str {
        match self {
            Self::Boosts => localized("XP Boosts", "Premie PD"),
            Self::Blessings => localized("Blessings", "Błogosławieństwa"),
            Self::Prey => localized("Prey", "Ofiara"),
            Self::TaskBoard => localized("Task Board", "Tablica zadań"),
            Self::DailyReward => localized("Daily Reward", "Nagroda dzienna"),
            Self::Charm => localized("Charms", "Amulety"),
            Self::Hirelings => localized("Hirelings", "Najemnicy"),
        }
    }
}
/// A line with its part, label and value.
pub(super) type Line = (Part, String, String);

/// The lines under the headings of their parts; the `answer` of the page holds the prey, the
/// hirelings and the blessings, in this order.
pub(super) fn parts(
    draw: &mut Draw,
    parent: Entity,
    answer: Vec<(String, String)>,
    purchases: &[Line],
) {
    let own = answer
        .into_iter()
        .enumerate()
        .map(|(index, (label, value))| {
            let part = match index {
                0 | 1 => Part::Prey,
                2 => Part::Hirelings,
                _ => Part::Blessings,
            };
            (part, label, value)
        });
    let lines: Vec<Line> = own.chain(purchases.iter().cloned()).collect();
    for part in Part::ALL {
        let mut own = lines
            .iter()
            .filter(|(of, label, _)| *of == part && !label.is_empty());
        let mut next = own.next();
        if next.is_some() {
            draw.text(parent, part.title(), grey(247));
        }
        while let Some((_, label, value)) = next {
            if value.is_empty() {
                draw.cell(parent, label.as_str(), percent(100.), value_ink());
            } else {
                draw.pair(parent, label.as_str(), value.as_str(), value_ink());
            }
            next = own.next();
        }
    }
}

/// The label and value of each known purchase of the own character.
pub(super) fn read(link: &PlayLink, panel: &CyclopediaCharacterPanel) -> Vec<Line> {
    let mut lines = Vec::new();
    let mut line = |part, label: &str, value: String| lines.push((part, label.to_owned(), value));
    let potions = link.potion_durations_panel();
    if let Some((snapshot, at)) = potions.snapshot.zip(potions.received_at) {
        let elapsed = u64::try_from(at.elapsed().as_millis()).unwrap_or(u64::MAX);
        line(
            Part::Boosts,
            localized(
                "Remaining Store XP Boost Time",
                "Pozostała premia PD ze sklepu",
            ),
            left(&snapshot.active, STORE_BOOST, elapsed),
        );
        line(
            Part::Boosts,
            localized(
                "Remaining Daily Reward XP Boost Time",
                "Pozostała premia PD z nagrody dziennej",
            ),
            left(&snapshot.active, DAILY_BOOST, elapsed),
        );
    }
    for (name, copies) in panel.blessings.store_copies() {
        line(Part::Blessings, &name, format!("x{copies}"));
    }
    if let Some(board) = link.task_board_panel().weekly {
        line(
            Part::TaskBoard,
            localized(
                "Permanent Weekly Task Expansion",
                "Stałe rozszerzenie zadań tygodniowych",
            ),
            owned(board.weekly.expanded),
        );
    }
    if let Some(access) = link.daily_reward_panel().access {
        line(
            Part::DailyReward,
            localized("Instant Reward Access", "Natychmiastowy dostęp do nagród"),
            access.instant_access_tokens.to_string(),
        );
    }
    if let Some(reply) = link.charm_progression_panel().reply {
        // With the expansion the server names no limit of assigned charms.
        line(
            Part::Charm,
            localized("Charm Expansion", "Rozszerzenie amuletów"),
            owned(reply.charms.assignment_slot_limit.is_none()),
        );
    }
    lines
}
