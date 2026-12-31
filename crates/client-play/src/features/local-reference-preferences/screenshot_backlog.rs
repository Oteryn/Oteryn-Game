//! One frame per second, bounded by age, count and 64 MiB, scoped to the current session.
use super::{CaptureSource, Pixels, SettingsState, screenshot_directory};
use crate::play::{
    PlayLink,
    mailbox::{Mailbox, lock},
};
use std::{
    collections::VecDeque,
    io,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, Weak},
    time::{Duration, Instant},
};
#[path = "screenshot_credits.rs"]
mod credits;
#[path = "screenshot_pvp.rs"]
mod pvp;

#[derive(Default)]
pub(in super::super) struct ScreenshotRuntime {
    readback_epoch: u64,
    frames: VecDeque<(Instant, Arc<Pixels>)>,
    last_frame: Option<Instant>,
    last_pvp_query: Option<Instant>,
    credits: credits::Tracker,
    pvp: pvp::Engagements,
    placed_pvp: pvp::PlacedEngagements,
    pvp_mailbox: Weak<Mutex<Mailbox>>,
    pvp_pending: usize,
    last_bestiary_query: Option<Instant>,
    activity: Option<u64>,
    previous: Option<Signals>,
    options: Option<[bool; 18]>,
    trigger_revisions: [u64; 18],
    queried_kills: Option<u64>,
    stages_at_request: Option<oteryn_client_ui::charm_progression::BestiaryStages>,
    automatic_pending: [bool; 18],
    game_only: Option<bool>,
    /// The name and the level of the character, for the file names.
    character: String,
}

/// The events by the index of their trigger, `AutoScreenshotEvents` of OTClient.
const EVENTS: [&str; 18] = [
    "BestiaryEntryUnlocked",
    "BestiaryEntryCompleted",
    "BossDefeated",
    "PlayerAttacking",
    "HighestDamageDealt",
    "HighestHealingDone",
    "ValuableLoot",
    "LowHealth",
    "SkillUp",
    "LevelUp",
    "Death",
    "Achievement",
    "TreasureFound",
    "GiftofLifeTriggered",
    "DeathPvE",
    "DeathPvP",
    "PlayerKill",
    "PlayerKillAssist",
];
struct Signals {
    events: super::CaptureObservations,
    bestiary: Option<oteryn_client_ui::charm_progression::BestiaryStages>,
    combat: crate::screenshots::CombatCaptureFacts,
    deaths: u64,
    achievement: Option<u32>,
    level: Option<u32>,
    skills: Option<[u16; 8]>,
}
impl Signals {
    fn typed_death_since(&self, previous: &Self, pvp: bool) -> bool {
        self.deaths != 0
            && self.events.confirmed_death == Some((self.deaths, pvp))
            && previous.events.confirmed_death != self.events.confirmed_death
    }

    fn read(link: &PlayLink, bestiary: bool) -> Self {
        let panel = link.skill_progress_panel();
        let facts = link.screenshot_facts();
        Self {
            events: link.capture_observations(),
            bestiary: bestiary.then(|| link.capture_bestiary_stages()).flatten(),
            combat: link.combat_capture_facts(),
            deaths: facts.deaths,
            achievement: facts.achievement,
            level: panel.complete.map(|s| s.level),
            skills: panel.snapshot.map(|s| s.skills.map(|skill| skill.level)),
        }
    }
}
pub enum CaptureAction {
    Idle,
    Buffer,
    PvpSituation,
    Save,
}

pub struct SituationCapture {
    pub id: u64,
    directory: String,
    label: String,
}

impl SituationCapture {
    pub fn save(&self, frame: &Pixels) -> io::Result<PathBuf> {
        frame.save_to(
            &screenshot_directory(Path::new(&self.directory))?,
            &self.label,
        )
    }
}

pub struct ScreenshotBatch {
    directory: String,
    label: String,
    frames: VecDeque<(Instant, Arc<Pixels>)>,
}

impl ScreenshotBatch {
    pub fn save(&self, current: &Pixels) -> io::Result<Vec<PathBuf>> {
        let folder = screenshot_directory(Path::new(&self.directory))?;
        self.frames
            .iter()
            .map(|(_, frame)| frame.as_ref())
            .chain([current])
            .map(|frame| frame.save_to(&folder, &self.label))
            .collect()
    }
}

impl PlayLink {
    pub fn activity_generation(&self) -> u64 {
        crate::play::mailbox::lock(&self.mailbox).bar_actions.scope
    }
}

