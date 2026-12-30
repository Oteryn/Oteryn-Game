//! Movement part of `gameplay_transport::last_position::capture`, moved unchanged from `oteryn-gameplay-dispatch`.

use super::admission::{
    FirstEntryInput, first_entry_input, house_cell, initialize_first_entry_at, saved_cell_refused,
};
use super::{Captured, RetainedPosition, VocationCapture, position_of};
#[cfg(any(test, feature = "test-support"))]
use super::{RetainedCaptureBoundary, retained_capture_pause};
use crate::durability::character_last_position::{
    FinalLastPosition, HouseLastPosition, LastPositionCell, LastVitals,
};
use crate::durability::fresh_admission::FreshAdmissionStore;
use crate::foundation::{
    ChannelRuntimeV1, ExactActorRef, FirstEntryPosition, GameSessionId, MovementLocalPosition,
};
use crate::gameplay_transport::host::{MovementHost, MovementOwner, operator_event};
use oteryn_gameplay_dispatch_core::gameplay_transport::last_position::{
    AdmissionPosition, Capture, Track,
};
use oteryn_gameplay_dispatch_core::gameplay_transport::respawn_cell_admissible;
use oteryn_gameplay_domain::domain::carrier_values::CarrierError;
use std::time::Instant;

#[cfg(any(test, feature = "test-support"))]
tokio::task_local! {
    pub static PRE_FINAL_POSITION_RELEASE:
        std::cell::Cell<Option<oteryn_gameplay_dispatch_core::gameplay_transport::logout::RetryBarrier>>;
}

impl<'o, 'a, 'f, 's, H: MovementHost> MovementOwner<'o, 'a, 'f, 's, H> {
    pub async fn capture_retained_tutorial_position(
        &self,
        track: &Track,
        session: GameSessionId,
        character: crate::domain::CharacterId,
        retained: RetainedPosition,
    ) -> Captured {
        #[cfg(any(test, feature = "test-support"))]
        retained_capture_pause(RetainedCaptureBoundary::BeforeSlot).await;
        if character != retained.character {
            return Captured::Held("vocation");
        }
        let Some(_slot) = self.revision_sequencer.try_acquire(character) else {
            return Captured::Held("vocation");
        };
        self.capture_position(
            track,
            session,
            VocationCapture::Recheck(retained.occurrence),
        )
        .await
    }

    /// Capture `track`'s actor's current cell and `session`'s vitals under the runtime lock,
    /// with its record and a fresh write sequence. A dead actor (DEATH-2 §4.2, until its
    /// respawn) is not captured. Vitals that cannot be read (no spell state, or a health of 0 not
    /// yet recorded as a death) keep the ones the track last wrote, so a capture never saves the
    /// maxima it did not see.
    pub async fn capture_last_position(&self, track: &Track, session: GameSessionId) -> Captured {
        self.capture_position(track, session, VocationCapture::Hold)
            .await
    }

