//! Tutorial step interception around the existing owner movement path.
use super::actor_spell::ChannelSpellStates;
use super::*;

mod autowalk;
pub(super) mod drunk;
pub use autowalk::{AutoWalkRoute, AutoWalkTarget};
pub(super) mod monster_trap;
pub(super) mod special_movement;
pub(super) use special_movement::door_east_enterable;
pub(super) mod underwater_drown;

#[cfg(test)]
tokio::task_local! {
    pub(in crate::gameplay_transport) static FIELD_STEP_DOOR_WAIT: std::sync::Arc<tokio::sync::Notify>;
}

pub(super) struct PlayerBundleDoors<'a> {
    facts: &'a crate::map::facts::BundleFacts,
    level: Option<u32>,
}

impl crate::map::floor::CellBlocker for PlayerBundleDoors<'_> {
    fn blocks(&self, cell: crate::content::LogicalCell) -> bool {
        self.facts.doors_block_player(cell, self.level.unwrap_or(0))
    }

    fn admits_door_entry(&self, requirement: crate::map::door::DoorEntryRequirement) -> bool {
        matches!(requirement, crate::map::door::DoorEntryRequirement::Level(required)
            if self.level.is_some_and(|level| level >= required))
    }
}

pub(super) fn player_bundle_doors<'a>(
    facts: &'a crate::map::facts::BundleFacts,
    states: &ChannelSpellStates,
    runtime: &ChannelRuntimeV1,
    actor: ExactActorRef,
    session: GameSessionId,
) -> PlayerBundleDoors<'a> {
    PlayerBundleDoors {
        facts,
        level: states
            .get(runtime, actor, session)
            .map(|state| state.character_facts().level),
    }
}