impl ScreenshotRuntime {
    fn invalidate(&mut self) {
        *self = Self {
            readback_epoch: self.readback_epoch.wrapping_add(1),
            ..Default::default()
        };
    }

    /// What the name of a picture tells before its date.
    fn label(&self, events: [bool; 18]) -> String {
        let event = EVENTS
            .into_iter()
            .zip(events)
            .find_map(|(name, happened)| happened.then_some(name));
        match event {
            Some(event) if self.character.is_empty() => event.to_owned(),
            Some(event) => format!("{}_{event}", self.character),
            None => self.character.clone(),
        }
    }
}

fn set_pvp_capture(mailbox: &mut Mailbox, enabled: bool) {
    if enabled {
        mailbox
            .capture_pvp_reports
            .get_or_insert_with(Default::default);
    } else {
        mailbox.capture_pvp_reports = None;
    }
}

impl SettingsState {
    #[cfg(bevy_shell)]
    pub fn bind_pvp_screenshot_session(&mut self, link: &PlayLink) {
        self.screenshot_runtime.pvp_mailbox = Arc::downgrade(&link.mailbox);
        set_pvp_capture(
            &mut lock(&link.mailbox),
            self.preferences.screenshots.triggers()[3],
        );
    }

    pub(in super::super) fn change_screenshot_triggers(&mut self, next: [bool; 18]) {
        let previous = self.preferences.screenshots.triggers();
        let runtime = &mut self.screenshot_runtime;
        for i in 0..next.len() {
            if previous[i] != next[i] {
                runtime.trigger_revisions[i] = runtime.trigger_revisions[i].wrapping_add(1);
                runtime.automatic_pending[i] = false;
                if i == 3 {
                    runtime.pvp_pending = 0;
                    runtime.placed_pvp.cancel();
                    if let Some(mailbox) = runtime.pvp_mailbox.upgrade() {
                        set_pvp_capture(&mut lock(&mailbox), next[i]);
                    }
                }
                if let Some(options) = &mut runtime.options {
                    options[i] = false;
                }
            }
        }
    }
    #[cfg(bevy_shell)]
    pub fn pending_screenshot_triggers(&self) -> [Option<u64>; 18] {
        let runtime = &self.screenshot_runtime;
        let enabled = self.preferences.screenshots.triggers();
        std::array::from_fn(|i| {
            (enabled[i] && runtime.automatic_pending[i]).then_some(runtime.trigger_revisions[i])
        })
    }
    pub fn cancel_screenshot(&mut self) {
        self.screenshot_runtime.pvp_pending = 0;
        self.screenshot_runtime.automatic_pending = [false; 18];
        self.screenshot_requested = false;
    }

    fn consume_screenshot(&mut self, now: Instant, pvp: bool) {
        let remaining = self
            .screenshot_runtime
            .pvp_pending
            .saturating_sub(usize::from(pvp));
        self.cancel_screenshot();
        self.screenshot_runtime.last_frame = Some(now);
        self.screenshot_runtime.pvp_pending = remaining;
        self.screenshot_runtime.automatic_pending[3] = remaining != 0;
    }
    #[cfg(bevy_shell)]
    pub fn screenshot_readback_epoch(&self) -> u64 {
        self.screenshot_runtime.readback_epoch
    }

    pub fn reset_screenshot_session(&mut self) {
        self.screenshot_runtime.invalidate();
        self.screenshot_requested = false;
    }
    pub fn process_screenshots(
        &mut self,
        now: Instant,
        link: Option<&PlayLink>,
        source: &mut impl CaptureSource,
    ) -> io::Result<Vec<PathBuf>> {
        let action = self.prepare_screenshots(now, link);
        let game_only = self.preferences.screenshots.effective().game_only;
        match action {
            CaptureAction::Idle => Ok(Vec::new()),
            CaptureAction::Buffer => {
                self.buffer_screenshot(now, source.capture(game_only)?);
                Ok(Vec::new())
            }
            CaptureAction::PvpSituation => {
                let Some(capture) = self.pvp_situation_capture() else {
                    return Ok(Vec::new());
                };
                let path = capture.save(&source.capture(game_only)?)?;
                self.complete_pvp_situation(capture.id);
                Ok(vec![path])
            }
            CaptureAction::Save => {
                let current = source.capture(game_only)?;
                let events = self.screenshot_runtime.automatic_pending;
                let batch = self.take_screenshot_batch(events);
                match batch.save(&current) {
                    Ok(paths) => {
                        self.consume_screenshot(now, true);
                        Ok(paths)
                    }
                    Err(error) => {
                        self.restore_screenshot_batch(batch);
                        Err(error)
                    }
                }
            }
        }
    }

