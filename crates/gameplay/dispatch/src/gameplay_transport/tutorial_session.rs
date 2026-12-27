//! Tutorial composition. Reads are retried from the durable owner rather than dropping
//! a session's tracking after a failed read. No Channel lock is held during PostgreSQL work.
use super::{ComposedFreshAdmission, LaneStepError};
use crate::durability::character_progression::{
    CharacterProgressionError, CurrentCharacterGameplayFence,
};
use crate::durability::character_tutorial::{StoredTutorialProgress, TutorialProgressOutcome};
use crate::foundation::{GameSessionId, MovementLocalPosition};
use oteryn_gameplay_quests::tutorial::{
    ISLET_TEMPLE, TutorialEvent, TutorialProgress, TutorialStep, TutorialTransition,
    tutorial_transition,
};
use oteryn_protocol_oteryn::tutorial_notices::TutorialNotice;
use std::collections::{HashMap, VecDeque};
use std::sync::Mutex;

#[derive(Default)]
struct TutorialSession {
    notices: VecDeque<TutorialNotice>,
    inventory_changed: bool,
    vocation: Option<super::vocation_choice::RetainedNpcVocation>,
    /// The committed progress as last read, so a step does not ask for it again. A Character
    /// without a row is kept as `Departed`: neither owes a step anything.
    progress: Option<TutorialProgress>,
    /// Moves on with every write of the progress; a read that started before it is not kept.
    progress_epoch: u64,
}

#[derive(Default)]
pub(super) struct TutorialSessions(Mutex<HashMap<GameSessionId, TutorialSession>>);

