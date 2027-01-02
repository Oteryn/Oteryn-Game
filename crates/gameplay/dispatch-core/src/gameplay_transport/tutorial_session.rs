//! Core part of `gameplay_transport::tutorial_session`, moved unchanged from `oteryn-gameplay-dispatch`.

use super::LaneStepError;
use crate::durability::character_progression::CharacterProgressionError;
use crate::durability::character_progression::CurrentCharacterGameplayFence;
use crate::durability::character_tutorial::StoredTutorialProgress;
use crate::durability::character_tutorial::TutorialProgressOutcome;
use crate::foundation::GameSessionId;
use crate::foundation::MovementLocalPosition;
use crate::gameplay_transport::AdmissionOwners;
use oteryn_gameplay_quests::tutorial::ISLET_TEMPLE;
use oteryn_gameplay_quests::tutorial::TutorialEvent;
use oteryn_gameplay_quests::tutorial::TutorialProgress;
use oteryn_gameplay_quests::tutorial::TutorialStep;
use oteryn_gameplay_quests::tutorial::TutorialTransition;
use oteryn_gameplay_quests::tutorial::tutorial_transition;
use oteryn_protocol_oteryn::tutorial_notices::TutorialNotice;
use std::collections::HashMap;
use std::collections::VecDeque;
use std::sync::Mutex;

#[derive(Default)]
pub struct TutorialSession {
    notices: VecDeque<TutorialNotice>,
    inventory_changed: bool,
    pub vocation: Option<super::vocation_choice::RetainedNpcVocation>,
    /// The committed progress as last read, so a step does not ask for it again. A Character
    /// without a row is kept as `Departed`: neither owes a step anything.
    pub progress: Option<TutorialProgress>,
    /// Moves on with every write of the progress; a read that started before it is not kept.
    progress_epoch: u64,
}

#[derive(Default)]
pub struct TutorialSessions(pub Mutex<HashMap<GameSessionId, TutorialSession>>);

impl TutorialSessions {
    pub fn vocation(
        &self,
        session: GameSessionId,
    ) -> Result<Option<super::vocation_choice::RetainedNpcVocation>, ()> {
        Ok(self
            .0
            .lock()
            .map_err(|_| ())?
            .get(&session)
            .and_then(|state| state.vocation.clone()))
    }
    pub fn retain_vocation(
        &self,
        session: GameSessionId,
        retained: super::vocation_choice::RetainedNpcVocation,
    ) -> bool {
        let Ok(mut sessions) = self.0.lock() else {
            return false;
        };
        let pending = &mut sessions.entry(session).or_default().vocation;
        if pending.as_ref().is_some_and(|old| old != &retained) {
            return false;
        }
        *pending = Some(retained);
        true
    }
    pub fn clear_vocation(
        &self,
        session: GameSessionId,
        occurrence: crate::durability::character_build::BuildOccurrence,
    ) {
        if let Ok(mut sessions) = self.0.lock()
            && let Some(state) = sessions.get_mut(&session)
            && state
                .vocation
                .as_ref()
                .is_some_and(|retained| retained.request.occurrence == occurrence)
        {
            state.vocation = None;
        }
    }

    pub fn progress(&self, session: GameSessionId) -> (Option<TutorialProgress>, u64) {
        self.0.lock().map_or((None, 0), |sessions| {
            sessions
                .get(&session)
                .map_or((None, 0), |state| (state.progress, state.progress_epoch))
        })
    }

    pub fn retain_progress(&self, session: GameSessionId, epoch: u64, progress: TutorialProgress) {
        if let Ok(mut sessions) = self.0.lock() {
            let state = sessions.entry(session).or_default();
            if state.progress_epoch == epoch {
                state.progress = Some(progress);
            }
        }
    }

    /// The stored progress was, or may have been, written: the next step reads it again.
    pub fn progress_changed(&self, session: GameSessionId) {
        if let Ok(mut sessions) = self.0.lock() {
            let state = sessions.entry(session).or_default();
            state.progress = None;
            state.progress_epoch = state.progress_epoch.wrapping_add(1);
        }
    }

    /// Whether a step from `cell` can still owe a tutorial transition.
    pub fn step_owes_progress(&self, session: GameSessionId, cell: MovementLocalPosition) -> bool {
        past_islet(cell)
            && self
                .progress(session)
                .0
                .is_none_or(|progress| owed(progress, cell) != (false, false))
    }

    pub fn notice(&self, session: GameSessionId, notice: TutorialNotice) {
        if let Ok(mut sessions) = self.0.lock() {
            let queue = &mut sessions.entry(session).or_default().notices;
            // A slow client cannot turn repeated hole attempts into an unbounded queue.
            if queue.len() < 8 {
                queue.push_back(notice);
            }
        }
    }

    pub fn take(&self, session: GameSessionId) -> Option<TutorialNotice> {
        self.0.lock().ok()?.get_mut(&session)?.notices.pop_front()
    }

