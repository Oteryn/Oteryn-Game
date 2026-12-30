//! The parts of a native profile turn that need no database: the facing, the source overlays, the
//! think root and the targets, waves and defences of the source monsters.
use crate::content::QualifiedNativeEntryRoom;
use crate::content::native_gameplay::NativeGameplayState;
use crate::durability::CheckoutOutcome;
use crate::foundation::{ChannelRuntimeV1, ExactActorRef};
use crate::gameplay_transport::host::{MonsterHost, MonsterOwner};
use oteryn_gameplay_dispatch_core::gameplay_transport::actor_spell::ChannelSpellStates;
use oteryn_gameplay_dispatch_core::gameplay_transport::attack::ChannelAttackStates;
use oteryn_simulation_determinism::GameplayDecisionRoot;
#[cfg(any(test, feature = "test-support"))]
use std::sync::Arc;

pub mod bloodjaw_targeting;
pub mod memory_turn;
pub mod native_callbacks;
pub mod physical_spell;
pub mod retained;
pub mod rotten_area;
pub mod rotten_waves;
pub mod source_heals;
pub mod source_items;
pub mod turn;

pub fn publish_native_facing(
    runtime: &mut ChannelRuntimeV1,
    table: &crate::ai_think::CreatureAiTable,
    actor: ExactActorRef,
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
pub fn accepts_source_overlay(
    runtime: &ChannelRuntimeV1,
    native: &NativeGameplayState,
    actor: ExactActorRef,
    ability: &crate::content::ProjectV2DefinitionRef,
) -> bool {
    if native.source_digest() != runtime.content_pin().server_artifact_digest() {
        return false;
    }
    let Ok(key) = runtime.current_live_creature_identity(actor) else {
        return false;
    };
    let Ok(key) = std::str::from_utf8(key) else {
        return false;
    };
    let mut records = native.creature_records(key);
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

#[cfg(any(test, feature = "test-support"))]
tokio::task_local! {
    static NATIVE_PROFILE_TEST_SEED: [u8; 32];
}

#[cfg(any(test, feature = "test-support"))]
pub fn native_ai_seed_for_test(seed: [u8; 32]) -> [u8; 32] {
    NATIVE_PROFILE_TEST_SEED
        .try_with(|seed| *seed)
        .unwrap_or(seed)
}

#[cfg(any(test, feature = "test-support"))]
pub async fn with_native_ai_seed<T>(
    seed: [u8; 32],
    turn: impl std::future::Future<Output = T>,
) -> T {
    NATIVE_PROFILE_TEST_SEED.scope(seed, turn).await
}

#[cfg(any(test, feature = "test-support"))]
pub async fn with_main_native_ai_seed<T>(turn: impl std::future::Future<Output = T>) -> T {
    // Replay the native think sequence from main 294cc0a4.
    const SEED: [u8; 32] = [
        0x24, 0x71, 0x97, 0xb3, 0x23, 0x78, 0xb6, 0x60, 0xc0, 0x91, 0xe3, 0x4f, 0x45, 0x56, 0x0d,
        0x9d, 0xfa, 0x46, 0xa5, 0x46, 0x73, 0x01, 0x18, 0xe8, 0x6a, 0xe7, 0xb9, 0xca, 0x43, 0x3b,
        0x73, 0x75,
    ];
    with_native_ai_seed(SEED, turn).await
}

#[cfg(any(test, feature = "test-support"))]
pub fn native_owner_turn(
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

pub fn native_think_root(native: &NativeGameplayState) -> GameplayDecisionRoot {
    let seed = native.source_digest();
    #[cfg(any(test, feature = "test-support"))]
    let seed = native_ai_seed_for_test(seed);
    GameplayDecisionRoot::from_bytes(seed)
}

pub type ProfileSqlResult = (
    Option<u64>,
    Vec<crate::ai_think::profile_schedule::ProfileAbilityProposal>,
    Vec<crate::foundation::ExactActorRef>,
    ProfileProgress,
);

pub enum ProfileProgress {
    Deferred,
    MonsterPushCommitted,
    /// A memory turn asks for this push to be written after its guards are released.
    MonsterPushPlanned(Box<crate::movement::monster_map::PlannedMonsterPush>),
    Complete,
}

pub const PROFILES_PER_PASS: usize = 32;

// Holds a profile pass right after its real holder checkout so a test can queue
// a foreground admission behind it.
#[cfg(any(test, feature = "test-support"))]
tokio::task_local! {
    pub static PROFILE_CHECKOUT_BARRIER:
        Arc<(tokio::sync::Notify, tokio::sync::Notify)>;
}

pub enum ProfileTurnStop {
    MonsterPushCommitted,
    MonsterPushPlanned(Box<crate::movement::monster_map::PlannedMonsterPush>),
    Unavailable,
    Retry(crate::durability::HolderBusy),
    FreshCheckoutBusy(crate::durability::HolderBusy),
    GhuloshBeam(Option<Box<crate::durability::SemanticPassReturn<Option<ProfileSqlResult>>>>),
}

impl std::fmt::Debug for ProfileTurnStop {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(match self {
            Self::MonsterPushCommitted => "MonsterPushCommitted",
            Self::MonsterPushPlanned(_) => "MonsterPushPlanned",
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

// The movement timer remains reserved until a fresh profile-cycle transaction
// observes the committed Ground receipt. A failed commit cannot publish a step.
pub async fn commit_prepared_monster_push(
    tx: sqlx::Transaction<'_, sqlx::Postgres>,
    ground: &oteryn_gameplay_dispatch_core::gameplay_transport::loop_move::LoopGroundCache,
) -> Result<(), crate::durability::DurabilityError> {
    let _ground_change =
        oteryn_gameplay_dispatch_core::gameplay_transport::loop_move::GroundChange(Some(ground));
    tx.commit()
        .await
        .map_err(crate::durability::DurabilityError::from)
}

impl<H: MonsterHost> MonsterOwner<'_, '_, '_, '_, H> {
    #[allow(clippy::too_many_arguments)]
    pub async fn drive_monster_profiles(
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
        native_health_names: &oteryn_gameplay_dispatch_core::gameplay_transport::source_names::NativeHealthNamesData,
    ) -> Result<(Option<u64>, Vec<crate::foundation::ExactActorRef>, bool), ProfileTurnStop> {
        #[cfg(any(test, feature = "test-support"))]
        native_owner_turn(room, "profile_start", "entered");
        let execution_now = now;
        states.source_death_stop = Some("profile_start");
        runtime.drive_protected_boss(now).map_err(|_| ())?;
        let native_pending = states.native_profile_pass.pending();
        let primal_pending = states.primal_callbacks.normal_pending();
        let _ = states
            .native_profile_pass
            .next_due(runtime)
            .inspect_err(|_| {
                #[cfg(any(test, feature = "test-support"))]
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
        states.source_death_stop = Some("profile_time");
        if now > execution_now {
            #[cfg(any(test, feature = "test-support"))]
            native_owner_turn(room, "profile_time", "future_original");
            return Err(ProfileTurnStop::Unavailable);
        }
        states.source_death_stop = Some("primal_pending");
        if primal_pending
            .as_ref()
            .is_some_and(|pending| !pending.source_ready() || !pending.batch().current_for(runtime))
        {
            #[cfg(any(test, feature = "test-support"))]
            native_owner_turn(room, "profile_start", "primal_pending_refused");
            return Err(ProfileTurnStop::Unavailable);
        }
        states.source_death_stop = Some("movement_time");
        runtime
            .note_rotten_movement_time(execution_now)
            .inspect_err(|_| {
                #[cfg(any(test, feature = "test-support"))]
                native_owner_turn(room, "profile_time", "movement_monotonic");
            })
            .map_err(|_| ())?;
        states.source_death_stop = Some("profile_resume");
        let resume_profile = self
            .source_profile_pass_can_resume(runtime, states, native, execution_now)
            .inspect(|_resume| {
                #[cfg(any(test, feature = "test-support"))]
                native_owner_turn(
                    room,
                    "profile_source",
                    if *_resume { "resume" } else { "fresh" },
                );
            })
            .inspect_err(|_| {
                #[cfg(any(test, feature = "test-support"))]
                native_owner_turn(room, "profile_source", "resume_refused");
            })?;
        states.source_death_stop = Some("source_work");
        let has_due_source = self
            .host
            .next_source_work_due(runtime, states, native)
            .inspect(|_work| {
                #[cfg(any(test, feature = "test-support"))]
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
                #[cfg(any(test, feature = "test-support"))]
                native_owner_turn(room, "profile_source", "work_refused");
            })?
            .is_some_and(|due| due <= execution_now);
        states.source_death_stop = Some("death_selection");
        if native_pending.is_none()
            && self
                .host
                .source_death_can_begin_without_timer_read(runtime, states, execution_now)
                .inspect(|_selected| {
                    #[cfg(any(test, feature = "test-support"))]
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
                    #[cfg(any(test, feature = "test-support"))]
                    native_owner_turn(room, "profile_source", "death_selection_refused");
                })?
        {
            return if self
                .host
                .prepare_source_death_head(runtime, states, attack, room, native, execution_now)
                .inspect(|_prepared| {
                    #[cfg(any(test, feature = "test-support"))]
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
                    #[cfg(any(test, feature = "test-support"))]
                    native_owner_turn(room, "profile_source", "death_prepare_refused");
                })? {
                Ok((Some(execution_now), Vec::new(), false))
            } else {
                // The outer native loop drops its guards before executing the
                // exact retained copied action, including all physical SQL.
                Err(ProfileTurnStop::Unavailable)
            };
        }
        states.source_death_stop = Some(if native_pending.is_some() {
            "profile_pending"
        } else {
            "earlier_work"
        });
        if resume_profile
            && let Some(pending) = native_pending.as_ref()
            && crate::gameplay_transport::monster_profile_cycle::physical_spell::is_detached_ghulosh_beam(runtime, states, native, pending)?
        {
            return Err(ProfileTurnStop::GhuloshBeam(None));
        }
        // Checked against this exact owner: a copy read for another one is no fact here.
        let facts = states
            .native_profile_pass
            .turn_facts()
            .filter(|facts| facts.matches(runtime) && !facts.database_required())
            .filter(|_| !runtime.activity_herald_is_alive());
        let memory_turn = facts.is_some();
        // Read before the turn takes the guards; a refused checkout asks for these.
        let retry_reserved = has_due_source
            || states.primal_callbacks.has_native_due(execution_now)
            || states.soul_war_callbacks.has_native_due(execution_now)
            || states.native_callbacks.has_native_due(execution_now)
            || states.rotten_blood_callbacks.has_native_due(execution_now)
            || native_pending.is_some()
            || primal_pending.is_some()
            || runtime.has_pending_source_creature_deaths()
            || runtime.rotten_movement_pending()
            || states.spite_steps.creatures.is_pending()
            || states.rotten_area.pending()
            || states.source_death_action.is_some();
        let mut turn = crate::gameplay_transport::monster_profile_cycle::turn::ProfileTurn {
            owner: self,
            runtime: &mut *runtime,
            states: &mut *states,
            attack,
            room,
            native,
            permit,
            revisions,
            candidates,
            primal_pending: primal_pending.as_ref(),
            native_pending: native_pending.as_ref(),
            native_health_names,
            now,
            execution_now,
            has_due_source,
            resume_profile,
        };
        let outcome = if facts.is_some() {
            match Box::pin(crate::gameplay_transport::monster_profile_cycle::turn::run(
                &mut turn, None, facts,
            ))
            .await
            {
                Ok(Some(outcome)) => outcome,
                Ok(None) => return Err(ProfileTurnStop::GhuloshBeam(None)),
                Err(_) => return Err(ProfileTurnStop::Unavailable),
            }
        } else {
            // The coalesced monster scheduler must not retake the returned holder
            // ahead of a waiting foreground owner (notably logout during world boot).
            // Leave part of the command window for the foreground owner to recover
            // a holder retired while the background profile transaction was blocked.
            let deadline = tokio::time::Instant::now()
                + oteryn_gameplay_dispatch_core::gameplay_transport::COMMAND_HOLDER_WINDOW / 2;
            let pass = match self
                .root
                .checkout_background_semantic_pass_by(deadline)
                .checkout_outcome()
            {
                CheckoutOutcome::Acquired(pass) => pass,
                CheckoutOutcome::Busy(busy) => {
                    #[cfg(any(test, feature = "test-support"))]
                    native_owner_turn(room, "profile_checkout", "refused");
                    if !retry_reserved {
                        return Err(ProfileTurnStop::FreshCheckoutBusy(busy));
                    }
                    return Err(ProfileTurnStop::Retry(busy));
                }
                CheckoutOutcome::Failed(error) => {
                    oteryn_gameplay_dispatch_core::gameplay_transport::report_checkout_failure(
                        &error,
                    );
                    #[cfg(any(test, feature = "test-support"))]
                    native_owner_turn(room, "profile_checkout", "refused");
                    return Err(ProfileTurnStop::Unavailable);
                }
            };
            #[cfg(any(test, feature = "test-support"))]
            native_owner_turn(room, "profile_checkout", "acquired");
            #[cfg(any(test, feature = "test-support"))]
            if let Ok(barrier) = PROFILE_CHECKOUT_BARRIER.try_with(Arc::clone) {
                barrier.0.notify_one();
                barrier.1.notified().await;
            }
            let returning = pass
                .run_before_pool_return(&mut turn, |holder, deadline, turn| {
                    Box::pin(crate::gameplay_transport::monster_profile_cycle::turn::run(
                        turn,
                        Some((holder, deadline)),
                        None,
                    ))
                })
                .await;
            if matches!(returning.result(), Ok(None)) {
                return Err(ProfileTurnStop::GhuloshBeam(Some(Box::new(returning))));
            }
            let result = returning.finish().await.inspect_err(|_| {
                #[cfg(any(test, feature = "test-support"))]
                native_owner_turn(room, "profile_transaction", "pass_refused");
            });
            match crate::durability::CheckoutResult::classify(result).checkout_outcome() {
                CheckoutOutcome::Acquired(Some(turn)) => turn,
                CheckoutOutcome::Busy(busy) => return Err(ProfileTurnStop::Retry(busy)),
                CheckoutOutcome::Acquired(None) => return Err(ProfileTurnStop::Unavailable),
                CheckoutOutcome::Failed(error) => {
                    oteryn_gameplay_dispatch_core::gameplay_transport::report_checkout_failure(
                        &error,
                    );
                    return Err(ProfileTurnStop::Unavailable);
                }
            }
        };
        let (next_due, proposals, native_actors, progress) = outcome;
        // A due-only turn can finish while an older cancelled pass already owns
        // its Item suffix. Do not acknowledge that suffix with empty results.
        match progress {
            ProfileProgress::MonsterPushCommitted => {
                return Err(ProfileTurnStop::MonsterPushCommitted);
            }
            ProfileProgress::MonsterPushPlanned(plan) => {
                return Err(ProfileTurnStop::MonsterPushPlanned(plan));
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
        if memory_turn {
            // The fields these casts create or remove are written after the turn,
            // when no guard is held.
            let casts = crate::gameplay_transport::monster_profile_cycle::source_items::capture(
                runtime, room, native, &proposals,
            );
            states.native_profile_pass.queue_source_casts(casts);
        } else {
            // End the movement transaction and semantic pass before the existing durable Item
            // owner opens its own fenced write transaction for the same source occurrence.
            let results = crate::gameplay_transport::monster_profile_cycle::source_items::execute(
                self, runtime, room, native, permit, &proposals,
            )
            .await
            .map_err(
                oteryn_gameplay_dispatch_core::gameplay_transport::spell_item_durability_error,
            );
            let results =
                match crate::durability::CheckoutResult::classify(results).checkout_outcome() {
                    CheckoutOutcome::Acquired(results) => results,
                    CheckoutOutcome::Busy(busy) => return Err(ProfileTurnStop::Retry(busy)),
                    CheckoutOutcome::Failed(error) => {
                        oteryn_gameplay_dispatch_core::gameplay_transport::report_checkout_failure(
                            &error,
                        );
                        return Err(ProfileTurnStop::Unavailable);
                    }
                };
            for (_, result) in results {
                if let Err(error) = result
                    && let Some(busy) =
                        oteryn_gameplay_dispatch_core::gameplay_transport::checkout_outcome(&oteryn_gameplay_dispatch_core::gameplay_transport::spell_item_durability_error(error))
                {
                    return Err(ProfileTurnStop::Retry(busy));
                }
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
