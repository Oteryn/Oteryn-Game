//! Core part of `gameplay_transport::tutorial_session`, moved unchanged from `oteryn-gameplay-dispatch`.

use crate::foundation::GameSessionId;
use crate::foundation::MovementLocalPosition;
use oteryn_gameplay_quests::tutorial::TutorialProgress;
use oteryn_gameplay_quests::tutorial::TutorialStep;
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