impl TutorialSessions {
    pub(super) fn vocation(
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
    pub(super) fn retain_vocation(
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
    pub(super) fn clear_vocation(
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

    fn progress(&self, session: GameSessionId) -> (Option<TutorialProgress>, u64) {
        self.0.lock().map_or((None, 0), |sessions| {
            sessions
                .get(&session)
                .map_or((None, 0), |state| (state.progress, state.progress_epoch))
        })
    }

    fn retain_progress(&self, session: GameSessionId, epoch: u64, progress: TutorialProgress) {
        if let Ok(mut sessions) = self.0.lock() {
            let state = sessions.entry(session).or_default();
            if state.progress_epoch == epoch {
                state.progress = Some(progress);
            }
        }
    }

    /// The stored progress was, or may have been, written: the next step reads it again.
    pub(super) fn progress_changed(&self, session: GameSessionId) {
        if let Ok(mut sessions) = self.0.lock() {
            let state = sessions.entry(session).or_default();
            state.progress = None;
            state.progress_epoch = state.progress_epoch.wrapping_add(1);
        }
    }

    /// Whether a step from `cell` can still owe a tutorial transition.
    pub(super) fn step_owes_progress(
        &self,
        session: GameSessionId,
        cell: MovementLocalPosition,
    ) -> bool {
        past_islet(cell)
            && self
                .progress(session)
                .0
                .is_none_or(|progress| owed(progress, cell) != (false, false))
    }

    pub(super) fn notice(&self, session: GameSessionId, notice: TutorialNotice) {
        if let Ok(mut sessions) = self.0.lock() {
            let queue = &mut sessions.entry(session).or_default().notices;
            // A slow client cannot turn repeated hole attempts into an unbounded queue.
            if queue.len() < 8 {
                queue.push_back(notice);
            }
        }
    }

    pub(super) fn take(&self, session: GameSessionId) -> Option<TutorialNotice> {
        self.0.lock().ok()?.get_mut(&session)?.notices.pop_front()
    }

    pub(super) fn discard_notices(&self, session: GameSessionId) {
        if let Ok(mut sessions) = self.0.lock()
            && let Some(state) = sessions.get_mut(&session)
        {
            state.notices.clear();
        }
    }

    pub(super) fn inventory_changed(&self, session: GameSessionId) {
        if let Ok(mut sessions) = self.0.lock() {
            sessions.entry(session).or_default().inventory_changed = true;
        }
    }

    pub(super) fn take_inventory_changed(&self, session: GameSessionId) -> bool {
        self.0.lock().is_ok_and(|mut sessions| {
            sessions
                .get_mut(&session)
                .is_some_and(|state| std::mem::take(&mut state.inventory_changed))
        })
    }

    pub(super) fn forget(&self, session: GameSessionId) {
        if let Ok(mut sessions) = self.0.lock() {
            sessions.remove(&session);
        }
    }
}

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(super) async fn complete_tutorial_islet_admission(
        &self,
        budget: &super::AdmissionRetryBudget<'_>,
        actor: crate::foundation::ExactActorRef,
        session: GameSessionId,
    ) -> bool {
        if !self.tutorial_enabled().await {
            return true;
        }
        let fence = match self.current_quest_fence_within(budget, session).await {
            Ok(Some(fence)) => fence,
            Ok(None) => return super::refuse_arrival("tutorial_fence", "session_ended"),
            Err(()) => return super::refuse_arrival("tutorial_fence", "unavailable"),
        };
        let stored = match budget
            .retry_unavailable(async || {
                self.tutorial_progress(fence)
                    .await
                    .map_err(|()| super::AdmissionRefusal::Unavailable)
            })
            .await
        {
            Ok(Some(stored)) => stored,
            Ok(None) => return true,
            Err(_) => return super::refuse_arrival("tutorial_progress", "unavailable"),
        };
        if !stored.pending_islet {
            return true;
        }
        let placed = {
            let runtime = self.runtime.lock().await;
            if runtime.player_control_facts(actor, session).is_err()
                || runtime.owner_fence().is_err()
            {
                return super::refuse_arrival("tutorial_actor", "not_current");
            }
            let Ok(position) = runtime.read_actor_position(actor) else {
                return super::refuse_arrival("tutorial_actor", "unpositioned");
            };
            self.placed_record(&runtime, position.position())
        };
        match budget
            .retry_refused_pass(super::progression_pass_refused, async || {
                self.root
                    .complete_tutorial_islet_placement(self.character, self.holder, fence, placed)
                    .await
            })
            .await
        {
            Ok(true) => {
                self.track_respawned(session, actor, &placed, fence);
                true
            }
            Ok(false) => true,
            Err(error) => super::refuse_arrival("tutorial_placement", format_args!("{error:?}")),
        }
    }

    pub(super) async fn tutorial_enabled(&self) -> bool {
        let start = self.runtime.lock().await.respawn_position();
        (start.x, start.y, start.floor) == ISLET_TEMPLE
    }

    pub(super) async fn tutorial_event(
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

    pub(super) async fn tutorial_progress(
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

    pub(super) async fn read_tutorial_admission_position(
        &self,
        fence: CurrentCharacterGameplayFence,
    ) -> Result<super::last_position::AdmissionPosition, ()> {
        let read = self.read_login_position(fence).await?;
        self.tutorial_admission_position(fence, read).await
    }

    /// What `read` decides, once the tutorial's own placement is settled.
    pub(super) async fn tutorial_admission_position(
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

    pub(super) async fn reconcile_tutorial_position(
        &self,
        fence: CurrentCharacterGameplayFence,
        cell: MovementLocalPosition,
    ) -> Result<(), ()> {
        self.reconcile_tutorial_position_durable(fence, cell)
            .await
            .map_err(drop)
    }

    pub(super) async fn reconcile_tutorial_position_durable(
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
const NO_PROGRESS: TutorialProgress = TutorialProgress {
    step: TutorialStep::Departed,
    hunting: false,
    corruptor: false,
};

/// The land behind the forcefield, where a position proves that it was crossed.
fn past_islet(cell: MovementLocalPosition) -> bool {
    tutorial_cell(cell)
        && !((ISLET.x.0..=ISLET.x.1).contains(&cell.x) && (ISLET.y.0..=ISLET.y.1).contains(&cell.y))
}

/// The forcefield and hunting transitions that `progress` still owes at `cell`, which is
/// [`past_islet`]. The forcefield arms the hunting hint.
fn owed(progress: TutorialProgress, cell: MovementLocalPosition) -> (bool, bool) {
    let forcefield = progress.step == TutorialStep::Islet;
    let hunting = ISLET.hunting_x.contains(&cell.x)
        && cell.y == ISLET.hunting_y
        && cell.floor == ISLET.floor
        && (forcefield || progress.hunting);
    (forcefield, hunting)
}

fn tutorial_failure(error: CharacterProgressionError) -> LaneStepError {
    match error {
        CharacterProgressionError::Unavailable(error) => LaneStepError::classify(&error),
        _ => LaneStepError::Unavailable,
    }
}

#[cfg(test)]
#[test]
fn settled_or_missing_progress_owes_a_step_nothing_until_it_is_written() -> Result<(), String> {
    let mut id = [7; 16];
    (id[6], id[8]) = (0x70, 0x80);
    let session = GameSessionId::decode(&id).map_err(|error| format!("{error:?}"))?;
    let at = |x, y| MovementLocalPosition { x, y, floor: 7 };
    let (islet, land, hunting) = (at(32534, 32513), at(32544, 32515), at(32561, 32485));
    let sessions = TutorialSessions::default();
    // Nothing is known yet: only the land behind the forcefield asks.
    assert!(!sessions.step_owes_progress(session, islet));
    assert!(sessions.step_owes_progress(session, land));

    sessions.retain_progress(session, 0, NO_PROGRESS);
    assert!(!sessions.step_owes_progress(session, land));
    assert!(!sessions.step_owes_progress(session, hunting));

    // The write drops the known value, and a read that started before it is not kept.
    sessions.progress_changed(session);
    assert!(sessions.step_owes_progress(session, land));
    sessions.retain_progress(session, 0, NO_PROGRESS);
    assert!(sessions.step_owes_progress(session, land));

    let mut progress = TutorialProgress {
        step: TutorialStep::Island,
        hunting: true,
        corruptor: true,
    };
    sessions.retain_progress(session, 1, progress);
    assert!(!sessions.step_owes_progress(session, land));
    assert!(sessions.step_owes_progress(session, hunting));
    progress.step = TutorialStep::Islet;
    progress.hunting = false;
    sessions.retain_progress(session, 1, progress);
    assert!(sessions.step_owes_progress(session, land));
    assert_eq!(owed(progress, hunting), (true, true));
    Ok(())
}

pub(super) fn tutorial_cell(cell: MovementLocalPosition) -> bool {
    crate::content::newhaven_tutorial_land::contains(cell.x, cell.y, cell.floor)
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Islet {
    x: (i32, i32),
    y: (i32, i32),
    hunting_x: [i32; 2],
    hunting_y: i32,
    floor: i16,
}

// Invalid embedded content is a build defect.
#[allow(clippy::expect_used)]
static ISLET: std::sync::LazyLock<Islet> = std::sync::LazyLock::new(|| {
    serde_json::from_str(include_str!(
        "../../../../../content/quests/tutorial-islet.json"
    ))
    .expect("invalid tutorial-islet content")
});

#[test]
fn loads_islet() {
    assert!(ISLET.x.0 <= ISLET.x.1);
}
