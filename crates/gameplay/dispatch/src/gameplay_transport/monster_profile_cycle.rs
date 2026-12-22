//! Channel composition: current Item/Map reads, one native think and synchronous summons.
use super::{ComposedFreshAdmission, actor_spell::ChannelSpellStates, attack::ChannelAttackStates};
use crate::ai_think::summon_plan::summon_path::NativeMonsterThinkRead;
use crate::content::{QualifiedNativeEntryRoom, native_gameplay::NativeGameplayState};
use crate::foundation::ChannelRuntimeV1;
use crate::movement::monster_map::CurrentMonsterMap;
use oteryn_simulation_determinism::GameplayDecisionRoot;
use std::sync::Arc;

mod bloodjaw_targeting;
pub(super) mod native_callbacks;
pub(super) mod physical_spell;
pub(in crate::gameplay_transport) mod retained;
pub(in crate::gameplay_transport) mod rotten_area;
pub(super) mod rotten_waves;
pub(super) mod source_heals;
mod source_items;

pub(super) fn publish_native_facing(
    runtime: &mut ChannelRuntimeV1,
    table: &crate::ai_think::CreatureAiTable,
    actor: crate::foundation::ExactActorRef,
) {
    let Some(state) = table.state(actor) else {
        return;
    };
    if !state.profile().is_native() {
        return;
    }
    let Ok(expected) = runtime.read_actor_position(actor) else {
        return;
    };
    let facing = match state.attack_facing() {
        crate::movement::CardinalStep::North => crate::foundation::MovementFacing::North,
        crate::movement::CardinalStep::East => crate::foundation::MovementFacing::East,
        crate::movement::CardinalStep::South => crate::foundation::MovementFacing::South,
        crate::movement::CardinalStep::West => crate::foundation::MovementFacing::West,
        crate::movement::CardinalStep::NorthEast | crate::movement::CardinalStep::NorthWest => {
            crate::foundation::MovementFacing::North
        }
        crate::movement::CardinalStep::SouthEast | crate::movement::CardinalStep::SouthWest => {
            crate::foundation::MovementFacing::South
        }
    };
    if expected.facing() == Some(facing) {
        return;
    }
    // Publish the source AI turn through the same pose owner as ordinary turns.
    // This neither moves the actor nor changes its last translation revision.
    let _ = runtime
        .borrow_movement_position()
        .commit_turn(expected, facing);
}

// Source overlays admit only callbacks bound to the exact live creature and
// current native content; Soul War's overlay additionally requires an Instance.
fn accepts_source_overlay(
    runtime: &ChannelRuntimeV1,
    native: &NativeGameplayState,
    actor: crate::foundation::ExactActorRef,
    ability: &crate::content::ProjectV2DefinitionRef,
) -> bool {
    if native.source_digest() != runtime.content_pin().server_artifact_digest() {
        return false;
    }
    let Ok(key) = runtime.current_live_creature_identity(actor) else {
        return false;
    };
    let mut records = native
        .creature_profiles()
        .records
        .iter()
        .filter(|record| record.profile.target.key.as_bytes() == key);
    let Some(record) = records.next() else {
        return false;
    };
    records.next().is_none()
        && (native
            .omrafir_source_attacks(&record.profile.target)
            .is_some_and(|source| source.accepts_ability(ability))
            || (matches!(
                runtime.binding().runtime_scope(),
                crate::foundation::RuntimeScopeRefV1::Instance { .. }
            ) && native
                .soul_war_source_attacks(&record.profile.target)
                .is_some_and(|source| source.accepts_ability(ability))))
}

#[cfg(test)]
tokio::task_local! {
    static NATIVE_PROFILE_TEST_SEED: [u8; 32];
}

#[cfg(test)]
pub(super) fn native_ai_seed_for_test(seed: [u8; 32]) -> [u8; 32] {
    NATIVE_PROFILE_TEST_SEED
        .try_with(|seed| *seed)
        .unwrap_or(seed)
}

#[cfg(test)]
pub(super) async fn with_native_ai_seed<T>(
    seed: [u8; 32],
    turn: impl std::future::Future<Output = T>,
) -> T {
    NATIVE_PROFILE_TEST_SEED.scope(seed, turn).await
}

#[cfg(test)]
pub(super) async fn with_main_native_ai_seed<T>(turn: impl std::future::Future<Output = T>) -> T {
    // Replay the native think sequence from main 294cc0a4.
    const SEED: [u8; 32] = [
        0x24, 0x71, 0x97, 0xb3, 0x23, 0x78, 0xb6, 0x60, 0xc0, 0x91, 0xe3, 0x4f, 0x45, 0x56, 0x0d,
        0x9d, 0xfa, 0x46, 0xa5, 0x46, 0x73, 0x01, 0x18, 0xe8, 0x6a, 0xe7, 0xb9, 0xca, 0x43, 0x3b,
        0x73, 0x75,
    ];
    with_native_ai_seed(SEED, turn).await
}

#[cfg(test)]
pub(super) fn native_owner_turn(
    room: &QualifiedNativeEntryRoom,
    phase: &'static str,
    class: &'static str,
) {
    use crate::content::bosses::activity_template::PinnedActivitySourceRoom;
    if matches!(
        room.pinned_activity_source_room(),
        Some(PinnedActivitySourceRoom::Primal | PinnedActivitySourceRoom::Bakragore)
    ) {
        let line = oteryn_error_codes::Line::new(
            oteryn_error_codes::Level::Info,
            "gameplay_transport",
            "native_owner_turn",
        )
        .field("phase", oteryn_error_codes::FieldValue::Token(phase))
        .field("class", oteryn_error_codes::FieldValue::Token(class));
        oteryn_error_codes::emit("oteryn-game-server", &line);
    }
}