    pub fn prepare_screenshots(&mut self, now: Instant, link: Option<&PlayLink>) -> CaptureAction {
        let preferences = self.preferences.screenshots.effective();
        let signals = link.map(|link| {
            if preferences.automatic_disabled
                || !(preferences.on_bestiary_complete || preferences.on_bestiary_unlock)
            {
                link.invalidate_capture_bestiary();
                self.screenshot_runtime.last_bestiary_query = None;
                self.screenshot_runtime.queried_kills = None;
                self.screenshot_runtime.stages_at_request = None;
            }
            Signals::read(
                link,
                !preferences.automatic_disabled
                    && (preferences.on_bestiary_complete || preferences.on_bestiary_unlock),
            )
        });
        let records = signals.as_ref().map_or([false; 2], |s| {
            let old = self
                .screenshot_runtime
                .previous
                .as_ref()
                .map(|p| p.combat)
                .unwrap_or_default();
            self.observe_impact_records(s.combat, old)
        });
        // The records are not observed during a transfer; keep them for after it.
        #[cfg(bevy_shell)]
        let transfer = self.preference_transfer_pending();
        #[cfg(not(bevy_shell))]
        let transfer = false;
        let activity = link.map(PlayLink::activity_generation);
        let runtime = &mut self.screenshot_runtime;
        if link.is_none()
            || runtime.game_only != Some(preferences.game_only)
            || runtime.activity != activity
        {
            let placed_pvp = (link.is_some() && runtime.activity == activity)
                .then(|| std::mem::take(&mut runtime.placed_pvp));
            runtime.invalidate();
            if let Some(placed_pvp) = placed_pvp {
                runtime.placed_pvp = placed_pvp;
            }
            runtime.game_only = Some(preferences.game_only);
            runtime.activity = activity;
        }
        runtime.character = link
            .map(|link| {
                let level = signals.as_ref().and_then(|signals| signals.level);
                let mut name = lock(&link.mailbox).party.own_character_name.clone();
                if let Some(level) = level {
                    name.push_str(&level.to_string());
                }
                name
            })
            .unwrap_or_default();
        let triggers = preferences.triggers();
        let previous = runtime.options.replace(triggers).unwrap_or(triggers);
        let enabled: [bool; 18] = std::array::from_fn(|i| previous[i] && triggers[i]);
        for (pending, active) in runtime.automatic_pending.iter_mut().zip(enabled) {
            *pending &= active;
        }
        if let (Some(link), Some(signals)) = (link, signals) {
            if triggers[16] || triggers[17] {
                let fresh = runtime.credits.poll(now, link);
                runtime.automatic_pending[16] |= enabled[16] && fresh[0];
                runtime.automatic_pending[17] |= enabled[17] && fresh[1];
            } else {
                runtime.credits = Default::default();
            }
            let bestiary = !preferences.automatic_disabled
                && (preferences.on_bestiary_complete || preferences.on_bestiary_unlock);
            let killed = runtime.queried_kills != Some(signals.events.credited_kills);
            // Each accepted reply publishes a new Arc even when no stage changed.
            // A refused query leaves the previous snapshot intact and still needs a retry.
            let unanswered = runtime
                .stages_at_request
                .as_ref()
                .zip(signals.bestiary.as_ref())
                .is_some_and(|(requested, latest)| Arc::ptr_eq(requested, latest));
            let interval = Duration::from_secs(if killed || unanswered { 2 } else { 4 });
            if bestiary
                && (killed || unanswered || !signals.events.kill_feed || signals.bestiary.is_none())
                && runtime
                    .last_bestiary_query
                    .is_none_or(|at| now.saturating_duration_since(at) >= interval)
                && link.refresh_capture_bestiary()
            {
                runtime.queried_kills = Some(signals.events.credited_kills);
                runtime.stages_at_request.clone_from(&signals.bestiary);
                runtime.last_bestiary_query = Some(now);
            }
            {
                let mut mailbox = lock(&link.mailbox);
                let mailbox = &mut *mailbox;
                runtime.pvp_mailbox = Arc::downgrade(&link.mailbox);
                set_pvp_capture(mailbox, triggers[3]);
                let panel = &mailbox.properties.party_skull;
                let hits = &mut mailbox.capture_player_hits.pending;
                if preferences.on_player_attacking && !preferences.automatic_disabled {
                    if runtime.last_pvp_query.is_none() {
                        // Establish the baseline from a fresh poll after enabling capture.
                        runtime.pvp.ignore_current_status(panel);
                    }
                    if panel.situation_attacker {
                        hits.clear();
                        if let Some(reports) = &mut mailbox.capture_pvp_reports {
                            runtime.placed_pvp.observe(reports.ids.drain(..));
                        }
                    } else {
                        let enabled = enabled[3] && runtime.previous.is_some();
                        let started = runtime.pvp.observe(panel, hits.drain(..), enabled);
                        runtime.pvp_pending = runtime.pvp_pending.saturating_add(started);
                        runtime.automatic_pending[3] = runtime.pvp_pending != 0;
                    }
                    if panel.selected
                        && !panel.pending
                        && runtime.last_pvp_query.is_none_or(|last| {
                            now.saturating_duration_since(last) >= pvp::POLL_INTERVAL
                        })
                    {
                        crate::play::feature_0134_party_skull::input::submit(
                            mailbox,
                            &link.commands,
                            oteryn_client_ui::party_skull::Intent::PvpStatus,
                        );
                        runtime.last_pvp_query = Some(now);
                    }
                } else {
                    hits.clear();
                    runtime.pvp = Default::default();
                    runtime.placed_pvp.cancel();
                    runtime.last_pvp_query = None;
                }
            }
            let (boss_baseline, boss_advanced) = if signals.events.personal_boss_events {
                (
                    true,
                    link.take_boss_defeat(enabled[2], runtime.automatic_pending[2]),
                )
            } else {
                link.boss_capture(
                    !preferences.automatic_disabled && preferences.on_boss_defeat,
                    now,
                )
            };
            runtime.automatic_pending[2] |= enabled[2] && boss_advanced;
            let full = signals.bestiary.is_some();
            if !preferences.automatic_disabled
                && let Some(previous) = &runtime.previous
            {
                let death = signals.deaths > previous.deaths;
                let level = previous
                    .level
                    .zip(signals.level)
                    .is_some_and(|(old, new)| new > old);
                let skill = previous
                    .skills
                    .zip(signals.skills)
                    .is_some_and(|(old, new)| old.into_iter().zip(new).any(|(a, b)| b > a));
                let achievement = previous
                    .achievement
                    .zip(signals.achievement)
                    .is_some_and(|(old, new)| new > old);
                let events = [
                    (
                        0,
                        !full && signals.events.tracker[0] > previous.events.tracker[0],
                    ),
                    (
                        1,
                        !full && signals.events.tracker[1] > previous.events.tracker[1],
                    ),
                    (
                        2,
                        !boss_baseline && signals.events.tracker[2] > previous.events.tracker[2],
                    ),
                    (
                        6,
                        signals.events.tracked_loot > previous.events.tracked_loot,
                    ),
                    (7, signals.events.low_health > previous.events.low_health),
                    (4, records[0]),
                    (5, records[1]),
                    (
                        12,
                        signals.combat.reward_collections > previous.combat.reward_collections,
                    ),
                    (8, skill),
                    (9, level),
                    (10, death),
                    (11, achievement),
                    (
                        13,
                        signals.events.gift_of_life > previous.events.gift_of_life,
                    ),
                    (14, signals.typed_death_since(previous, false)),
                    (15, signals.typed_death_since(previous, true)),
                ];
                for (i, advanced) in events {
                    runtime.automatic_pending[i] |= enabled[i] && advanced;
                }
                if let Some((old, current)) =
                    previous.bestiary.as_ref().zip(signals.bestiary.as_ref())
                    && !Arc::ptr_eq(old, current)
                {
                    for (race, stage) in current.iter() {
                        let last = old
                            .binary_search_by_key(race, |(id, _)| *id)
                            .map_or(0, |index| old[index].1);
                        let trigger = usize::from(*stage == 3);
                        runtime.automatic_pending[trigger] |= enabled[trigger] && *stage > last;
                    }
                }
            }
            let mut signals = signals;
            if transfer && let Some(previous) = &runtime.previous {
                let reward_collections = signals.combat.reward_collections;
                signals.combat = previous.combat;
                signals.combat.reward_collections = reward_collections;
            }
            runtime.previous = Some(signals);
            if !preferences.automatic_disabled && (preferences.on_level || preferences.on_skill) {
                link.poll_skill_progress(Duration::from_secs(2));
            }
        }
        let limit = usize::from(preferences.backlog_frames);
        while runtime.frames.len() > limit
            || (preferences.backlog_seconds > 0
                && runtime.frames.front().is_some_and(|(at, _)| {
                    now.saturating_duration_since(*at)
                        > Duration::from_secs(u64::from(preferences.backlog_seconds))
                }))
        {
            runtime.frames.pop_front();
        }
        if self.screenshot_requested || runtime.automatic_pending.contains(&true) {
            CaptureAction::Save
        } else if runtime.placed_pvp.pending().is_some() {
            CaptureAction::PvpSituation
        } else if link.is_some()
            && limit > 0
            && runtime
                .last_frame
                .is_none_or(|last| now.saturating_duration_since(last) >= Duration::from_secs(1))
        {
            CaptureAction::Buffer
        } else {
            CaptureAction::Idle
        }
    }

