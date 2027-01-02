//! Movement part of `gameplay_transport::last_position::periodic`, moved unchanged from `oteryn-gameplay-dispatch`.

use super::{Captured, RetainedPosition, WRITER_MAX_SLEEP, WRITER_MIN_PAUSE};
#[cfg(any(test, feature = "test-support"))]
use super::{RetainedCaptureBoundary, retained_capture_pause};
use crate::durability::character_last_position::{
    LAST_POSITION_WRITE_BATCH, LastPositionWrite, PeriodicLastPosition, ScopedPeriodicLastPosition,
};
use crate::durability::character_progression::CurrentCharacterGameplayFence;
use crate::durability::fresh_admission::FreshAdmissionStore;
use crate::foundation::GameSessionId;
use crate::gameplay_transport::host::{MovementHost, MovementOwner, operator_event};
use oteryn_gameplay_dispatch_core::gameplay_transport::first;
use oteryn_gameplay_dispatch_core::gameplay_transport::last_position::{
    Capture, LAST_POSITION_WRITE_INTERVAL, Saved, Track,
};
use std::time::Instant;

enum PeriodicCapture {
    Ready(Box<Capture>),
    Retained(RetainedPosition),
}

impl<'o, 'a, 'f, 's, H: MovementHost> MovementOwner<'o, 'a, 'f, 's, H> {
    /// §3.2 periodic writes (`CHARPOS0-RL-01`): sleep until the earliest deadline (at most
    /// [`WRITER_MAX_SLEEP`], at least [`WRITER_MIN_PAUSE`]), then write every due session. It
    /// never ends on its own and parks once `shutdown` is requested.
    pub async fn run_last_position_writes(&self, shutdown: &oteryn_foundation::CancellationToken) {
        loop {
            let now = Instant::now();
            let wake = self
                .states
                .last_positions
                .next_due()
                .map_or(now + WRITER_MAX_SLEEP, |due| {
                    due.min(now + WRITER_MAX_SLEEP)
                })
                .max(now + WRITER_MIN_PAUSE);
            if first(
                tokio::time::sleep_until(tokio::time::Instant::from_std(wake)),
                shutdown.cancelled(),
            )
            .await
            .is_none()
            {
                std::future::pending::<()>().await;
            }
            self.write_due_last_positions(false).await;
        }
    }
    /// One pass of §3.2 writes: the due sessions, most overdue first, or with `all` the
    /// shutdown write of every tracked session, in batches of [`LAST_POSITION_WRITE_BATCH`]. A
    /// cell and vitals unchanged since their last write write nothing; a dead actor is skipped.
    /// Returns the number of failed writes, which stay due.
    pub async fn write_due_last_positions(&self, all: bool) -> usize {
        // Entry and return own the durable placement for an activity. Its Instance
        // track still supplies the actor to the other shutdown checkpoint writers.
        if matches!(
            self.runtime.lock().await.binding().runtime_scope(),
            crate::foundation::RuntimeScopeRefV1::Instance { .. }
        ) {
            return 0;
        }
        let due = self.states.last_positions.due(Instant::now(), all);
        let mut failed = 0;
        let batches: Vec<_> = due.chunks(LAST_POSITION_WRITE_BATCH).collect();
        let start = self.background_start("last-positions", batches.len());
        let count = batches.len();
        for index in (start..count).chain(0..start) {
            failed += self
                .background_turn(
                    "last-positions",
                    index + 1,
                    self.write_last_position_batch(batches[index]),
                )
                .await
                .0;
        }
        failed
    }

    /// One batch reads the candidate sessions' fences in one root pass and writes in one
    /// transaction (`CHARPOS0-RL-01`). Retained captures use the fence read before capture.
    /// The write transaction reads the retained vitals under that same fence.
    /// Returns the number of failed writes, and whether the store refused the whole batch.
    pub(super) async fn write_last_position_batch(
        &self,
        batch: &[(GameSessionId, Track)],
    ) -> (usize, bool) {
        self.root
            .with_background_operation(self.write_last_position_batch_inner(batch))
            .await
    }