fn snowbunny_progress_operation(
    snow_origin: bool,
    actor: [u8; 16],
    session: GameSessionId,
    now: u64,
) -> Option<[u8; 16]> {
    use sha2::Digest;
    snow_origin.then(|| {
        let digest = sha2::Sha256::new()
            .chain_update(actor)
            .chain_update(session.as_bytes())
            .chain_update(now.to_be_bytes())
            .finalize();
        let mut event = [0_u8; 16];
        event.copy_from_slice(&digest[..16]);
        event
    })
}

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(super) async fn ordinary_paced_step(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        direction: StepDirection,
        expected: Option<crate::foundation::MovementPositionSnapshot>,
        follow: Option<(ExactActorRef, crate::foundation::MovementPositionSnapshot)>,
    ) -> (StepOutcome, Option<Duration>) {
        if !self.resume_dawnport_departure(actor, session).await {
            #[cfg(test)]
            eprintln!("M25 movement preflight rejected at {}", line!());
            operator_event("event=step_rejected_dawnport");
            return (StepOutcome::rejected(), None);
        }
        let source_map_initialized = self.ensure_source_map_initialized().await;
        // DEATH-2 §4.2: a dead player takes no input until its respawn.
        if self.states.spell_states.lock().await.is_dead(actor) {
            #[cfg(test)]
            eprintln!("M25 movement preflight rejected at {}", line!());
            operator_event("event=step_rejected_dead");
            return (StepOutcome::rejected(), None);
        }
        use crate::movement::{CardinalStep, MovementError};
        // Drain the preceding spell turn and any pending boss publication
        // before preflight. The preflight may itself wait for a busy holder.
        loop {
            let Some(permit) = self.spell_lane_permit().await else {
                #[cfg(test)]
                eprintln!("M25 movement preflight rejected at {}", line!());
                operator_event("event=step_rejected_lane");
                return (StepOutcome::rejected(), None);
            };
            let publishing = self.source_boss_publishing(session);
            drop(permit);
            if !publishing {
                break;
            }
            if !self.wait_source_boss_publication(session).await {
                operator_event("event=step_rejected_source_boss_publication");
                return (StepOutcome::rejected(), None);
            }
        }
        if !source_map_initialized
            || super::loop_move::reconcile_cask_collision(self)
                .await
                .is_none()
        {
            #[cfg(test)]
            eprintln!("M25 movement preflight rejected at {}", line!());
            operator_event("event=step_rejected_source_map");
            return (StepOutcome::rejected(), None);
        }
        if !self.refresh_pvp_locks(actor, session).await {
            #[cfg(test)]
            eprintln!("M25 movement preflight rejected at {}", line!());
            operator_event("event=step_rejected_pvp_locks");
            return (StepOutcome::rejected(), None);
        }
        self.refresh_cyclopedia_speed(actor, session).await;
        let equipment = self.read_movement_equipment(actor, session).await;
        // Source-qualified blood callbacks also need this read without optional
        // field capability 30. This is only checkout routing; the locked owner
        // still proves the current runtime pin and exact scoped Ground custody.
        let needs_field_pass = self
            .active_generation
            .and_then(|active| active.native_gameplay())
            .is_some_and(|native| {
                self.bundle_map().is_none()
                    || self
                        .required_capabilities
                        .effective()
                        .binary_search(&30)
                        .is_ok()
                    || native.qualifies_soul_war_callbacks(native.source_digest())
            });
        use super::connection::AdmissionRefusal::{Rejected, Unavailable};
        let mut budget: Option<super::AdmissionRetryBudget<'_>> = None;
        let mut refusal = (!needs_field_pass).then_some(Rejected);
        let source_doors = self
            .rooms()
            .gate_source_world()
            .is_some_and(|room| room.source_world().is_some());
        let needs_objects = needs_field_pass || (!source_doors && self.bundle_map().is_none());
        let optional_pvp = self.observe_special_movement_policy(actor, session).await;
        let (permit, mut runtime, states, objects, field_pass) = loop {
            let Some(permit) = self.spell_lane_permit().await else {
                operator_event("event=step_rejected_lane");
                return (StepOutcome::rejected(), None);
            };
            // A boss reservation may have begun during detached preflight.
            if self.source_boss_publishing(session) {
                drop(permit);
                if let Some(retry) = &mut budget {
                    // Publication may need the holder to reconcile its receipt.
                    drop(retry.waiter.take());
                }
                if !self.wait_source_boss_publication(session).await {
                    operator_event("event=step_rejected_source_boss_publication");
                    return (StepOutcome::rejected(), None);
                }
                continue;
            }
            let Ok(runtime) = self.runtime.try_lock() else {
                drop(permit);
                drop(self.runtime.lock().await);
                continue;
            };
            let Ok(states) = self.states.spell_states.try_lock() else {
                drop((runtime, permit));
                drop(self.states.spell_states.lock().await);
                continue;
            };
            let objects = if needs_objects {
                match self.door.try_lock() {
                    Ok(objects) => Some(objects),
                    Err(_) => {
                        drop((states, runtime, permit));
                        #[cfg(test)]
                        let _ = FIELD_STEP_DOOR_WAIT.try_with(|waiting| waiting.notify_one());
                        // Wait for the preceding door owner without retaining
                        // any other guard or issuing a durability pass.
                        drop(self.door.lock().await);
                        continue;
                    }
                }
            } else {
                None
            };
            let pass = refusal.map_or_else(|| self.try_issue_field_step_pass(), Err);
            if refusal.is_some() || !matches!(pass, Err(Unavailable)) {
                break (permit, runtime, states, objects, pass);
            }
            drop((objects, states, runtime, permit));
            let retry =
                budget.get_or_insert_with(|| super::AdmissionRetryBudget::for_command(self.root));
            if !retry.retries_unavailable(Unavailable).await {
                refusal = Some(Unavailable);
            }
        };
        drop(budget);
        // A periodic condition turn may finish while this step waits for the
        // lane or Channel locks. Sample time only after acquiring its owners;
        // field entry must not predate the condition predecessor it observes.
        let now = self.owner_now().get();
        // Every refusal below returns the field holder observably, after the
        // Channel guards: a dropped pass returns it only after this task yields,
        // so the session's next non-blocking checkout would find it busy.
        if runtime.note_rotten_movement_time(now).is_err() {
            operator_event("event=step_rejected_movement kind=NotQualified");
            #[cfg(test)]
            eprintln!("M25 movement preflight rejected at {}", line!());
            drop((objects, states, runtime, permit));
            let _ = Self::return_unused_field_step_pass(field_pass).await;
            return (StepOutcome::rejected(), None);
        }
        // USE-AUTOWALK-1: a relocation (even away and back) invalidates the queued step.
        // Compare while holding the same owner lock as the movement commit.
        if follow.is_some_and(|(target, expected)| {
            states.is_dead(target)
                || (!runtime.contains_live_creature(target)
                    && !runtime
                        .visible_entities()
                        .players
                        .iter()
                        .any(|player| player.actor == target))
                || runtime.borrow_movement_position().read(target) != Ok(expected)
        }) || states.is_dead(actor)
            || expected.is_some_and(|expected| {
                runtime.borrow_movement_position().read(actor) != Ok(expected)
            })
        {
            #[cfg(test)]
            eprintln!("M25 movement preflight rejected at {}", line!());
            operator_event("event=step_rejected_stale_position");
            drop((objects, states, runtime, permit));
            let _ = Self::return_unused_field_step_pass(field_pass).await;
            return (StepOutcome::rejected(), None);
        }
        if states.has_pending_spell_commit(actor, session) {
            #[cfg(test)]
            eprintln!("M25 movement preflight rejected at {}", line!());
            operator_event("event=step_rejected_pending_spell");
            drop((objects, states, runtime, permit));
            let _ = Self::return_unused_field_step_pass(field_pass).await;
            return (StepOutcome::rejected(), None);
        }
        let cardinal = match direction {
            StepDirection::North => CardinalStep::North,
            StepDirection::East => CardinalStep::East,
            StepDirection::South => CardinalStep::South,
            StepDirection::West => CardinalStep::West,
            StepDirection::NorthEast => CardinalStep::NorthEast,
            StepDirection::SouthEast => CardinalStep::SouthEast,
            StepDirection::SouthWest => CardinalStep::SouthWest,
            StepDirection::NorthWest => CardinalStep::NorthWest,
        };
        // Resolve steering before any direction-dependent field/floor read. Pass
        // this same frozen `now` to the common movement owner after preflight.
        let cardinal = match if runtime.forced_player_step_current(actor, session) {
            Ok(cardinal)
        } else {
            states.drome_step_direction(&runtime, actor, session, now, cardinal)
        } {
            Ok(direction) => direction,
            Err(MovementError::Blocked) => {
                drop((objects, states, runtime, permit));
                let _ = Self::return_unused_field_step_pass(field_pass).await;
                return (
                    StepOutcome {
                        disposition: StepDisposition::Blocked,
                        moved_to: None,
                    },
                    None,
                );
            }
            Err(_) => {
                operator_event("event=step_rejected_drome");
                drop((objects, states, runtime, permit));
                let _ = Self::return_unused_field_step_pass(field_pass).await;
                return (StepOutcome::rejected(), None);
            }
        };
        let direction = match cardinal {
            CardinalStep::North => StepDirection::North,
            CardinalStep::East => StepDirection::East,
            CardinalStep::South => StepDirection::South,
            CardinalStep::West => StepDirection::West,
            CardinalStep::NorthEast => StepDirection::NorthEast,
            CardinalStep::SouthEast => StepDirection::SouthEast,
            CardinalStep::SouthWest => StepDirection::SouthWest,
            CardinalStep::NorthWest => StepDirection::NorthWest,
        };
        let (direction, hicks) = if runtime.forced_player_step_current(actor, session) {
            (direction, false)
        } else {
            drunk::admitted_direction(&mut runtime, &states, actor, session, direction, now)
        };
        let cardinal = match direction {
            StepDirection::North => CardinalStep::North,
            StepDirection::East => CardinalStep::East,
            StepDirection::South => CardinalStep::South,
            StepDirection::West => CardinalStep::West,
            StepDirection::NorthEast => CardinalStep::NorthEast,
            StepDirection::SouthEast => CardinalStep::SouthEast,
            StepDirection::SouthWest => CardinalStep::SouthWest,
            StepDirection::NorthWest => CardinalStep::NorthWest,
        };
        // Check live doors and the entrant's level per candidate cell, including
        // floor changes and teleport landings.
        let (none, bundle_doors, entry_doors);
        let blocking: &dyn crate::map::floor::CellBlocker = if source_doors {
            none = std::collections::BTreeSet::<crate::content::LogicalCell>::new();
            &none
        } else if let Some(map) = self.bundle_map() {
            bundle_doors = player_bundle_doors(&map.facts, &states, &runtime, actor, session);
            &bundle_doors
        } else if let Some(objects) = objects.as_deref() {
            entry_doors = objects.blocking_cells().clone();
            &entry_doors
        } else {
            operator_event("event=step_rejected_source_map");
            return (StepOutcome::rejected(), None);
        };
        let pvp_blocking = super::pvp_live::PvpBlocker {
            inner: blocking,
            cells: self.movement_cells(),
            blocked: super::pvp_live::pz_blocked(&states, actor, session, self.owner_now()),
        };
        let callback_portals = super::quest_callbacks::CallbackPortals {
            inner: &pvp_blocking,
            map: self.bundle_map(),
            callbacks: self.callback_content(),
        };
        let door_access = PlayerDoorAccess {
            inner: &callback_portals,
            level: states
                .get(&runtime, actor, session)
                .map(|state| state.character_facts().level),
            states: &self.states,
            session,
        };
        let blocking: &dyn crate::map::floor::CellBlocker = &door_access;
        let equipped_speed_delta = equipment
            .as_ref()
            .and_then(|read| read.current_delta(&runtime, &states, actor, session));
        // Environmental StepIn callbacks survive both a missing optional field
        // capability and loss of volatile MINT hints on owner reconstruction.
        // The reader and Item writer still prove actual scoped Ground custody.
        // Field ingress cannot qualify without its registered field-step room
        // (field_step_ingress.rs); such Worlds keep the ordinary STEP owner.
        let field_step_room = self.rooms().gate_field_step_ingress().is_some();
        let native_blood_listener = field_step_room
            && self
                .active_generation
                .and_then(|active| active.native_gameplay())
                .is_some_and(|native| {
                    super::soul_war_callbacks::qualifies_source(&runtime, native)
                });
        let origin = runtime.read_actor_position(actor).ok();
        // Crystal swimming.lua:26-30 sends a ghost back before applying the outfit.
        if let (Some(map), Some(origin)) = (self.bundle_map(), origin)
            && runtime
                .actor_staff_visibility(actor)
                .is_ok_and(|(ghost, _, _)| ghost)
            && crate::map::floor::prepare_bundle_step(
                &runtime,
                self.movement_cells(),
                actor,
                session,
                origin,
                cardinal,
                false,
                blocking,
            )
            .is_ok_and(|step| special_movement::swimming_at(map, step.destination()))
        {
            drop((states, runtime));
            let _ = Self::return_unused_field_step_pass(field_pass).await;
            return (
                StepOutcome {
                    disposition: StepDisposition::Blocked,
                    moved_to: None,
                },
                None,
            );
        }
        let snow_origin = self.bundle_map().is_some_and(|map| {
            origin.is_some_and(|at| special_movement::snow_at(map, at.position()))
        });
        #[cfg(test)]
        {
            use std::sync::atomic::Ordering::Relaxed;
            let commit_time = self.states.test_step_commit_time.swap(0, Relaxed);
            if commit_time != 0 {
                self.states.test_owner_time.store(commit_time, Relaxed);
            }
        }
        let ordinary_step = self.bundle_map().is_some()
            && !native_blood_listener
            && !(field_step_room
                && origin.is_some_and(|origin| {
                    states.cloak_blood_ingress_needed(
                        &runtime,
                        self.movement_cells(),
                        actor,
                        session,
                        origin,
                        cardinal,
                        blocking,
                    )
                }))
            && self
                .required_capabilities
                .effective()
                .binary_search(&30)
                .is_err();
        use super::actor_spell::field_step_ingress::FieldStepTurn;
        let mut turn = Some(FieldStepTurn {
            permit,
            runtime,
            states,
            objects,
        });
        let outcome = if ordinary_step {
            if Self::return_unused_field_step_pass(field_pass)
                .await
                .is_err()
            {
                operator_event("event=step_rejected_field_pass_return");
                return (StepOutcome::rejected(), None);
            }
            let Some(current) = turn.as_mut() else {
                unreachable!("ordinary step retains the physical turn");
            };
            current.states.step_with_non_player_field_contact(
                &mut current.runtime,
                self.movement_cells(),
                actor,
                session,
                now,
                cardinal,
                blocking,
                equipped_speed_delta,
                None,
                None,
                &|| self.owner_now().get(),
            )
        } else {
            self.step_with_field_ingress(
                &mut turn,
                field_pass,
                actor,
                session,
                now,
                cardinal,
                blocking,
                equipped_speed_delta,
                follow,
            )
            .await
        };
        let Some(FieldStepTurn {
            permit,
            mut runtime,
            mut states,
            objects,
        }) = turn
        else {
            return match outcome {
                Ok((snapshot, duration)) => {
                    // Receipt reconciliation may still be pending. Keep the
                    // physical STEP result if its previous turn cannot resume.
                    let runtime = self.runtime.lock().await;
                    (
                        StepOutcome {
                            disposition: StepDisposition::Moved,
                            moved_to: self.wire_observation(&runtime, snapshot.position()),
                        },
                        Some(duration),
                    )
                }
                Err(error) => movement_failure(error),
            };
        };
        drop(objects);
        if hicks
            && matches!(
                &outcome,
                Ok(_)
                    | Err(MovementError::Blocked
                        | MovementError::Cell(
                            crate::content::static_cell_engine::StaticCellEngineError::Absent,
                        ))
            )
        {
            drunk::speech(self, &runtime, actor, session, origin);
        }
        #[cfg(test)]
        if let Err(error) = &outcome {
            eprintln!("M25 movement commit error={error:?}");
        }
        match outcome {
            Ok((snapshot, duration)) => {
                self.states.quest_callbacks.retire_koshei_visit(
                    &runtime,
                    actor,
                    session,
                    Some(snapshot.position()),
                );
                // Crystal hazard_primal.lua:23-55: actual accepted STEP consumes
                // the exact physical pod, with HP owned by this same player turn.
                super::primal_pods::step(
                    self,
                    &mut runtime,
                    &mut states,
                    actor,
                    session,
                    now / 1000,
                );
                // PAR-M10: underwater ground drowns on entry and stops on exit, in the same
                // owner turn as the committed step.
                if let Some(map) = self.bundle_map() {
                    states.stage_special_movement_step(
                        &runtime,
                        map,
                        actor,
                        session,
                        now,
                        origin.map(|origin| origin.position()),
                        snapshot.position(),
                        optional_pvp,
                    );
                    states.stage_underwater_step(
                        &runtime,
                        actor,
                        session,
                        now,
                        origin.is_some_and(|origin| {
                            underwater_drown::underwater(map, origin.position())
                        }),
                        underwater_drown::underwater(map, snapshot.position()),
                    );
                }
                let spite_staged = super::spite_step::stage(
                    self,
                    &mut runtime,
                    &mut states,
                    actor,
                    session,
                    snapshot,
                )
                .is_ok();
                drop(states);
                drop(runtime);
                if !spite_staged || !self.resolve_spite_steps(&permit).await {
                    let runtime = self.runtime.lock().await;
                    return (
                        StepOutcome {
                            disposition: StepDisposition::Moved,
                            moved_to: self.wire_observation(&runtime, snapshot.position()),
                        },
                        Some(duration),
                    );
                }
                let _ = self.resolve_cloak_blood_steps(&permit).await;
                self.resolve_rotten_movement_callbacks(&permit).await;
                super::soul_war_world::committed_step(self, actor, session, origin, snapshot, now)
                    .await;
                super::primal_callbacks::step_in(self, &permit, actor, session, snapshot, now)
                    .await;
                super::rotten_blood_callbacks::step_in(
                    self, &permit, actor, session, snapshot, now,
                )
                .await;
                super::echo_warden::step_in(self, actor, session, now / 1000).await;
                if let Some(event) = snowbunny_progress_operation(
                    snow_origin,
                    actor.placement_identity(),
                    session,
                    now,
                ) && !self.add_snowbunny_progress(&permit, session, event).await
                {
                    super::operator_event("snowbunny_step_transaction_rolled_back");
                }
                if let Some(origin) = origin {
                    self.close_departed_door(
                        &permit,
                        actor,
                        session,
                        origin.position(),
                        snapshot.revision(),
                    )
                    .await;
                }
                let snapshot = match origin {
                    Some(origin) => {
                        let snapshot = self
                            .citizen_step(actor, session, direction, origin, snapshot)
                            .await;
                        let snapshot = self
                            .soulpit_lobby_step(&permit, actor, session, snapshot)
                            .await;
                        let snapshot = self
                            .step_quest_callback(&permit, actor, session, origin, snapshot)
                            .await;
                        let snapshot = self
                            .step_grizzly_boss(&permit, actor, session, origin, snapshot)
                            .await;
                        self.dawnport_trial_step(actor, session, snapshot).await;
                        self.cake_errand_step(&permit, actor, session, snapshot)
                            .await;
                        snapshot
                    }
                    None => snapshot,
                };
                self.cyclopedia_step(actor, session, snapshot).await;
                self.refresh_cyclopedia_speed(actor, session).await;
                let runtime = self.runtime.lock().await;
                // NPC-TALK-2: a customer who stepped out of talk range ends its conversation now.
                self.states.chat.close_out_of_range(&runtime, session);
                let outcome = StepOutcome {
                    disposition: StepDisposition::Moved,
                    moved_to: self.wire_observation(&runtime, snapshot.position()),
                };
                (outcome, Some(duration))
            }
            Err(error) => movement_failure(error),
        }
    }
}