    pub fn discard_notices(&self, session: GameSessionId) {
        if let Ok(mut sessions) = self.0.lock()
            && let Some(state) = sessions.get_mut(&session)
        {
            state.notices.clear();
        }
    }

    pub fn inventory_changed(&self, session: GameSessionId) {
        if let Ok(mut sessions) = self.0.lock() {
            sessions.entry(session).or_default().inventory_changed = true;
        }
    }

    pub fn take_inventory_changed(&self, session: GameSessionId) -> bool {
        self.0.lock().is_ok_and(|mut sessions| {
            sessions
                .get_mut(&session)
                .is_some_and(|state| std::mem::take(&mut state.inventory_changed))
        })
    }

    pub fn forget(&self, session: GameSessionId) {
        if let Ok(mut sessions) = self.0.lock() {
            sessions.remove(&session);
        }
    }
}

/// The land behind the forcefield, where a position proves that it was crossed.
pub fn past_islet(cell: MovementLocalPosition) -> bool {
    tutorial_cell(cell)
        && !((ISLET.x.0..=ISLET.x.1).contains(&cell.x) && (ISLET.y.0..=ISLET.y.1).contains(&cell.y))
}

/// The forcefield and hunting transitions that `progress` still owes at `cell`, which is
/// [`past_islet`]. The forcefield arms the hunting hint.
pub fn owed(progress: TutorialProgress, cell: MovementLocalPosition) -> (bool, bool) {
    let forcefield = progress.step == TutorialStep::Islet;
    let hunting = ISLET.hunting_x.contains(&cell.x)
        && cell.y == ISLET.hunting_y
        && cell.floor == ISLET.floor
        && (forcefield || progress.hunting);
    (forcefield, hunting)
}

pub fn tutorial_cell(cell: MovementLocalPosition) -> bool {
    crate::content::newhaven_tutorial_land::contains(cell.x, cell.y, cell.floor)
}
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Islet {
    pub x: (i32, i32),
    pub y: (i32, i32),
    pub hunting_x: [i32; 2],
    pub hunting_y: i32,
    pub floor: i16,
}

// Invalid embedded content is a build defect.
#[allow(clippy::expect_used)]
pub static ISLET: std::sync::LazyLock<Islet> = std::sync::LazyLock::new(|| {
    serde_json::from_str(include_str!(
        "../../../../../content/quests/tutorial-islet.json"
    ))
    .expect("invalid tutorial-islet content")
});

#[test]
fn loads_islet() {
    assert!(ISLET.x.0 <= ISLET.x.1);
}

