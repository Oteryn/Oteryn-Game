//! Reconcile the confirmed travel commit, place once, then consume its obligation.
use super::newhaven_travel::TravelOutcome;
use super::npc_travel::{FeeOutcome, TravelCapture, TravelStep};
use super::*;
use crate::durability::character_progression::CharacterProgressionError;
use crate::durability::npc_travel::{ConsumeReplay, TravelRefusal};
use oteryn_protocol_oteryn::npc_service::NpcIntentDisposition;

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(super) async fn newhaven_chase_step(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
    ) -> Option<(StepOutcome, Option<Duration>)> {
        if self.states.newhaven_travel.held(session) {
            return None;
        }
        self.chase_step_now(actor, session).await
    }

    pub(super) async fn consume_admitted_newhaven_arrival(
        &self,
        budget: &AdmissionRetryBudget<'_>,
        session: GameSessionId,
        actor: ExactActorRef,
        decided: Option<&last_position::AdmissionPosition>,
    ) -> bool {
        let Some(last_position::AdmissionPosition::Arrival(pending, vitals, rest)) = decided else {
            if !self
                .consume_admitted_respawn(budget, session, actor, decided)
                .await
            {
                return false;
            }
            return self
                .complete_tutorial_islet_admission(budget, actor, session)
                .await;
        };
        let mut fence = match self.current_quest_fence_within(budget, session).await {
            Ok(Some(fence)) => fence,
            Ok(None) => return refuse_arrival("arrival_fence", "session_ended"),
            Err(()) => return refuse_arrival("arrival_fence", "unavailable"),
        };
        let placed = {
            let runtime = self.runtime.lock().await;
            if runtime.player_control_facts(actor, session).is_err()
                || runtime.owner_fence().is_err()
            {
                return refuse_arrival("arrival_actor", "not_current");
            }
            let Ok(position) = runtime.read_actor_position(actor) else {
                return refuse_arrival("arrival_actor", "unpositioned");
            };
            let mut placed = self.placed_record(&runtime, position.position());
            placed.record.vitals = *vitals;
            placed.record.rest = *rest;
            placed
        };
        let mut slot = self.revision_sequencer.acquire(fence.character_id).await;
        let Ok(revision) = budget
            .retry_unavailable(async || {
                slot.cursor(self.root, self.character)
                    .await
                    .map_err(|_| AdmissionRefusal::Unavailable)
            })
            .await
        else {
            return refuse_arrival("arrival_revision", "unavailable");
        };
        fence.expected_character_revision = revision;
        let consumed = budget
            .retry_refused_pass(
                |error| {
                    matches!(
                        error,
                        crate::durability::npc_travel::TravelStoreError::Storage(error)
                            if error.is_holder_unavailable()
                    )
                },
                async || {
                    self.root
                        .consume_npc_pending_arrival_placed(
                            self.character,
                            self.holder,
                            fence,
                            pending.occurrence,
                            placed,
                        )
                        .await
                },
            )
            .await;
        slot.observe_home_town();
        if let Err(error) = consumed {
            return refuse_arrival("arrival_consumption", format_args!("{error:?}"));
        }
        self.track_respawned(session, actor, &placed, fence);
        true
    }

    async fn travel_recovery_fence(
        &self,
        session: GameSessionId,
        budget: &AdmissionRetryBudget<'_>,
        stage: &'static str,
    ) -> Option<crate::durability::character_progression::CurrentCharacterGameplayFence> {
        match budget
            .retry_command_guard(async || self.current_quest_fence_durable(session).await)
            .await
        {
            Ok(fence) => fence,
            Err(error) => {
                operator_event(&format!(
                    "event=session_durability_failed stage={stage} kind={}",
                    super::logout::durability_failure_kind(&error)
                ));
                None
            }
        }
    }

    /// None keeps the invocation held. A typed refusal is a known abort; a database
    /// error never releases the hold or repeats a placement already recorded in memory.
    pub(super) async fn reconcile_newhaven_travel(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
    ) -> Option<TravelOutcome> {
        let budget = AdmissionRetryBudget::for_command(self.root);
        let fence = self
            .travel_recovery_fence(session, &budget, "travel_commit_fence")
            .await?;
        let (frozen, capture, route, committed, mut placed) = {
            let mut holds = self.states.newhaven_travel.holds.lock().ok()?;
            let held = holds.get(&session)?;
            if held.actor != actor || held.capture.session != fence.item_fence() {
                return None;
            }
            if !held.slot.is_held() {
                holds.remove(&session);
                return Some(TravelOutcome::Refused(TravelRefusal::UnavailableRoute));
            }
            (
                held.frozen.clone(),
                held.capture.clone(),
                held.route.clone(),
                held.committed,
                held.placed,
            )
        };
        let paid = matches!(&route, newhaven_travel::Departure::Paid(_));
        // A paid fare is an accepted NPC conversation, refused or not. When its stream was
        // lost, the original command replays that result instead of staying pending.
        let finish_ingress = || {
            let ingress = &self.states.command_ingress;
            if paid && ingress.reconcilable(frozen.command) {
                ingress.complete_npc(frozen.command, NpcIntentDisposition::Ok)?;
            }
            Some(())
        };
        let postman_tour = matches!(
            &route,
            newhaven_travel::Departure::Paid(request) if request.route.postman_tour_passage().is_some()
        );
        if !committed {
            let result = match route {
                newhaven_travel::Departure::Tutorial(route) => self
                    .root
                    .commit_newhaven_travel(
                        self.character,
                        self.holder,
                        fence,
                        frozen.command,
                        frozen.arrival,
                        route,
                    )
                    .await
                    .map(Ok),
                newhaven_travel::Departure::Quest(proof) => {
                    match super::npc_command::catalogue::teleport::commit(
                        self,
                        actor,
                        fence,
                        *proof,
                        frozen.arrival,
                        &capture,
                    )
                    .await?
                    {
                        Ok(arrival) => Ok(Ok(arrival)),
                        Err(error) => Err(error),
                    }
                }
                newhaven_travel::Departure::Paid(request) => {
                    let mut slot = self.revision_sequencer.acquire(fence.character_id).await;
                    slot.commit_npc_travel(
                        self.root,
                        self.character,
                        self.holder,
                        fence,
                        *request,
                        &self.premium_coordinator,
                    )
                    .await
                }
            };
            let mut holds = self.states.newhaven_travel.holds.lock().ok()?;
            let held = holds.get_mut(&session)?;
            match result {
                Err(CharacterProgressionError::Unavailable(_)) => return None,
                refusal @ (Ok(Err(_)) | Err(_)) => {
                    held.slot
                        .fee_outcome(frozen.arrival.occurrence, FeeOutcome::Aborted)
                        .ok()?;
                    let cause = refusal
                        .ok()
                        .and_then(Result::err)
                        .unwrap_or(TravelRefusal::UnavailableRoute);
                    finish_ingress()?;
                    holds.remove(&session);
                    return Some(TravelOutcome::Refused(cause));
                }
                Ok(Ok(None)) => {
                    finish_ingress()?;
                    holds.remove(&session);
                    return Some(TravelOutcome::Completed);
                }
                Ok(Ok(Some(_))) => {
                    held.slot
                        .fee_outcome(frozen.arrival.occurrence, FeeOutcome::Committed)
                        .ok()?;
                    held.committed = true;
                }
            }
        }
        if placed.is_none() {
            let current = self
                .travel_recovery_fence(session, &budget, "travel_placement_fence")
                .await?;
            let mut runtime = self.runtime.lock().await;
            let mut states = self.states.spell_states.lock().await;
            let position = runtime.read_actor_position(actor).ok()?;
            let independently_current = TravelCapture {
                session: current.item_fence(),
                content: position.context(),
                position_revision: position.revision(),
            };
            let mut holds = self.states.newhaven_travel.holds.lock().ok()?;
            let held = holds.get_mut(&session)?;
            if held.slot.placement_decision(
                &independently_current,
                runtime.owner_fence().ok()?,
                !states.is_dead(actor),
                states.is_dead(actor),
            ) != TravelStep::PlacementPending
                || capture.session != current.item_fence()
                || states.has_pending_spell_commit(actor, session)
            {
                return None;
            }
            let destination = frozen.arrival.destination;
            let destination = crate::foundation::MovementLocalPosition {
                x: destination.x,
                y: destination.y,
                floor: destination.floor,
            };
            // NPC travel is a teleport too. Stage its existing cooldown map before physical
            // placement, and publish it once alongside that placement, never on reconciliation.
            let cooldowns = if destination != position.position() {
                use oteryn_gameplay_spell_rules::cast::{STAIRHOP_COOLDOWN_KEY, STAIRHOP_MICROS};
                let until = self.owner_now().checked_add(STAIRHOP_MICROS).ok()?;
                states.get(&runtime, actor, session).map(|state| {
                    let mut next = state.cooldowns.clone();
                    next.groups.insert(STAIRHOP_COOLDOWN_KEY.into(), until);
                    next
                })
            } else {
                None
            };
            let doors = std::collections::BTreeSet::new();
            let digest = runtime.content_pin().server_artifact_digest();
            let snapshot = runtime
                .place_admitted_respawn(actor, session, Some(destination), |cell| {
                    respawn_cell_admissible(
                        self.movement_cells().index(),
                        self.movement_cells().scope(),
                        self.world_id,
                        digest,
                        &doors,
                        cell,
                    ) && !self.bundle_map().is_some_and(|map| {
                        crate::content::bundle_spell_tiles::tile_pos(crate::content::LogicalCell {
                            x: cell.x,
                            y: cell.y,
                            z: i32::from(cell.floor),
                        })
                        .is_none_or(|tile| map.facts.doors().blocks(tile))
                    })
                })
                .ok()?;
            if let Some(cooldowns) = cooldowns
                && let Some(state) = states.get_mut(&runtime, actor, session)
            {
                state.cooldowns = cooldowns;
            }
            let mut record = self.placed_record(&runtime, snapshot.position());
            record.record.vitals = states
                .saved_vitals(&runtime, actor, session)
                .flatten()
                .and_then(|(health, mana)| {
                    crate::durability::character_last_position::LastVitals::new(health, mana)
                });
            held.slot
                .placement_recorded(frozen.arrival.occurrence, std::time::Instant::now())
                .ok()?;
            held.placed = Some(record);
            if let newhaven_travel::Departure::Quest(proof) = &held.route
                && let Some(map) = self.bundle_map()
                && let Some(tile) =
                    crate::content::bundle_spell_tiles::tile_pos(crate::content::LogicalCell {
                        x: destination.x,
                        y: destination.y,
                        z: i32::from(destination.floor),
                    })
            {
                // Crystal utils_definitions.hpp:66, CONST_ME_TELEPORT; emit only at first placement.
                for _ in 0..proof.magic {
                    let _ = map.facts.emit_movement_effect(tile, 11);
                }
            }
            if matches!(
                held.route,
                newhaven_travel::Departure::Tutorial(
                    crate::content::newhaven_travel::NewhavenRoute::Anna
                )
            ) && let Some(map) = self.bundle_map()
                && let Some(tile) =
                    crate::content::bundle_spell_tiles::tile_pos(crate::content::LogicalCell {
                        x: destination.x,
                        y: destination.y,
                        z: i32::from(destination.floor),
                    })
            {
                let _ = map.facts.emit_movement_effect(tile, 11);
            }
            placed = Some(record);
            self.states.chat.close_out_of_range(&runtime, session);
        }
        let mut current = self
            .travel_recovery_fence(session, &budget, "travel_consume_fence")
            .await?;
        if current.item_fence() != capture.session {
            return None;
        }
        let placed = placed?;
        let mut slot = self.revision_sequencer.acquire(current.character_id).await;
        use crate::durability::character_authority::CharacterAuthorityError;
        let cursor = budget
            .retry_command_guard(async || {
                npc_command::npc_read_attempt(
                    slot.cursor(self.root, self.character).await,
                    |error| match error {
                        CharacterAuthorityError::Unavailable(error) => Some(error),
                        _ => None,
                    },
                )
            })
            .await;
        current.expected_character_revision = match cursor {
            Ok(Ok(revision)) => revision,
            Ok(Err(_)) => {
                operator_event(
                    "event=session_durability_failed stage=travel_consume_cursor kind=authority",
                );
                return None;
            }
            Err(error) => {
                operator_event(&format!(
                    "event=session_durability_failed stage=travel_consume_cursor kind={}",
                    super::logout::durability_failure_kind(&error)
                ));
                return None;
            }
        };
        let consumed = self
            .root
            .consume_npc_pending_arrival_placed(
                self.character,
                self.holder,
                current,
                frozen.arrival.occurrence,
                placed,
            )
            .await;
        slot.observe_home_town();
        let consumed = match consumed {
            Ok(consumed) => consumed,
            Err(error) => {
                operator_event(&format!(
                    "event=session_durability_failed stage=travel_consume kind={}",
                    npc_command::travel_failure_kind(&error)
                ));
                return None;
            }
        };
        if consumed == crate::durability::npc_travel::ArrivalConsume::Consumed {
            self.track_respawned(session, actor, &placed, current);
        }
        drop(slot);
        {
            let mut holds = self.states.newhaven_travel.holds.lock().ok()?;
            let held = holds.get_mut(&session)?;
            held.slot
                .consume_outcome(frozen.arrival.occurrence, ConsumeReplay::Complete)
                .ok()?;
            finish_ingress()?;
            holds.remove(&session);
        }
        if postman_tour {
            self.refresh_quest_session(session, false).await;
        }
        Some(TravelOutcome::Completed)
    }
}