fn movement_failure(error: crate::movement::MovementError) -> (StepOutcome, Option<Duration>) {
    use crate::movement::MovementError;
    match error {
        MovementError::Blocked
        | MovementError::Cell(crate::content::static_cell_engine::StaticCellEngineError::Absent) => {
            (
                StepOutcome {
                    disposition: StepDisposition::Blocked,
                    moved_to: None,
                },
                None,
            )
        }
        error => {
            // Only the closed variant name is operator evidence; payloads can
            // contain actor/cell facts and must never enter this event.
            operator_event(match error {
                MovementError::Actor(_) => "event=step_rejected_movement kind=Actor",
                MovementError::SnapshotMismatch => {
                    "event=step_rejected_movement kind=SnapshotMismatch"
                }
                MovementError::ContextMismatch => {
                    "event=step_rejected_movement kind=ContextMismatch"
                }
                MovementError::ScopeMismatch => "event=step_rejected_movement kind=ScopeMismatch",
                MovementError::CoordinateOverflow => {
                    "event=step_rejected_movement kind=CoordinateOverflow"
                }
                MovementError::Cell(_) => "event=step_rejected_movement kind=Cell",
                MovementError::Blocked => "event=step_rejected_movement kind=Blocked",
                MovementError::CapacityExceeded => {
                    "event=step_rejected_movement kind=CapacityExceeded"
                }
                MovementError::NotQualified => "event=step_rejected_movement kind=NotQualified",
            });
            (StepOutcome::rejected(), None)
        }
    }
}