    async fn write_last_position_batch_inner(
        &self,
        batch: &[(GameSessionId, Track)],
    ) -> (usize, bool) {
        let mut changed = Vec::with_capacity(batch.len());
        let mut failed = 0;
        for &(session, track) in batch {
            // What the memory of such a session shows is not stored.
            if self
                .states
                .journal
                .get()
                .is_some_and(|journal| journal.went_back(session))
            {
                continue;
            }
            match self.capture_last_position(&track, session).await {
                Captured::At(capture) => {
                    if capture.at.saturating_duration_since(track.checked)
                        > LAST_POSITION_WRITE_INTERVAL
                    {
                        operator_event("last_position_interval_exceeded");
                    }
                    if capture.pending_vocation_refill.is_none()
                        && self
                            .states
                            .last_positions
                            .tracked(session)
                            .is_some_and(|current| {
                                current.actor == track.actor
                                    && current.holds(Saved::of(&capture.record))
                            })
                    {
                        self.states
                            .last_positions
                            .settled(session, track.actor, None, capture.at);
                    } else {
                        changed.push((session, track, PeriodicCapture::Ready(capture)));
                    }
                }
                Captured::Vocation(retained) => {
                    changed.push((session, track, PeriodicCapture::Retained(retained)));
                }
                Captured::Held(_) => {}
                // The placement of its respawn writes the respawn cell.
                Captured::Dead => {}
                Captured::Gone => self.states.last_positions.forget(session),
            }
        }
        if changed.is_empty() {
            return (failed, false);
        }
        let current = match FreshAdmissionStore::from_root(self.root.clone())
            .current_sessions_at(changed.iter().map(|(session, _, _)| *session).collect())
            .await
        {
            Ok(current) => current,
            Err(error) => {
                operator_event(&format!("last_position_write_failed reason={error}"));
                return (failed + changed.len(), true);
            }
        };
        // `current` has one entry per changed session, in order; a missing one stays due.
        failed += changed.len().saturating_sub(current.len());
        let mut writes = Vec::with_capacity(changed.len());
        let mut fenced = Vec::with_capacity(changed.len());
        for ((session, track, capture), current) in changed.into_iter().zip(current) {
            let Some(current) = current else {
                failed += 1;
                continue;
            };
            // The fence `current_quest_fence` builds, with the admission revision (not read).
            if current.session_state() == crate::foundation::GameSessionState::Terminal {
                self.states.last_positions.forget(session);
                continue;
            }
            let Ok(character_id) =
                crate::domain::CharacterId::from_bytes(*current.commit().character_id().as_bytes())
            else {
                failed += 1;
                continue;
            };
            let capture = match capture {
                PeriodicCapture::Ready(capture) => capture,
                PeriodicCapture::Retained(retained) => {
                    let capture = match self
                        .capture_retained_tutorial_position(&track, session, character_id, retained)
                        .await
                    {
                        Captured::At(capture) => capture,
                        Captured::Dead => continue,
                        Captured::Gone => {
                            self.states.last_positions.forget(session);
                            continue;
                        }
                        Captured::Held(_) | Captured::Vocation(_) => {
                            failed += 1;
                            continue;
                        }
                    };
                    if capture.at.saturating_duration_since(track.checked)
                        > LAST_POSITION_WRITE_INTERVAL
                    {
                        operator_event("last_position_interval_exceeded");
                    }
                    #[cfg(any(test, feature = "test-support"))]
                    retained_capture_pause(RetainedCaptureBoundary::AfterCapture).await;
                    capture
                }
            };
            writes.push(ScopedPeriodicLastPosition {
                house: capture.house.clone(),
                pending_vocation_refill: capture.pending_vocation_refill,
                write: PeriodicLastPosition {
                    fence: CurrentCharacterGameplayFence {
                        character_id,
                        game_session_id: session,
                        connection_generation: current.current_connection_generation(),
                        character_lease_generation: current.current_character_lease().generation(),
                        runtime_scope: current.current_runtime_scope(),
                        scope_ownership_generation: current.current_scope_generation(),
                        expected_character_revision: track.revision,
                    },
                    write_sequence: capture.write_sequence,
                    record: capture.record,
                },
            });
            fenced.push((session, track, capture));
        }
        if writes.is_empty() {
            return (failed, false);
        }
        let outcomes = match self
            .root
            .write_scoped_character_last_positions(self.character, self.holder, writes)
            .await
        {
            Ok(outcomes) => outcomes,
            Err(error) => {
                operator_event(&format!("last_position_write_failed reason={error}"));
                for (session, track, _) in &fenced {
                    self.states.last_positions.unsettled(*session, track.actor);
                }
                return (failed + fenced.len(), true);
            }
        };
        failed += fenced.len().saturating_sub(outcomes.len());
        for ((session, track, capture), outcome) in fenced.into_iter().zip(outcomes) {
            match outcome {
                Ok(outcome) => {
                    // A retained capture never seeds the ordinary comparison cache.
                    // A subsequent retry can still refill the durable pools.
                    let saved = (outcome == LastPositionWrite::Written
                        && capture.pending_vocation_refill.is_none())
                    .then(|| Saved::of(&capture.record));
                    self.states
                        .last_positions
                        .settled(session, track.actor, saved, capture.at);
                }
                Err(error) => {
                    failed += 1;
                    self.states.last_positions.unsettled(session, track.actor);
                    operator_event(&format!("last_position_write_failed reason={error}"));
                }
            }
        }
        (failed, false)
    }
}