    /// The flow that alone can end its hold on the position of this session, by log token.
    fn position_held_by_flow(&self, session: GameSessionId) -> Option<&'static str> {
        if self.host.has_pending_paid_quest_callback(session) {
            Some("paid_quest_callback")
        } else if self.states.dawnport_departures.held(session)
            || self
                .states
                .npc_conversations
                .dawnport_choice(session)
                .is_some_and(|choice| choice.retained.is_some())
            || self
                .states
                .dawnport_trials
                .lock()
                .map_or(true, |held| held.contains(&session))
        {
            Some("dawnport")
        } else if self.states.guild_stone_moves.held(session) {
            Some("guild_stone")
        } else {
            None
        }
    }

    /// Whether the last position of a clean end is hidden only by a commit that settles without
    /// this end. A dead actor, an untracked session, a hold that another flow must end and a
    /// retained familiar logout, which only the next actor end supersedes, are not worth a wait.
    pub async fn final_position_settles(
        &self,
        session: GameSessionId,
        actor: ExactActorRef,
    ) -> bool {
        if self
            .states
            .last_positions
            .tracked(session)
            .is_none_or(|track| track.actor != actor)
            || self.position_held_by_flow(session).is_some()
        {
            return false;
        }
        let states = self.states.spell_states.lock().await;
        !states.is_dead(actor)
            && !states.has_retained_familiar_logout(actor, session)
            && states.has_pending_spell_commit_before_actor_end(actor, session)
    }

    async fn capture_position(
        &self,
        track: &Track,
        session: GameSessionId,
        vocation: VocationCapture,
    ) -> Captured {
        let actor = track.actor;
        let kept = track.written.and_then(|saved| saved.vitals);
        let runtime = self.runtime.lock().await;
        // A retained build may have committed its refill before live installation. Decide
        // which vitals are authoritative under the same guard that captures the live state.
        let pending_vocation_refill = match self.states.tutorial_sessions.vocation(session) {
            Ok(None) => self
                .states
                .last_positions
                .tracked(session)
                .filter(|current| current.actor == actor)
                .and_then(|current| current.trial_refill),
            Ok(Some(retained)) => match vocation {
                VocationCapture::Final => Some(retained.request.occurrence),
                VocationCapture::Hold => {
                    return Captured::Vocation(RetainedPosition {
                        character: retained.fence.character_id,
                        occurrence: retained.request.occurrence,
                    });
                }
                VocationCapture::Recheck(occurrence)
                    if retained.request.occurrence == occurrence =>
                {
                    Some(occurrence)
                }
                _ => return Captured::Held("vocation"),
            },
            Err(()) => return Captured::Held("vocation"),
        };
        if let Some(owner) = self.position_held_by_flow(session) {
            return Captured::Held(owner);
        }
        let house = runtime.house_actor_state(actor, session).ok();
        let (vitals, rest) = {
            let states = self.states.spell_states.lock().await;
            if states.enchanting_pending.contains(&(actor, session)) {
                return Captured::Held("enchanting");
            }
            if states.is_dead(actor) {
                return Captured::Dead;
            }
            if states.has_pending_spell_commit(actor, session) {
                return Captured::Held(
                    states
                        .pending_spell_commit_kind(actor, session)
                        .unwrap_or("familiar_logout"),
                );
            }
            // The native House owner above proves the actual actor/session/lease before
            // reading the same PlayerSpellState tuple. Generic Channel APIs remain closed.
            let state = if house.is_some() {
                states
                    .actors
                    .iter()
                    .find(|(held, bound, _)| *held == actor && *bound == session)
                    .map(|(_, _, state)| state)
            } else {
                states.get(&runtime, actor, session)
            };
            let vitals = match state.map(|state| state.saved_vitals()) {
                Some(Some((health, mana))) => LastVitals::new(health, mana).or(kept),
                Some(None) => None,
                None => kept,
            };
            let rest = state
                .map(|state| state.bed_rest_snapshot(self.owner_now().get()))
                .or_else(|| track.written.and_then(|saved| saved.rest));
            (vitals, rest)
        };
        let (cell, house) = if let Some(state) = house {
            let Some(house) =
                crate::durability::house_scope_handoff::HouseId::new(self.world_id, &state.house)
            else {
                return Captured::Gone;
            };
            (
                MovementLocalPosition {
                    x: state.position.x,
                    y: state.position.y,
                    floor: state.position.floor,
                },
                Some(HouseLastPosition {
                    house,
                    origin_channel: self.channel_id,
                    origin: LastPositionCell {
                        x: state.origin_position.x,
                        y: state.origin_position.y,
                        floor: state.origin_position.floor,
                    },
                }),
            )
        } else {
            let Ok(snapshot) = runtime.read_actor_position(actor) else {
                return Captured::Gone;
            };
            if snapshot.context() != runtime.pinned_movement_context() {
                return Captured::Gone;
            }
            (snapshot.position(), None)
        };
        let mut placed = self.placed_record(&runtime, cell);
        placed.record.vitals = vitals;
        placed.record.rest = rest;
        Captured::At(Box::new(Capture {
            record: placed.record,
            house,
            write_sequence: placed.write_sequence,
            at: Instant::now(),
            pending_vocation_refill,
        }))
    }

    /// §3.2 "At logout": the final position of a tracked session's fenced actor, which the
    /// terminal release writes in its own transaction. `None` for an untracked session.
    pub async fn final_last_position(
        &self,
        session: GameSessionId,
        actor: ExactActorRef,
    ) -> Option<FinalLastPosition> {
        if !self.host.resume_dawnport_departure(actor, session).await {
            return None;
        }
        let track = self.states.last_positions.tracked(session)?;
        if track.actor != actor {
            return None;
        }
        match self.capture_last_position(&track, session).await {
            Captured::At(capture) if capture.pending_vocation_refill.is_none() => {
                Some(FinalLastPosition {
                    record: capture.record,
                    write_sequence: capture.write_sequence,
                })
            }
            _ => None,
        }
    }

    /// The release store of `session`: `store` carrying the final position of a tracked
    /// session's fenced actor, or `store` itself with the reason why it carries none.
    pub async fn final_position_store(
        &self,
        store: &FreshAdmissionStore,
        session: GameSessionId,
        actor: ExactActorRef,
    ) -> (FreshAdmissionStore, Option<&'static str>) {
        let store = if self
            .runtime
            .lock()
            .await
            .house_actor_state(actor, session)
            .is_ok()
        {
            store.with_house_release_owner(self.holder)
        } else {
            store.clone()
        };
        let track = self
            .states
            .last_positions
            .tracked(session)
            .filter(|track| track.actor == actor);
        let mut missing = None;
        // The memory of a session whose unsaved play went back shows what is not stored: the HP of a
        // potion that is still there. Its last saved values stay.
        let dropped = self
            .states
            .journal
            .get()
            .is_some_and(|journal| journal.went_back(session) && false);
        let store = if dropped {
            missing = Some("unsaved_play_dropped");
            store
        } else if let Some(track) = track {
            let capture = self
                .capture_position(&track, session, VocationCapture::Final)
                .await;
            match capture {
                Captured::At(capture) => {
                    operator_event(&format!(
                        "event=session_rest_saved food_ms={:?} write_sequence={}",
                        capture.record.rest.map(|rest| rest[1]),
                        capture.write_sequence,
                    ));
                    let position = FinalLastPosition {
                        record: capture.record,
                        write_sequence: capture.write_sequence,
                    };
                    match (capture.house, capture.pending_vocation_refill) {
                        (Some(house), _) => {
                            store.with_final_house_position(position, house, self.holder)
                        }
                        (None, Some(occurrence)) => {
                            store.with_final_position_pending_refill(position, occurrence)
                        }
                        (None, None) => store.with_final_position(position),
                    }
                }
                not_captured => {
                    missing = Some(match not_captured {
                        Captured::Held(owner) => owner,
                        Captured::Dead => "dead",
                        Captured::Vocation(_) => "vocation",
                        _ => "gone",
                    });
                    store.clone()
                }
            }
        } else {
            store
        };
        #[cfg(any(test, feature = "test-support"))]
        if let Ok(Some(barrier)) = PRE_FINAL_POSITION_RELEASE.try_with(std::cell::Cell::take) {
            barrier.0.notify_one();
            barrier.1.notified().await;
        }
        (store, missing)
    }

    /// The first-entry step for a stored row that may have been saved in
    /// `left_house`. The House was asked first and did not take the Character back, so the row
    /// leads to the House entrance (HOUSE-RUNTIME-0 §6.3), its fallback and then step 4.
    pub async fn initialize_admitted_position_from(
        &self,
        runtime: &mut ChannelRuntimeV1,
        actor: ExactActorRef,
        session: GameSessionId,
        decided: &AdmissionPosition,
        left_house: Option<&HouseLastPosition>,
    ) -> Result<FirstEntryPosition, CarrierError> {
        let pinned_digest = runtime.content_pin().server_artifact_digest();
        let cells = self.movement_cells();
        let input = first_entry_input(decided, self.world_id, |cell| {
            saved_cell_refused(cells, cell)
        });
        let left_house = left_house.filter(|_| matches!(decided, AdmissionPosition::Stored(_)));
        let entrance = left_house.and_then(|left| self.house_entrance(left));
        let input = if left_house.is_some() {
            FirstEntryInput::Recorded(entrance)
        } else {
            input
        };
        // A respawn's fallback is DEATH-2b's; a stored cell's fallback never lands on a house
        // tile either.
        let stored = matches!(decided, AdmissionPosition::Stored(_));
        let door = self.door.lock().await;
        let reserved = |cell| {
            self.states
                .quest_callbacks
                .source_boss_reserves_position(cell)
        };
        let entry_start_allowed = !reserved(runtime.respawn_position());
        let walkable = |cell| {
            respawn_cell_admissible(
                self.movement_cells().index(),
                self.movement_cells().scope(),
                self.world_id,
                pinned_digest,
                door.blocking_cells(),
                cell,
            )
        };
        let entry = initialize_first_entry_at(
            runtime,
            actor,
            session,
            input,
            entry_start_allowed,
            |cell| {
                !reserved(cell)
                    && walkable(cell)
                    && !(stored && house_cell(self.movement_cells(), cell))
            },
        )?;
        if let (AdmissionPosition::Stored(row), FirstEntryPosition::Initialized(placed)) =
            (decided, &entry)
        {
            let saved = position_of(row.record.cell);
            let placed = placed.position();
            if (placed.x, placed.y, placed.floor) != (saved.x, saved.y, saved.floor) {
                // The Character logs in somewhere else than they left: name the failed check.
                operator_event(&format!(
                    "stored_position_replaced selected={} house={} reserved={} walkable={}",
                    matches!(input, FirstEntryInput::Recorded(_)),
                    house_cell(cells, saved),
                    reserved(saved),
                    walkable(saved),
                ));
            }
        }
        if let (Some(left), FirstEntryPosition::Initialized(placed)) = (left_house, &entry) {
            let placed = placed.position();
            let at_entrance = entrance.is_some_and(|entrance| {
                ChannelRuntimeV1::placement_fallback_cells(entrance).any(|cell| cell == placed)
            });
            if !at_entrance {
                operator_event(&format!(
                    "event=house_entrance_unavailable house={} known={}",
                    left.house.house_key(),
                    entrance.is_some(),
                ));
            }
        }
        Ok(entry)
    }

    /// The street tile a House puts a player out to, as its exit resolves it.
    fn house_entrance(&self, left: &HouseLastPosition) -> Option<MovementLocalPosition> {
        if self.bundle_map().is_none() {
            return Some(position_of(left.origin));
        }
        self.host
            .house_entrance(left.house.house_key())
            .map(|entrance| MovementLocalPosition {
                x: entrance.x,
                y: entrance.y,
                floor: entrance.floor,
            })
    }
}