#[cfg(test)]
mod snowbunny_operation_tests {
    use super::*;

    #[test]
    fn snowbunny_stages_at_most_one_progress_operation_per_action() -> Result<(), &'static str> {
        let mut bytes = [0; 16];
        bytes[6] = 0x70;
        bytes[8] = 0x80;
        let session = GameSessionId::decode(&bytes).map_err(|_| "session")?;
        assert!(snowbunny_progress_operation(false, [3; 16], session, 1).is_none());
        let first = snowbunny_progress_operation(true, [3; 16], session, 1)
            .ok_or("snow action operation")?;
        assert_eq!(
            snowbunny_progress_operation(true, [3; 16], session, 1),
            Some(first),
            "one action is represented by one idempotent database operation"
        );
        Ok(())
    }
}

#[cfg(test)]
#[test]
fn nbroute_step_rejections_have_closed_schema_operator_evidence() -> Result<(), &'static str> {
    let source = include_str!("paced_movement.rs");
    let (body, _) = source
        .split_once("\n#[cfg(test)]\nmod snowbunny_operation_tests")
        .ok_or("production body")?;
    for branch in [
        "dawnport",
        "source_map",
        "dead",
        "lane",
        "source_boss_publication",
        "pvp_locks",
        "stale_position",
        "pending_spell",
        "drome",
        "field_pass_return",
        "movement",
    ] {
        assert!(
            body.contains(&format!("event=step_rejected_{branch}")),
            "{branch}"
        );
    }
    assert!(include_str!("field_step_ingress.rs").contains("event=step_rejected_holder_busy"));
    // The source-owned Rotten movement-time check adds one closed refusal.
    assert_eq!(
        body.matches("runtime.note_rotten_movement_time(now).is_err()")
            .count(),
        1
    );
    // The second lane acquisition adds a rejection, and an absent door
    // owner uses the existing source_map event. Detached refusals use the
    // common closed movement mapping. Boss publication can refuse before or
    // after the detached preflight, with its closed event at each boundary.
    // The snow-bunny rollback is transaction diagnostics and accompanies no
    // rejected StepOutcome.
    assert_eq!(
        body.matches("operator_event(\"event=step_rejected_source_boss_publication\")")
            .count(),
        2
    );
    assert_eq!(body.matches("StepOutcome::rejected()").count(), 15);
    assert_eq!(
        body.matches("operator_event(").count()
            - body
                .matches("operator_event(\"snowbunny_step_transaction_rolled_back\")")
                .count(),
        15
    );
    Ok(())
}