impl AdmissionOwners<'_, '_, '_> {
    pub async fn tutorial_enabled(&self) -> bool {
        let start = self.runtime.lock().await.respawn_position();
        (start.x, start.y, start.floor) == ISLET_TEMPLE
    }

    pub async fn tutorial_event(
        &self,
        fence: CurrentCharacterGameplayFence,
        event: TutorialEvent,
    ) -> Result<Option<TutorialTransition>, ()> {
        self.tutorial_event_durable(fence, event)
            .await
            .map_err(drop)
    }

    /// Preserve a busy holder for command callers that repeat the command.
    async fn tutorial_event_durable(
        &self,
        fence: CurrentCharacterGameplayFence,
        event: TutorialEvent,
    ) -> Result<Option<TutorialTransition>, LaneStepError> {
        if !self.tutorial_enabled().await {
            return Ok(None);
        }
        let build = self
            .root
            .read_character_build_state(self.character, fence.character_id)
            .await
            .map_err(tutorial_failure)?;
        let group = self
            .root
            .read_familiar_group(self.character, self.holder, fence)
            .await
            .map_err(tutorial_failure)?
            .ok_or(LaneStepError::Unavailable)?;
        let mut stored = self.tutorial_progress_durable(fence).await?;
        for _ in 0..3 {
            let Some(next) = tutorial_transition(
                true,
                stored.map(|row| row.progress),
                event,
                build.vocation(),
                group.access(),
            ) else {
                return Ok(None);
            };
            // Before and after: a cancelled command may still have committed the write.
            self.states
                .tutorial_sessions
                .progress_changed(fence.game_session_id);
            let result = self
                .root
                .character_tutorial_progress(
                    self.character,
                    self.holder,
                    fence,
                    Some((stored.map_or(0, |row| row.version), next.progress)),
                )
                .await;
            self.states
                .tutorial_sessions
                .progress_changed(fence.game_session_id);
            match result.map_err(tutorial_failure)? {
                TutorialProgressOutcome::Written(_) => {
                    if let Some(hint) = next.hint {
                        self.states
                            .tutorial_sessions
                            .notice(fence.game_session_id, TutorialNotice::Hint(hint));
                    }
                    return Ok(Some(next));
                }
                TutorialProgressOutcome::Conflict(current) => stored = current,
                TutorialProgressOutcome::Unchanged(_) => return Ok(None),
                TutorialProgressOutcome::Read(_) => return Err(LaneStepError::Unavailable),
            }
        }
        Err(LaneStepError::Unavailable)
    }

    pub async fn tutorial_progress(
        &self,
        fence: CurrentCharacterGameplayFence,
    ) -> Result<Option<StoredTutorialProgress>, ()> {
        self.tutorial_progress_durable(fence).await.map_err(drop)
    }

    async fn tutorial_progress_durable(
        &self,
        fence: CurrentCharacterGameplayFence,
    ) -> Result<Option<StoredTutorialProgress>, LaneStepError> {
        let session = fence.game_session_id;
        let (_, epoch) = self.states.tutorial_sessions.progress(session);
        match self
            .root
            .character_tutorial_progress(self.character, self.holder, fence, None)
            .await
            .map_err(tutorial_failure)?
        {
            TutorialProgressOutcome::Read(row) => {
                self.states.tutorial_sessions.retain_progress(
                    session,
                    epoch,
                    row.map_or(NO_PROGRESS, |row| row.progress),
                );
                Ok(row)
            }
            _ => Err(LaneStepError::Unavailable),
        }
    }

    pub async fn read_tutorial_admission_position(
        &self,
        fence: CurrentCharacterGameplayFence,
    ) -> Result<super::last_position::AdmissionPosition, ()> {
        let read = self.read_login_position(fence).await?;
        self.tutorial_admission_position(fence, read).await
    }

    /// What `read` decides, once the tutorial's own placement is settled.
    pub async fn tutorial_admission_position(
        &self,
        fence: CurrentCharacterGameplayFence,
        read: crate::durability::login_position::LoginPosition,
    ) -> Result<super::last_position::AdmissionPosition, ()> {
        use super::last_position::AdmissionPosition;
        let decided = super::last_position::admission_position(&read);
        if matches!(decided, AdmissionPosition::Respawn(_)) {
            return Ok(decided);
        }
        if let Some(pending) = read.arrival {
            let (vitals, rest) = match &decided {
                AdmissionPosition::Stored(row) => (row.record.vitals, row.record.rest),
                _ => (None, None),
            };
            return Ok(AdmissionPosition::Arrival(pending, vitals, rest));
        }
        if !self.tutorial_enabled().await {
            return Ok(decided);
        }
        if read.tutorial.is_some_and(|stored| stored.pending_islet) {
            return Ok(AdmissionPosition::FirstLogin);
        }
        // A login changes the progress only of a Character without a vocation, and a chosen
        // vocation is never given back. Access can only suppress the change, so it is not read
        // before the owner is asked.
        if tutorial_transition(
            true,
            read.tutorial.map(|stored| stored.progress),
            TutorialEvent::Login,
            &read.vocation,
            false,
        )
        .is_some()
            && self
                .tutorial_event(fence, TutorialEvent::Login)
                .await?
                .is_some_and(|next| next.place_islet)
        {
            return Ok(AdmissionPosition::FirstLogin);
        }
        if let AdmissionPosition::Stored(row) = &decided {
            self.reconcile_tutorial_position(
                fence,
                MovementLocalPosition {
                    x: row.record.cell.x,
                    y: row.record.cell.y,
                    floor: row.record.cell.floor,
                },
            )
            .await?;
        }
        Ok(decided)
    }

    pub async fn reconcile_tutorial_position(
        &self,
        fence: CurrentCharacterGameplayFence,
        cell: MovementLocalPosition,
    ) -> Result<(), ()> {
        self.reconcile_tutorial_position_durable(fence, cell)
            .await
            .map_err(drop)
    }

    pub async fn reconcile_tutorial_position_durable(
        &self,
        fence: CurrentCharacterGameplayFence,
        cell: MovementLocalPosition,
    ) -> Result<(), LaneStepError> {
        if !past_islet(cell) {
            return Ok(());
        }
        let known = self
            .states
            .tutorial_sessions
            .progress(fence.game_session_id)
            .0;
        let progress = match known {
            Some(progress) => progress,
            None => self
                .tutorial_progress_durable(fence)
                .await?
                .map_or(NO_PROGRESS, |row| row.progress),
        };
        let (forcefield, hunting) = owed(progress, cell);
        if forcefield {
            self.tutorial_event_durable(fence, TutorialEvent::Forcefield)
                .await?;
        }
        if hunting {
            self.tutorial_event_durable(fence, TutorialEvent::Hunting)
                .await?;
        }
        Ok(())
    }
}

/// What a Character without a stored row owes a step: nothing, as after the departure.
pub const NO_PROGRESS: TutorialProgress = TutorialProgress {
    step: TutorialStep::Departed,
    hunting: false,
    corruptor: false,
};

fn tutorial_failure(error: CharacterProgressionError) -> LaneStepError {
    match error {
        CharacterProgressionError::Unavailable(error) => LaneStepError::classify(&error),
        _ => LaneStepError::Unavailable,
    }
}