type ProfileSqlResult = (
    Option<u64>,
    Vec<crate::ai_think::profile_schedule::ProfileAbilityProposal>,
    Vec<crate::foundation::ExactActorRef>,
    ProfileProgress,
);

pub(super) enum ProfileProgress {
    Deferred,
    MonsterPushCommitted,
    Complete,
}

pub(super) const PROFILES_PER_PASS: usize = 32;

// Holds a profile pass right after its real holder checkout so a test can queue
// a foreground admission behind it.
#[cfg(test)]
tokio::task_local! {
    pub(super) static PROFILE_CHECKOUT_BARRIER:
        Arc<(tokio::sync::Notify, tokio::sync::Notify)>;
}

pub(super) fn native_think_root(native: &NativeGameplayState) -> GameplayDecisionRoot {
    let seed = native.source_digest();
    #[cfg(test)]
    let seed = native_ai_seed_for_test(seed);
    GameplayDecisionRoot::from_bytes(seed)
}

pub(super) enum ProfileTurnStop {
    MonsterPushCommitted,
    Unavailable,
    Retry(super::HolderBusy),
    FreshCheckoutBusy(super::HolderBusy),
    GhuloshBeam(Option<Box<crate::durability::SemanticPassReturn<Option<ProfileSqlResult>>>>),
}

impl std::fmt::Debug for ProfileTurnStop {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(match self {
            Self::MonsterPushCommitted => "MonsterPushCommitted",
            Self::Unavailable => "Unavailable",
            Self::Retry(_) => "Retry",
            Self::FreshCheckoutBusy(_) => "FreshCheckoutBusy",
            Self::GhuloshBeam(_) => "GhuloshBeam",
        })
    }
}

impl From<()> for ProfileTurnStop {
    fn from((): ()) -> Self {
        Self::Unavailable
    }
}