pub(super) struct PlayerDoorAccess<'a> {
    pub(super) inner: &'a dyn crate::map::floor::CellBlocker,
    pub(super) level: Option<u32>,
    pub(super) states: &'a channel_states::ChannelSessionStates,
    pub(super) session: GameSessionId,
}

impl crate::map::floor::CellBlocker for PlayerDoorAccess<'_> {
    fn blocks(&self, cell: crate::content::LogicalCell) -> bool {
        self.states.quest_callbacks.source_boss_blocks_entry(cell) || self.inner.blocks(cell)
    }

    fn admits_door_entry(&self, requirement: crate::map::door::DoorEntryRequirement) -> bool {
        self.states
            .admits_door_requirement(self.session, self.level, requirement)
    }

    fn owns_native_transition(&self, cell: crate::content::LogicalCell) -> bool {
        self.inner.owns_native_transition(cell)
    }

    fn suppresses_native_teleport(&self, cell: crate::content::LogicalCell) -> bool {
        self.inner.suppresses_native_teleport(cell)
    }
}

impl channel_states::ChannelSessionStates {
    pub(super) fn door_storage_met(&self, session: GameSessionId, action: u16) -> bool {
        self.quest_sessions.lock().ok().is_some_and(|sessions| {
            sessions
                .get(&session)
                .and_then(|quest| quest.copy.as_ref())
                .is_some_and(|copy| copy.meets_door_storage(action))
        })
    }

    pub(super) fn admits_door_requirement(
        &self,
        session: GameSessionId,
        level: Option<u32>,
        requirement: crate::map::door::DoorEntryRequirement,
    ) -> bool {
        use crate::map::door::DoorEntryRequirement;
        match requirement {
            DoorEntryRequirement::MissingAction => false,
            DoorEntryRequirement::Level(required) => level.is_some_and(|level| level >= required),
            DoorEntryRequirement::Storage(action) => self.door_storage_met(session, action),
        }
    }
}
