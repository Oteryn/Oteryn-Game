//! A World-owned seasonal occurrence. Channels only project its active phase.
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Lines<'a> {
    closed: &'a str,
    active: &'a str,
    participated: &'a str,
    failed: &'a str,
    ineligible: &'a str,
    eligible: &'a str,
    claimed: &'a str,
}

#[allow(
    clippy::expect_used,
    reason = "invalid embedded text is a build defect"
)]
static LINES: std::sync::LazyLock<Lines<'static>> = std::sync::LazyLock::new(|| {
    let source =
        include_str!("../../../../../content/encounters/world-changes/seasonal-journal.json");
    assert!(source.trim_start().starts_with('{'));
    serde_json::from_str(source).expect("invalid seasonal-journal text")
});

#[test]
fn embedded_seasonal_journal_loads() {
    std::sync::LazyLock::force(&LINES);
}

#[derive(Debug, Clone, Deserialize, PartialEq, Eq)]
pub struct Phase {
    pub bosses: Vec<String>,
    pub window_ms: Option<i64>,
    pub delay_ms: i64,
    pub next_save: bool,
}

#[derive(Debug, Clone, Deserialize, PartialEq, Eq)]
pub struct Site {
    pub boss: String,
    pub home: [i32; 3],
    pub base: String,
}

#[derive(Debug, Deserialize, PartialEq, Eq)]
pub struct Season {
    pub key: String,
    pub quest: String,
    pub title: String,
    pub claim_npc: String,
    pub achievement: String,
    pub month: u8,
    pub first_day: u8,
    pub last_day: u8,
    pub reward_last_day: u8,
    pub recent_damage_ms: u64,
    pub participant_bosses: Vec<String>,
    pub regeneration_percent: u32,
    pub phases: Vec<Phase>,
    pub sites: Vec<Site>,
}

pub fn seasons() -> &'static [Season] {
    static DATA: std::sync::OnceLock<Vec<Season>> = std::sync::OnceLock::new();
    DATA.get_or_init(|| {
        serde_json::from_str(include_str!(
            "../../../../../content/encounters/world-changes/shared-seasons.json"
        ))
        .unwrap_or_default()
    })
}

#[derive(Debug, Clone, Copy)]
pub struct Timing {
    pub opens_at: i64,
    pub closes_at: i64,
    pub bonus_until: i64,
    pub next_save_at: i64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Status {
    Pending,
    Active,
    Won,
    Failed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Journal {
    Closed,
    Active,
    Participated,
    Failed,
    Ineligible,
    Eligible,
    Claimed,
}

impl Journal {
    pub const VISIBLE: [Self; 6] = [
        Self::Active,
        Self::Participated,
        Self::Failed,
        Self::Ineligible,
        Self::Eligible,
        Self::Claimed,
    ];

    pub fn stage(self) -> i64 {
        self as i64
    }

    pub fn text(self) -> &'static str {
        match self {
            Self::Closed => LINES.closed,
            Self::Active => LINES.active,
            Self::Participated => LINES.participated,
            Self::Failed => LINES.failed,
            Self::Ineligible => LINES.ineligible,
            Self::Eligible => LINES.eligible,
            Self::Claimed => LINES.claimed,
        }
    }
}

#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Progress {
    phase: usize,
    ready_at: i64,
    // Each death retains its own next save, including out-of-order receipts.
    defeated: BTreeMap<String, (i64, i64)>,
    won_at: Option<i64>,
}

impl Progress {
    pub fn status(&self, timing: Timing, now: i64) -> Status {
        if self.won_at.is_some_and(|won| won <= now) {
            Status::Won
        } else if now >= timing.closes_at {
            Status::Failed
        } else if now < timing.opens_at {
            Status::Pending
        } else {
            Status::Active
        }
    }

    pub fn active_phase(&self, timing: Timing, now: i64) -> Option<usize> {
        (self.won_at.is_none()
            && self.status(timing, now) == Status::Active
            && now >= self.ready_at)
            .then_some(self.phase)
    }

    pub fn bonus_active(&self, timing: Timing, now: i64) -> bool {
        now < timing.bonus_until && self.status(timing, now) == Status::Won
    }

    pub fn journal(&self, timing: Timing, now: i64, claimed: Option<bool>) -> Journal {
        match (self.status(timing, now), claimed) {
            (_, Some(true)) => Journal::Claimed,
            (Status::Pending, _) => Journal::Closed,
            (_, _) if now >= timing.bonus_until => Journal::Closed,
            (Status::Failed, _) => Journal::Failed,
            (Status::Active, Some(false)) => Journal::Participated,
            (Status::Active, None) => Journal::Active,
            (Status::Won, None) => Journal::Ineligible,
            (Status::Won, Some(false)) => Journal::Eligible,
        }
    }

    pub fn boss_available(&self, phase: &Phase, boss: &str, now: i64) -> bool {
        self.defeated.get(boss).is_none_or(|last| {
            phase
                .window_ms
                .is_some_and(|window| now.saturating_sub(last.0) >= window)
        })
    }

    pub fn credit(
        &mut self,
        phases: &[Phase],
        timing: Timing,
        phase: usize,
        boss: &str,
        at: i64,
    ) -> bool {
        let Some(rule) = phases.get(phase) else {
            return false;
        };
        if self.active_phase(timing, at) != Some(phase)
            || !rule.bosses.iter().any(|key| key == boss)
            || !self.boss_available(rule, boss, at)
        {
            return false;
        }

        self.defeated
            .insert(boss.to_owned(), (at, timing.next_save_at));
        if self.defeated.len() != rule.bosses.len() {
            return true;
        }
        let Some((newest, next_save)) = self.defeated.values().max().copied() else {
            return false;
        };
        if rule.window_ms.is_some_and(|window| {
            self.defeated
                .values()
                .any(|(at, _)| newest.saturating_sub(*at) >= window)
        }) {
            return true;
        }

        self.phase += 1;
        self.defeated.clear();
        if self.phase == phases.len() {
            self.won_at = Some(newest);
        } else {
            self.ready_at =
                if rule.next_save { next_save } else { newest }.saturating_add(rule.delay_ms);
        }
        true
    }
}