impl ComposedFreshAdmission<'_, '_, '_> {
    #[allow(clippy::too_many_arguments)]
    pub(super) async fn drive_monster_profiles(
        &self,
        runtime: &mut ChannelRuntimeV1,
        states: &mut ChannelSpellStates,
        attack: &mut ChannelAttackStates,
        room: &QualifiedNativeEntryRoom,
        native: &NativeGameplayState,
        permit: &crate::durability::spell_owner_commit::SpellLanePermit,
        revisions: &crate::ability::RevisionSet,
        candidates: &[crate::ai_think::targeting::TargetCandidate],
        now: u64,
        native_health_names: &super::source_names::NativeHealthNamesData,
    ) -> Result<(Option<u64>, Vec<crate::foundation::ExactActorRef>, bool), ProfileTurnStop> {
        use crate::durability::spell_item_transaction::{
            assert_spell_item_scope_in_transaction, begin_spell_owner_transaction,
        };
        #[cfg(test)]
        native_owner_turn(room, "profile_start", "entered");
        let mut lap = super::serving::StepLap::new("profile");
        let execution_now = now;
        runtime.drive_protected_boss(now).map_err(|_| ())?;
        let native_pending = states.native_profile_pass.pending();
        let primal_pending = states.primal_callbacks.normal_pending();
        let _ = states
            .native_profile_pass
            .next_due(runtime)
            .inspect_err(|_| {
                #[cfg(test)]
                native_owner_turn(room, "profile_start", "pending_due_refused");
            })?;
        let now = native_pending.as_ref().map_or_else(
            || {
                primal_pending
                    .as_ref()
                    .map_or(now, |pending| pending.batch().observed_at_us())
            },
            |pending| pending.batch().observed_at_us(),
        );
        if now > execution_now {
            #[cfg(test)]
            native_owner_turn(room, "profile_time", "future_original");
            return Err(ProfileTurnStop::Unavailable);
        }
        if primal_pending
            .as_ref()
            .is_some_and(|pending| !pending.source_ready() || !pending.batch().current_for(runtime))
        {
            #[cfg(test)]
            native_owner_turn(room, "profile_start", "primal_pending_refused");
            return Err(ProfileTurnStop::Unavailable);
        }
        runtime
            .note_rotten_movement_time(execution_now)
            .inspect_err(|_| {
                #[cfg(test)]
                native_owner_turn(room, "profile_time", "movement_monotonic");
            })
            .map_err(|_| ())?;
        lap.mark("can_resume");
        let resume_profile = self
            .source_profile_pass_can_resume(runtime, states, native, execution_now)
            .inspect(|_resume| {
                #[cfg(test)]
                native_owner_turn(
                    room,
                    "profile_source",
                    if *_resume { "resume" } else { "fresh" },
                );
            })
            .inspect_err(|_| {
                #[cfg(test)]
                native_owner_turn(room, "profile_source", "resume_refused");
            })?;
        lap.mark("next_source_work");
        let has_due_source = super::source_death::next_source_work(runtime, states, native)
            .inspect(|_work| {
                #[cfg(test)]
                native_owner_turn(
                    room,
                    "profile_source",
                    if _work.is_some() {
                        "work_present"
                    } else {
                        "work_absent"
                    },
                );
            })
            .inspect_err(|_| {
                #[cfg(test)]
                native_owner_turn(room, "profile_source", "work_refused");
            })?
            .is_some_and(|(_, due)| due <= execution_now);
        if native_pending.is_none()
            && self
                .source_death_can_begin_without_timer_read(runtime, states, execution_now)
                .inspect(|_selected| {
                    #[cfg(test)]
                    native_owner_turn(
                        room,
                        "profile_source",
                        if *_selected {
                            "death_selected"
                        } else {
                            "death_absent"
                        },
                    );
                })
                .inspect_err(|_| {
                    #[cfg(test)]
                    native_owner_turn(room, "profile_source", "death_selection_refused");
                })?
        {
            return if self
                .prepare_source_death_head(runtime, states, attack, room, native, execution_now)
                .inspect(|_prepared| {
                    #[cfg(test)]
                    native_owner_turn(
                        room,
                        "profile_source",
                        if *_prepared {
                            "death_prepared"
                        } else {
                            "death_retained"
                        },
                    );
                })
                .inspect_err(|_| {
                    #[cfg(test)]
                    native_owner_turn(room, "profile_source", "death_prepare_refused");
                })? {
                Ok((Some(execution_now), Vec::new(), false))
            } else {
                // The outer native loop drops its guards before executing the
                // exact retained copied action, including all physical SQL.
                Err(ProfileTurnStop::Unavailable)
            };
        }
        if resume_profile
            && let Some(pending) = native_pending.as_ref()
            && physical_spell::is_detached_ghulosh_beam(runtime, states, native, pending)?
        {
            return Err(ProfileTurnStop::GhuloshBeam(None));
        }
        // The coalesced monster scheduler must not retake the returned holder
        // ahead of a waiting foreground owner (notably logout during world boot).
        // Leave part of the command window for the foreground owner to recover
        // a holder retired while the background profile transaction was blocked.
        let deadline = tokio::time::Instant::now() + super::COMMAND_HOLDER_WINDOW / 2;
        lap.mark("checkout");
        use super::CheckoutOutcome;
        let pass = match self
            .root
            .checkout_background_semantic_pass_by(deadline)
            .checkout_outcome()
        {
            CheckoutOutcome::Acquired(pass) => pass,
            CheckoutOutcome::Busy(busy) => {
                #[cfg(test)]
                native_owner_turn(room, "profile_checkout", "refused");
                if !has_due_source
                    && !states.primal_callbacks.has_native_due(execution_now)
                    && !states.soul_war_callbacks.has_native_due(execution_now)
                    && !states.native_callbacks.has_native_due(execution_now)
                    && !states.rotten_blood_callbacks.has_native_due(execution_now)
                    && native_pending.is_none()
                    && primal_pending.is_none()
                    && !runtime.has_pending_source_creature_deaths()
                    && !runtime.rotten_movement_pending()
                    && !states.spite_steps.creatures.is_pending()
                    && !states.rotten_area.pending()
                    && states.source_death_action.is_none()
                {
                    return Err(ProfileTurnStop::FreshCheckoutBusy(busy));
                }
                return Err(ProfileTurnStop::Retry(busy));
            }
            CheckoutOutcome::Failed(error) => {
                crate::gameplay_transport::report_checkout_failure(&error);
                #[cfg(test)]
                native_owner_turn(room, "profile_checkout", "refused");
                return Err(ProfileTurnStop::Unavailable);
            }
        };
        #[cfg(test)]
        native_owner_turn(room, "profile_checkout", "acquired");
        lap.mark("pass");
        #[cfg(test)]
        if let Ok(barrier) = PROFILE_CHECKOUT_BARRIER.try_with(Arc::clone) {
            barrier.0.notify_one();
            barrier.1.notified().await;
        }
        let (next_due, proposals, native_actors, progress) = {
            let mut context = (
                self,
                &mut *runtime,
                &mut *states,
                attack,
                room,
                native,
                permit,
                revisions,
                candidates,
                primal_pending.as_ref(),
                native_pending.as_ref(),
                native_health_names,
            );
            let returning = pass.run_before_pool_return(&mut context, move |holder, deadline, context| {
            Box::pin(async move {
                let (owner, runtime, states, attack, room, native, permit, revisions, candidates, primal_pending, native_pending, native_health_names) =
                    context;
                let mut pass_lap = super::serving::StepLap::new("pass");
                pass_lap.mark("source");
                let mut tx = begin_spell_owner_transaction(holder, deadline).await.inspect_err(|_| {
                    #[cfg(test)]
                    native_owner_turn(room, "profile_transaction", "begin_refused");
                })?;
                let binding = runtime.binding();
                let scope = binding.runtime_scope();
                let authority = assert_spell_item_scope_in_transaction(
                    &mut tx,
                    permit,
                    owner.root,
                    owner.character,
                    owner.holder,
                    scope,
                    binding.scope_generation().get(),
                )
                .await
                .inspect_err(|_| {
                    #[cfg(test)]
                    native_owner_turn(room, "profile_transaction", "scope_refused");
                })
                .map_err(|_| crate::durability::DurabilityError::Unavailable)?;
                // Deferred source tasks precede fresh movement/thinks. Read the
                // same current party basis only when their retained older casts
                // can need it, then release this read transaction after one task.
                let source_parties = if has_due_source || runtime.has_pending_source_creature_deaths()
                    || native_pending.is_some() || states.spite_steps.creatures.is_pending() {
                    let required = native.creature_profiles().records.iter().any(|record| {
                        matches!(&record.profile.data, crate::content::ProjectV2AuthoringProfileData::Creature(creature)
                            if creature.details.as_ref().is_some_and(|details| details.reference_level_overrides.iter()
                                .any(|area| area.party_mode == crate::content::ProjectV2ReferenceLevelPartyMode::LowestMember)))
                    });
                    physical_spell::read_reference_parties(&mut tx, &authority, owner.root, runtime, states, required).await
                } else { Default::default() };
                let source_instance = matches!(scope, crate::foundation::RuntimeScopeRefV1::Instance { .. })
                    && room.source_world().is_some();
                let wave_boss_present = source_instance && rotten_waves::has_boss(runtime);
                let wave_enabled = source_instance
                    && states.rotten_waves.observe_source_attempt(runtime);
                let wave_taints = if wave_enabled && wave_boss_present {
                    let sessions = runtime.positioned_actor_census()
                        .inspect_err(|_| {
                            #[cfg(test)]
                            native_owner_turn(room, "profile_transaction", "census_refused");
                        })
                        .map_err(|_| crate::durability::DurabilityError::Unavailable)?
                        .into_iter().filter_map(|(_, _, session)| session).collect::<Vec<_>>();
                    crate::durability::quest_state::rotten_blood::room_taints::read_in_transaction(
                        &mut tx, &authority, owner.holder, &sessions, native.source_digest(),
                    ).await.inspect_err(|_| {
                        #[cfg(test)]
                        native_owner_turn(room, "profile_transaction", "taints_refused");
                    }).map_err(|_| crate::durability::DurabilityError::Unavailable)?
                } else { Vec::new() };
                let objects = owner.door.try_lock()
                    .map_err(|_| crate::durability::DurabilityError::Unavailable)?;
                let mut map =
                    CurrentMonsterMap::new(&mut tx, &authority, runtime, room, &objects, native);
                map.bind_monster_push_holder(owner.holder);
                map.bind_source_ground_steps(Arc::clone(&states.spite_steps.creatures), owner.reset_epoch)
                    .inspect_err(|_| {
                        #[cfg(test)]
                        native_owner_turn(room, "profile_transaction", "ground_bind_refused");
                    })
                    .map_err(|_| crate::durability::DurabilityError::Unavailable)?;
                // An older real timer also precedes the first movement of a
                // fresh turn. No invented Think reservation is needed to drain it.
                if !resume_profile && (has_due_source || runtime.has_pending_source_creature_deaths()
                    || native_pending.is_some() || states.spite_steps.creatures.is_pending()) {
                    let complete = owner.drive_one_source_creature_death(runtime, states, attack,
                        room, native, &mut map, &source_parties, execution_now, native_health_names).await
                        .inspect_err(|_| {
                            #[cfg(test)]
                            native_owner_turn(room, "profile_source", "work_drive_refused");
                        })
                        .map_err(super::source_death::KillDrainError::into_durability)?;
                    if !complete || !map.validate_transaction(runtime).await {
                        #[cfg(test)]
                        native_owner_turn(room, "profile_source", if complete { "work_map_refused" } else { "work_unfinished" });
                        return Err(crate::durability::DurabilityError::Unavailable);
                    }
                    drop(map);
                    tx.rollback().await.inspect_err(|_| {
                        #[cfg(test)]
                        native_owner_turn(room, "profile_transaction", "work_rollback_refused");
                    }).map_err(|_|crate::durability::DurabilityError::Unavailable)?;
                    // Immediate continuation names actual remaining source/AI
                    // work; it does not replace a source timer deadline.
                    #[cfg(test)]
                    native_owner_turn(room, "profile_source", "work_completed");
                    return Ok(Some((Some(now), Vec::new(), Vec::new(), ProfileProgress::Deferred)));
                }
                if states.spite_steps.creatures.is_pending() {
                    #[cfg(test)]
                    native_owner_turn(room, "profile_guard", "spite_pending");
                    return Err(crate::durability::DurabilityError::Unavailable);
                }
                // A raw STEP must not hide an older selected timer. Check it
                // only after the due-only branch, immediately before Think.
                // Later movement still waits behind this retained original pass.
                if runtime.pending_rotten_movement(1)
                    .inspect_err(|_| {
                        #[cfg(test)]
                        native_owner_turn(room, "profile_guard", "movement_read_refused");
                    })
                    .map_err(|_|crate::durability::DurabilityError::Unavailable)?
                    .first().is_some_and(|event| native_pending.is_none() || event.observed_us() <= now) {
                    #[cfg(test)]
                    native_owner_turn(room, "profile_guard", "movement_before_think");
                    return Err(crate::durability::DurabilityError::Unavailable);
                }
                let root = native_think_root(native);
                let bloodjaw_players = if wave_enabled {
                    bloodjaw_targeting::current_players(runtime, states)
                } else { None };
                let table = &mut states.monster_melee.creature_ai;
                let empty = std::collections::BTreeSet::new();
                let doors = if matches!(
                    room.movement_cells().index(),
                    crate::content::native_cell_lookup::NativeMovementCollisionIndex::Bundle(_)
                ) {
                    &empty
                } else {
                    objects.collision_cells()
                };
                let player_waiting = attack.players_waiting(now);
                if native_pending.is_none() && primal_pending.is_none() {
                // Carried creature requests precede player chase and fresh thinks.
                table
                    .drive_current_movement_through(
                        runtime,
                        room.movement_cells(),
                        doors,
                        *native,
                        &root,
                        candidates,
                        now,
                        execution_now,
                        &mut attack.path_budget,
                        player_waiting,
                        &mut map,
                    )
                    .await.map_err(super::spell_item_durability_error)?;
                if map.ground_push_written() {
                    drop(map);
                    commit_prepared_monster_push(tx, &owner.states.loop_ground).await?;
                    return Ok(Some((None, Vec::new(), Vec::new(), ProfileProgress::MonsterPushCommitted)));
                }
                if states.spite_steps.creatures.is_pending() {
                    #[cfg(test)]
                    native_owner_turn(room, "profile_guard", "spite_after_movement");
                    return Err(crate::durability::DurabilityError::Unavailable);
                }
                attack.drain_chase_searches(
                    runtime,
                    room,
                    oteryn_simulation_determinism::SemanticTimeMicros::from_micros(now),
                    &|at| super::attack::chase_path_tile(room.movement_cells(), doors, at),
                );
                let player_waiting_now = attack.players_waiting(now);
                if runtime.rotten_movement_pending() {
                    #[cfg(test)]
                    native_owner_turn(room, "profile_guard", "movement_pending");
                    return Err(crate::durability::DurabilityError::Unavailable);
                }
                if player_waiting && !player_waiting_now {
                    table
                        .drive_current_movement_through(
                            runtime,
                            room.movement_cells(),
                            doors,
                            *native,
                            &root,
                            candidates,
                            now,
                            execution_now,
                            &mut attack.path_budget,
                            false,
                            &mut map,
                        )
                        .await.map_err(super::spell_item_durability_error)?;
                    if map.ground_push_written() {
                        drop(map);
                        commit_prepared_monster_push(tx, &owner.states.loop_ground).await?;
                        return Ok(Some((None, Vec::new(), Vec::new(), ProfileProgress::MonsterPushCommitted)));
                    }
                    if states.spite_steps.creatures.is_pending() {
                        #[cfg(test)]
                        native_owner_turn(room, "profile_guard", "spite_after_chase");
                        return Err(crate::durability::DurabilityError::Unavailable);
                    }
                }
                }
                let player_waiting_now = attack.players_waiting(now);
                // Crystal game.cpp:7051-7053 runs source onThink before onAttacking.
                // Reserve the existing bounded occurrences, release the table borrow,
                // then re-read physical type/HP before their native schedules run.
                let pending = match native_pending.as_ref() {
                    Some(pending) => {
                        #[cfg(test)]
                        native_owner_turn(room, "native_reservation", "retained");
                        Arc::clone(pending)
                    },
                    None => {
                        let batch = match primal_pending.as_ref() {
                            Some(pending) => {
                                #[cfg(test)]
                                native_owner_turn(room, "native_reservation", "retained");
                                pending.shared_batch()
                            },
                            None => {
                                #[cfg(test)]
                                native_owner_turn(room, "native_reservation", "begin");
                                Arc::new(table.reserve_current_thinks_up_to(runtime, now, PROFILES_PER_PASS)
                                    .inspect(|_batch| {
                                        #[cfg(test)]
                                        native_owner_turn(room, "native_reservation", if _batch.occurrences().is_empty() { "empty" } else { "nonempty" });
                                    })
                                    .ok_or(crate::durability::DurabilityError::Unavailable)
                                    .inspect_err(|_| {
                                        #[cfg(test)]
                                        native_owner_turn(room, "native_reservation", "refused");
                                    })?)
                            },
                        };
                        // Retain the SAME bounded reservation before the first
                        // source/Map await; AI reports will append synchronously.
                        states.native_profile_pass.prepare(batch)
                            .inspect_err(|_| {
                                #[cfg(test)]
                                native_owner_turn(room, "native_reservation", "retain_refused");
                            })
                            .map_err(|_|crate::durability::DurabilityError::Unavailable)?
                    }
                };
                map.link_source_ground_steps_to_pass(&pending)
                    .inspect_err(|_| {
                        #[cfg(test)]
                        native_owner_turn(room, "native_reservation", "link_refused");
                    })
                    .map_err(|_| crate::durability::DurabilityError::Unavailable)?;
                let batch = pending.batch();
                if !pending.source_known() {
                if let Some(claim) = super::rotten_blood_callbacks::prepare_bak_first_think(
                    runtime, states, room, native, batch.occurrences(), now,
                ).inspect(|_claim| {
                    #[cfg(test)]
                    native_owner_turn(room, "bak_prepare", if _claim.is_some() { "claim" } else { "none" });
                }).inspect_err(|_| {
                    #[cfg(test)]
                    native_owner_turn(room, "bak_prepare", "refused");
                }).map_err(|()|crate::durability::DurabilityError::Unavailable)? {
                    // Decide the source GLOBAL phase in this exact first-think
                    // transaction. Commit it BEFORE any HP/AI source consumer;
                    // the retained original occurrence resumes after publication.
                    if !map.validate_transaction(runtime).await {
                        return Err(crate::durability::DurabilityError::Unavailable);
                    }
                    drop(map);
                    crate::durability::quest_state::rotten_flame::capture_bak_first_think_in_transaction(
                        &mut tx, owner.holder, &claim,
                    ).await?;
                    tx.commit().await.map_err(|_|crate::durability::DurabilityError::Unavailable)?;
                    return Ok(Some((Some(0), Vec::new(), Vec::new(), ProfileProgress::Deferred)));
                }
                let published_soul_war_world = owner.active_generation
                    .and_then(|active|active.qualify_published_world_context(room,runtime.content_pin()));
                if rotten_area::drive(owner, runtime, states, room, native, batch,
                    published_soul_war_world.as_ref(), now)
                    .map_err(|()|crate::durability::DurabilityError::Unavailable)? {
                    // The native occurrence remains reserved until the original
                    // cohort finishes. Close the Item transaction before the
                    // detached scoped read outside runtime/state guards.
                    drop(map);
                    drop(tx);
                    return Ok(Some((Some(0),Vec::new(),Vec::new(), ProfileProgress::Deferred)));
                }
                super::soul_war_callbacks::refresh_taints(owner.root,runtime,states,room,native,&mut map,execution_now,published_soul_war_world.as_ref())
                    .await.map_err(|()|crate::durability::DurabilityError::Unavailable)?;
                super::soul_war_callbacks::drive(
                    runtime, states, attack, room, native, &mut map, batch.occurrences(), now, execution_now, &owner.states.server_messages,
                ).await.map_err(|()| crate::durability::DurabilityError::Unavailable)?;
                if let Some(cleanup) = states.soul_war_callbacks.pending_megalomania_flood() {
                    // This pass keeps its existing read-only contract. Flood owns
                    // a separate commit and resumes the same reserved Think after ACK.
                    drop(map);
                    tx.rollback().await?;
                    let mut tx = begin_spell_owner_transaction(holder, deadline).await?;
                    let authority = assert_spell_item_scope_in_transaction(
                        &mut tx, permit, owner.root, owner.character, owner.holder,
                        scope, binding.scope_generation().get(),
                    ).await.map_err(|_| crate::durability::DurabilityError::Unavailable)?;
                    cleanup.execute_in_transaction(&mut tx, &authority, runtime).await
                        .inspect_err(|_error| {
                            #[cfg(test)]
                            eprintln!("SRX3_MEGALOMANIA_FLOOD_PREPARE_REFUSED: {_error:?}");
                        })
                        .map_err(|_| crate::durability::DurabilityError::Unavailable)?;
                    crate::durability::spell_item_transaction::commit_creature_item_owner_transaction(tx, deadline).await
                        .inspect_err(|_error| {
                            #[cfg(test)]
                            eprintln!("SRX3_MEGALOMANIA_FLOOD_COMMIT_REFUSED: {_error:?}");
                        })?;
                    owner.states.loop_ground.invalidate();
                    #[cfg(test)]
                    if std::mem::take(&mut states.soul_war_callbacks.interrupt_flood_ack) {
                        return Err(crate::durability::DurabilityError::Unavailable);
                    }
                    states.soul_war_callbacks.acknowledge_megalomania_flood()
                        .map_err(|_| crate::durability::DurabilityError::Unavailable)?;
                    return Ok(Some((Some(now), Vec::new(), Vec::new(), ProfileProgress::Deferred)));
                }
                let primal_due = if room.pinned_activity_source_room() == Some(crate::content::bosses::activity_template::PinnedActivitySourceRoom::Primal)
                    && matches!(runtime.binding().runtime_scope(),crate::foundation::RuntimeScopeRefV1::Instance{..}) {
                    if primal_pending.is_none() {
                        states.primal_callbacks.prepare_normal_shared(pending.shared_batch())
                            .map_err(|_|crate::durability::DurabilityError::Unavailable)?;
                        drop(map); drop(tx);
                        return Ok(Some((Some(0),Vec::new(),Vec::new(), ProfileProgress::Deferred)));
                    }
                    states.primal_callbacks.next_retained_due_us()
                } else { None };
                let rotten_due = if matches!(room.pinned_activity_source_room(),
                    Some(crate::content::bosses::activity_template::PinnedActivitySourceRoom::Murcion
                        | crate::content::bosses::activity_template::PinnedActivitySourceRoom::Ichgahal
                        | crate::content::bosses::activity_template::PinnedActivitySourceRoom::Vemiath
                        | crate::content::bosses::activity_template::PinnedActivitySourceRoom::Chagorz
                        | crate::content::bosses::activity_template::PinnedActivitySourceRoom::Bakragore)) {
                    super::rotten_blood_callbacks::refresh_taints(owner.root, runtime, states, &mut map)
                        .await.map_err(|()| crate::durability::DurabilityError::Unavailable)?;
                    super::rotten_blood_callbacks::drive(runtime, states, attack, &owner.states.server_messages, room, native, &mut map,
                        batch.occurrences(), now).await
                        .map_err(|()| crate::durability::DurabilityError::Unavailable)?
                } else {
                    states.rotten_blood_callbacks = Default::default();
                    None
                };

                if let Some(active)=owner.active_generation {
                    let callbacks=states.native_callbacks.clone();
                    callbacks.think(active,runtime,room,native,&mut map,
                        &mut states.monster_melee.creature_ai,batch.occurrences(),now).await
                        .map_err(|()|crate::durability::DurabilityError::Unavailable)?;
                }
                pending.finish_source(primal_due, rotten_due);
                }
                pass_lap.mark("think");
                let table = &mut states.monster_melee.creature_ai;
                if !pending.ai_known() { for occurrence in batch.occurrences() {
                    if runtime.contains_live_creature(occurrence.actor) {
                        table.refresh_current_native_creature(runtime, native, occurrence.actor)
                            .map_err(|_| crate::durability::DurabilityError::Unavailable)?;
                    }
                } }
                if wave_enabled { rotten_waves::warm(runtime, &mut map).await; }
                let mut reader = NativeMonsterThinkRead::new(
                    map,
                    native,
                    &mut attack.path_budget,
                    now,
                    player_waiting_now,
                );
                // Native spell proposals carry the source closure's actual formula revision.
                let formula_revisions = native
                    .creature_profiles()
                    .records
                    .iter()
                    .filter_map(|record| record.attack_definitions.as_ref())
                    .flat_map(|definitions| &definitions.profiles)
                    .filter(|profile| {
                        matches!(
                            profile.data,
                            crate::content::ProjectV2AuthoringProfileData::Formula(_)
                        )
                    })
                    .map(|profile| profile.target.revision.as_str())
                    .collect::<std::collections::BTreeSet<_>>();
                let formula_revision = if formula_revisions.len() == 1 {
                    formula_revisions
                        .iter()
                        .next()
                        .copied()
                        .unwrap_or(revisions.formula())
                } else {
                    revisions.formula()
                };
                let schedule_revisions = crate::ability::RevisionSet::new(
                    revisions.ruleset(),
                    revisions.content(),
                    revisions.world_policy(),
                    formula_revision,
                    revisions.simulation(),
                )
                .map_err(|_| crate::durability::DurabilityError::Unavailable)?;
                let source_attack_abilities = native
                    .creature_profiles()
                    .records
                    .iter()
                    .filter_map(|record| record.attack_definitions.as_ref())
                    .flat_map(|definitions| &definitions.profiles)
                    .filter(|profile| {
                        matches!(
                            profile.data,
                            crate::content::ProjectV2AuthoringProfileData::Ability(_)
                        )
                    })
                    .map(|profile| &profile.target)
                    .collect::<std::collections::BTreeSet<_>>();
                let summons = &mut states.monster_summons;
                let waves = &mut states.rotten_waves;
                if !pending.ai_known() { table
                    .run_reserved_current_thinks_borrowed(
                        runtime,
                        batch,
                        &root,
                        &schedule_revisions,
                        candidates,
                        &mut reader,
                        |runtime, table, actor, report, reader| {
                            publish_native_facing(runtime, table, actor);
                            if let Some(voice) = report.voice_index.and_then(|index| {
                                table.state(actor)?.profile().behavior().voices.as_ref()?.entries.get(index)
                            }) {
                                owner.states.chat.publish_monster_speech(runtime, actor, voice);
                            }
                            let selected = report.proposals.iter().filter(|proposal| {
                                source_attack_abilities.contains(&proposal.ability)
                                    || accepts_source_overlay(runtime,native,actor,&proposal.ability)
                            }).cloned().collect::<Vec<_>>();
                            if let Some(primal) = primal_pending.as_ref() {
                                primal.record_report(actor,selected.iter().cloned());
                            }
                            pending.record_report(runtime,room,native,actor,selected);
                            summons
                                .consume_report(runtime, table, native, actor, report, reader, now);
                            if wave_enabled && !report.over_budget && bloodjaw_targeting::retarget(runtime, table,
                                actor, bloodjaw_players.as_deref(), now).is_err() {
                                oteryn_error_codes::emit("oteryn-game-server", &oteryn_error_codes::Line::new(oteryn_error_codes::Level::Warn, "gameplay_transport", "bloodjaw_target_refused").field("current_owner", oteryn_error_codes::FieldValue::Token("true")));
                            }
                            if wave_enabled && waves.consume(runtime, table, native, actor, report,
                                reader.map.view(), room, &wave_taints, now).is_err() {
                                oteryn_error_codes::emit("oteryn-game-server", &oteryn_error_codes::Line::new(oteryn_error_codes::Level::Warn, "gameplay_transport", "rotten_wave_refused").field("current_owner", oteryn_error_codes::FieldValue::Token("true")));
                            }
                        },
                    )
                    .await; }
                if !batch.current_for(runtime) {
                    return Err(crate::durability::DurabilityError::Unavailable);
                }
                pending.finish_ai().map_err(|_|crate::durability::DurabilityError::Unavailable)?;
                let (proposals,native_actors)=if let Some(primal)=primal_pending.as_ref() {
                    primal.finish_ai();
                    primal.results().map_err(|_|crate::durability::DurabilityError::Unavailable)?
                } else {
                    pending.results().map_err(|_|crate::durability::DurabilityError::Unavailable)?
                };
                pass_lap.mark("movement");
                let next_step = match pending.movement() {
                    Some(due) => due,
                    None => { let due = table
                    .drive_current_movement_through(
                        runtime,
                        room.movement_cells(),
                        doors,
                        *native,
                        &root,
                        candidates,
                        now,
                        execution_now,
                        reader.budget,
                        player_waiting_now,
                        &mut reader.map,
                    )
                    .await.map_err(super::spell_item_durability_error)?;
                    if reader.map.ground_push_written() {
                        drop(reader);
                        commit_prepared_monster_push(tx, &owner.states.loop_ground).await?;
                        return Ok(Some((None, Vec::new(), Vec::new(), ProfileProgress::MonsterPushCommitted)));
                    }
                    if states.spite_steps.creatures.is_pending() {
                        return Err(crate::durability::DurabilityError::Unavailable);
                    }
                    pending.finish_movement(due);
                    due }
                };
                if !reader.map.validate_transaction(runtime).await {
                    return Err(crate::durability::DurabilityError::Unavailable);
                }
                // Keep the Item scope lock until every synchronous consumer ends.
                let mut map = reader.map;
                let next_due = table.earliest_due().into_iter().chain(next_step).min();
                if !pending.heals_known() {
                    source_heals::execute(runtime, &mut states.native_self_heals, &mut states.native_self_heal_content, native, &proposals);
                    pending.finish_heals();
                }
                pass_lap.mark("tile_heals");
                let tile_heal_due = source_heals::execute_tile_ticks(
                    runtime, &mut states.native_self_heals, native, room, &mut map, now,
                ).await;
                pass_lap.mark("fields");
                if !pending.fields_known() {
                let herald_parties = if runtime.activity_herald_is_alive() {
                    let (tx, authority) = map.scope_transaction();
                    Some(crate::durability::world_party::read_world_party_views_for_death_in_transaction(
                        tx, owner.root, authority, runtime,
                    ).await.map_err(|_| crate::durability::DurabilityError::Unavailable)?)
                } else { None };
                let tick = owner.tick_creature_fields(
                    &mut map, runtime, states, attack, native, now, native_health_names,
                ).await;
                if let Some(views) = herald_parties {
                    runtime.freeze_herald_periodic_parties(views);
                }
                tick?;
                owner.queue_herald_periodic_kill(runtime, states, attack)
                    .map_err(|_| crate::durability::DurabilityError::Unavailable)?;
                pending.finish_fields();
                }
                if !map.validate_transaction(runtime).await {
                    return Err(crate::durability::DurabilityError::Unavailable);
                }
                drop(map);
                pass_lap.mark("casts");
                let needs_reference_parties = native.creature_profiles().records.iter().any(|record| {
                    matches!(&record.profile.data, crate::content::ProjectV2AuthoringProfileData::Creature(creature)
                        if creature.details.as_ref().is_some_and(|details| details.reference_level_overrides.iter()
                            .any(|area| area.party_mode == crate::content::ProjectV2ReferenceLevelPartyMode::LowestMember)))
                });
                let parties = physical_spell::read_reference_parties(
                    &mut tx, &authority, owner.root, runtime, states, needs_reference_parties,
                )
                .await;
                let mut map =
                    CurrentMonsterMap::new(&mut tx, &authority, runtime, room, &objects, native);
                map.bind_source_ground_steps(Arc::clone(&states.spite_steps.creatures), owner.reset_epoch)
                    .map_err(|_| crate::durability::DurabilityError::Unavailable)?;
                map.link_source_ground_steps_to_pass(&pending)
                    .map_err(|_| crate::durability::DurabilityError::Unavailable)?;
                // Current combat facts are scoped to this physical execution,
                // including a retry after the source callback was already ACKed.
                let published_soul_war_world = owner.active_generation
                    .and_then(|active| active.qualify_published_world_context(room, runtime.content_pin()));
                super::soul_war_callbacks::refresh_taints(owner.root, runtime, states, room, native,
                    &mut map, execution_now, published_soul_war_world.as_ref()).await
                    .map_err(|_| crate::durability::DurabilityError::Unavailable)?;
                // Preserve the native scheduler's proposal order across ordinary
                // attacks and source callbacks. Delayed work also runs on idle turns.
                while !pending.items_ready() {
                    if physical_spell::is_detached_ghulosh_beam(runtime, states, native, &pending)
                        .map_err(|()| crate::durability::DurabilityError::Unavailable)?
                    {
                        // Drop queues the rollback. The outer owner releases its
                        // runtime guards and lane before SQLx flushes it and pings.
                        drop(map);
                        drop(tx);
                        return Ok(None);
                    }
                    if !retained::resume_one_due(owner,runtime,states,attack,room,native,
                        &mut map,&parties,now,execution_now,native_health_names)
                        .await.map_err(|()| crate::durability::DurabilityError::Unavailable)? {
                        return Err(crate::durability::DurabilityError::Unavailable);
                    }
                }

                drop(map);
                let next_due = next_due.into_iter()
                    .chain(tile_heal_due)
                    .chain(pending.source_due())
                    .chain(states.rotten_blood_callbacks.next_due_time())
                    .chain(states.native_callbacks.next_due_time())
                    .chain(states.soul_war_callbacks.next_native_due())
                    .chain(states.soul_war_callbacks.next_splinter_due(runtime, native)
                        .map_err(|_| crate::durability::DurabilityError::Unavailable)?)
                    .chain(states.monster_spells.next_windup_due_time().map(|due| due.get()))
                    .chain(states.monster_chains.as_ref().and_then(|owner| owner.next_due_time()).map(|due| due.get()))
                    .min();
                tx.rollback().await.map_err(|_| crate::durability::DurabilityError::Unavailable)?;
                Ok(Some((next_due, proposals, native_actors, ProfileProgress::Complete)))
            })
        })
        .await;
            if matches!(returning.result(), Ok(None)) {
                return Err(ProfileTurnStop::GhuloshBeam(Some(Box::new(returning))));
            }
            let result = returning.finish().await.inspect_err(|_| {
                #[cfg(test)]
                native_owner_turn(room, "profile_transaction", "pass_refused");
            });
            match super::CheckoutResult::classify(result).checkout_outcome() {
                CheckoutOutcome::Acquired(Some(turn)) => turn,
                CheckoutOutcome::Busy(busy) => return Err(ProfileTurnStop::Retry(busy)),
                CheckoutOutcome::Acquired(None) => return Err(ProfileTurnStop::Unavailable),
                CheckoutOutcome::Failed(error) => {
                    crate::gameplay_transport::report_checkout_failure(&error);
                    return Err(ProfileTurnStop::Unavailable);
                }
            }
        };
        // A due-only turn can finish while an older cancelled pass already owns
        // its Item suffix. Do not acknowledge that suffix with empty results.
        match progress {
            ProfileProgress::MonsterPushCommitted => {
                return Err(ProfileTurnStop::MonsterPushCommitted);
            }
            ProfileProgress::Deferred => return Ok((next_due, native_actors, false)),
            ProfileProgress::Complete => {}
        }
        if states.rotten_blood_callbacks.critical_scope_pending() {
            return Err(ProfileTurnStop::Unavailable);
        }
        let Some(pending) = states
            .native_profile_pass
            .pending()
            .filter(|pending| pending.items_ready())
        else {
            return Ok((next_due, native_actors, false));
        };
        // End the movement transaction and semantic pass before the existing durable Item
        // owner opens its own fenced write transaction for the same source occurrence.
        let results = source_items::execute(self, runtime, room, native, permit, &proposals)
            .await
            .map_err(super::spell_item_durability_error);
        let results = match super::CheckoutResult::classify(results).checkout_outcome() {
            CheckoutOutcome::Acquired(results) => results,
            CheckoutOutcome::Busy(busy) => return Err(ProfileTurnStop::Retry(busy)),
            CheckoutOutcome::Failed(error) => {
                crate::gameplay_transport::report_checkout_failure(&error);
                return Err(ProfileTurnStop::Unavailable);
            }
        };
        for (_, result) in results {
            if let Err(error) = result
                && let Some(busy) =
                    super::checkout_outcome(&super::spell_item_durability_error(error))
            {
                return Err(ProfileTurnStop::Retry(busy));
            }
        }
        if !pending.batch().current_for(runtime) {
            return Err(ProfileTurnStop::Unavailable);
        }
        if let Some(pending) = primal_pending.as_ref() {
            states.primal_callbacks.complete_normal(pending)?;
        }
        states.native_profile_pass.complete(&pending)?;
        Ok((next_due, native_actors, true))
    }
}

// The movement timer remains reserved until a fresh profile-cycle transaction
// observes the committed Ground receipt. A failed commit cannot publish a step.
async fn commit_prepared_monster_push(
    tx: sqlx::Transaction<'_, sqlx::Postgres>,
    ground: &super::loop_move::LoopGroundCache,
) -> Result<(), crate::durability::DurabilityError> {
    let _ground_change = super::loop_move::GroundChange(Some(ground));
    tx.commit()
        .await
        .map_err(crate::durability::DurabilityError::from)
}