    pub fn pvp_situation_capture(&self) -> Option<SituationCapture> {
        Some(SituationCapture {
            id: self.screenshot_runtime.placed_pvp.pending()?,
            directory: self.preferences.screenshots.effective().directory,
            label: self
                .screenshot_runtime
                .label(std::array::from_fn(|index| index == 3)),
        })
    }

    pub fn complete_pvp_situation(&mut self, id: u64) {
        self.screenshot_runtime.placed_pvp.complete(id);
    }

    pub(crate) fn take_screenshot_batch(&mut self, events: [bool; 18]) -> ScreenshotBatch {
        ScreenshotBatch {
            directory: self.preferences.screenshots.effective().directory,
            label: self.screenshot_runtime.label(events),
            frames: std::mem::take(&mut self.screenshot_runtime.frames),
        }
    }

    pub fn restore_screenshot_batch(&mut self, batch: ScreenshotBatch) {
        self.screenshot_runtime.frames = batch.frames;
    }

    pub fn buffer_screenshot(&mut self, now: Instant, pixels: Pixels) {
        self.screenshot_runtime.last_frame = Some(now);
        let frames = &mut self.screenshot_runtime.frames;
        frames.push_back((now, Arc::new(pixels)));
        let limit = usize::from(self.preferences.screenshots.effective().backlog_frames);
        while frames.len() > limit
            || frames
                .iter()
                .map(|(_, frame)| frame.rgba.len())
                .sum::<usize>()
                > 64 << 20
        {
            frames.pop_front();
        }
    }

    #[cfg(bevy_shell)]
    /// Takes the batch for the image asked for by `captured`. A trigger that fired after the
    /// image was requested is not in it and waits for its own.
    pub fn submit_screenshot(
        &mut self,
        now: Instant,
        pvp: bool,
        captured: [Option<u64>; 18],
    ) -> ScreenshotBatch {
        let pending = self.pending_screenshot_triggers();
        self.consume_screenshot(now, pvp);
        // An event that came after the picture was taken still needs its own. Player fights
        // (3) are counted above.
        for (i, revision) in pending.into_iter().enumerate() {
            if i != 3 && revision.is_some() && revision != captured[i] {
                self.screenshot_runtime.automatic_pending[i] = true;
            }
        }
        self.take_screenshot_batch(std::array::from_fn(|i| {
            captured[i].is_some() && captured[i] == pending[i]
        }))
    }

    #[cfg(bevy_shell)]
    pub fn manual_screenshot_batch(
        &mut self,
        now: Instant,
        directory: String,
    ) -> (ScreenshotBatch, bool) {
        self.screenshot_runtime.last_frame = Some(now);
        let consumed = !(self.screenshot_requested
            || self.screenshot_runtime.automatic_pending.contains(&true));
        let frames = if consumed {
            std::mem::take(&mut self.screenshot_runtime.frames)
        } else {
            self.screenshot_runtime.frames.clone()
        };
        let label = self.screenshot_runtime.label([false; 18]);
        (
            ScreenshotBatch {
                directory,
                label,
                frames,
            },
            consumed,
        )
    }
}

#[cfg(all(any(test, feature = "test-support"), bevy_shell))]
#[test]
fn an_event_after_the_picture_keeps_its_own_screenshot() {
    let mut state = SettingsState::new(None);
    let mut preferences = state.preferences.clone();
    preferences.screenshots.automatic_disabled = false;
    preferences.screenshots.on_level = true;
    preferences.screenshots.on_achievement = true;
    state.apply(preferences);
    state.screenshot_runtime.automatic_pending[9] = true;
    let captured = state.pending_screenshot_triggers();
    state.screenshot_runtime.automatic_pending[11] = true;
    let _ = state.submit_screenshot(Instant::now(), false, captured);
    let pending = state.pending_screenshot_triggers();
    assert!(pending[9].is_none(), "the level has its picture");
    assert!(pending[11].is_some(), "the achievement still waits for one");
}
