//! The monster turn itself, over one source of current rows: the fenced
//! transaction of a semantic pass, or the Channel's facts in memory. With facts
//! in memory the turn awaits no database and holds no connection.

use crate::ai_think::summon_plan::summon_path::NativeMonsterThinkRead;
use crate::content::QualifiedNativeEntryRoom;
use crate::content::native_gameplay::NativeGameplayState;
use crate::durability::monster_turn_facts::MonsterTurnFacts;
use crate::durability::spell_item_transaction::SpellItemScopeAuthority;
use crate::durability::spell_item_transaction::{
    assert_spell_item_scope_in_transaction, begin_spell_owner_transaction,
};
use crate::durability::{DurabilityError, DurabilityRoot};
use crate::foundation::ChannelRuntimeV1;
use crate::gameplay_transport::host::{MonsterHost, MonsterOwner};
#[cfg(any(test, feature = "test-support"))]
use crate::gameplay_transport::monster_profile_cycle::native_owner_turn;
use crate::gameplay_transport::monster_profile_cycle::{
    PROFILES_PER_PASS, accepts_source_overlay, bloodjaw_targeting, native_think_root,
    publish_native_facing, rotten_waves, source_heals,
};
use crate::gameplay_transport::monster_profile_cycle::{
    ProfileProgress, ProfileSqlResult, commit_prepared_monster_push,
};
use crate::movement::monster_map::{CurrentMonsterMap, PlannedMonsterPush};
use oteryn_gameplay_dispatch_core::gameplay_transport::actor_spell::ChannelSpellStates;
use oteryn_gameplay_dispatch_core::gameplay_transport::attack::ChannelAttackStates;
use sqlx::pool::PoolConnection;
use sqlx::{Postgres, Transaction};
use std::sync::Arc;

/// The holder of a semantic pass and its deadline.
pub type TurnConnection<'h> = (&'h mut PoolConnection<Postgres>, tokio::time::Instant);

/// Where this turn reads current rows.
pub enum TurnReads<'db> {
    Database {
        tx: Transaction<'db, Postgres>,
        authority: SpellItemScopeAuthority,
    },
    Memory(Arc<MonsterTurnFacts>),
}

impl<'db> TurnReads<'db> {
    pub fn map<'a>(
        &'a mut self,
        runtime: &ChannelRuntimeV1,
        room: &'a QualifiedNativeEntryRoom,
        objects: &'a crate::world_runtime::LocalObjectRuntime,
        native: &'a NativeGameplayState,
    ) -> CurrentMonsterMap<'a, 'db> {
        match self {
            Self::Database { tx, authority } => {
                CurrentMonsterMap::new(tx, authority, runtime, room, objects, native)
            }
            Self::Memory(facts) => {
                CurrentMonsterMap::from_facts(facts, runtime, room, objects, native)
            }
        }
    }

    pub async fn parties(
        &mut self,
        root: &DurabilityRoot,
        runtime: &ChannelRuntimeV1,
        states: &ChannelSpellStates,
        required: bool,
    ) -> oteryn_gameplay_dispatch_core::gameplay_transport::monster_profile_cycle::physical_spell::ReferenceParties{
        match self {
            Self::Database { tx, authority } => {
                crate::gameplay_transport::monster_profile_cycle::physical_spell::read_reference_parties(
                    tx, authority, root, runtime, states, required,
                )
                .await
            }
            Self::Memory(facts) => {
                crate::gameplay_transport::monster_profile_cycle::physical_spell::reference_parties_from_facts(facts, runtime, states, required)
            }
        }
    }

    /// The transaction, for a rule the facts do not cover. The next turn then
    /// runs on the database.
    pub fn database(
        &mut self,
    ) -> Result<(&mut Transaction<'db, Postgres>, &SpellItemScopeAuthority), DurabilityError> {
        match self {
            Self::Database { tx, authority } => Ok((tx, authority)),
            Self::Memory(facts) => {
                facts.require_database();
                Err(DurabilityError::Unavailable)
            }
        }
    }

    pub fn into_transaction(self) -> Result<Transaction<'db, Postgres>, DurabilityError> {
        match self {
            Self::Database { tx, .. } => Ok(tx),
            Self::Memory(facts) => {
                facts.require_database();
                Err(DurabilityError::Unavailable)
            }
        }
    }

    /// A turn only reads: nothing of its transaction is kept.
    pub async fn finish(self) -> Result<(), DurabilityError> {
        match self {
            Self::Database { tx, .. } => tx
                .rollback()
                .await
                .map_err(|_| DurabilityError::Unavailable),
            Self::Memory(_) => Ok(()),
        }
    }

    /// A database turn commits the push it wrote. A memory turn hands its plan
    /// to the caller, which writes it after the guards are released.
    pub async fn finish_push(
        self,
        planned: Option<Box<PlannedMonsterPush>>,
        ground: &oteryn_gameplay_dispatch_core::gameplay_transport::loop_move::LoopGroundCache,
    ) -> Result<Option<ProfileSqlResult>, DurabilityError> {
        let progress = match self {
            Self::Database { tx, .. } => {
                commit_prepared_monster_push(tx, ground).await?;
                ProfileProgress::MonsterPushCommitted
            }
            Self::Memory(_) => {
                ProfileProgress::MonsterPushPlanned(planned.ok_or(DurabilityError::Unavailable)?)
            }
        };
        Ok(Some((None, Vec::new(), Vec::new(), progress)))
    }
}

/// The guards and immutable inputs of one turn. Its caller holds the guards.
pub struct ProfileTurn<'t, 'a, 'f, 's, H> {
    pub owner: &'t MonsterOwner<'t, 'a, 'f, 's, H>,
    pub runtime: &'t mut ChannelRuntimeV1,
    pub states: &'t mut ChannelSpellStates,
    pub attack: &'t mut ChannelAttackStates,
    pub room: &'t QualifiedNativeEntryRoom,
    pub native: &'t NativeGameplayState,
    pub permit: &'t crate::durability::spell_owner_commit::SpellLanePermit,
    pub revisions: &'t crate::ability::RevisionSet,
    pub candidates: &'t [crate::ai_think::targeting::TargetCandidate],
    pub primal_pending: Option<&'t Arc<oteryn_gameplay_dispatch_core::gameplay_transport::primal_callbacks::normal::PendingNormalPrimal>>,
    pub native_pending: Option<&'t Arc<oteryn_gameplay_dispatch_core::gameplay_transport::monster_profile_cycle::retained::PendingProfilePass>>,
    pub native_health_names: &'t oteryn_gameplay_dispatch_core::gameplay_transport::source_names::NativeHealthNamesData,
    pub now: u64,
    pub execution_now: u64,
    pub has_due_source: bool,
    pub resume_profile: bool,
}

/// One turn. `Ok(None)` asks the caller to run a detached Ghulosh beam first.
pub async fn run(
    turn: &mut ProfileTurn<'_, '_, '_, '_, impl MonsterHost>,
    mut database: Option<TurnConnection<'_>>,
    facts: Option<Arc<MonsterTurnFacts>>,
) -> Result<Option<ProfileSqlResult>, DurabilityError> {
    let (now, execution_now) = (turn.now, turn.execution_now);
    let (has_due_source, resume_profile) = (turn.has_due_source, turn.resume_profile);
    let ProfileTurn {
        owner,
        runtime,
        states,
        attack,
        room,
        native,
        permit,
        revisions,
        candidates,
        primal_pending,
        native_pending,
        native_health_names,
        ..
    } = turn;
    let binding = runtime.binding();
    let scope = binding.runtime_scope();
    let turn_facts = facts.clone();
    let mut reads = match (facts, database.as_mut()) {
        (Some(facts), _) => TurnReads::Memory(facts),
        (None, None) => return Err(DurabilityError::Unavailable),
        (None, Some((holder, deadline))) => {
            let mut tx = begin_spell_owner_transaction(holder, *deadline)
                .await
                .inspect_err(|_| {
                    #[cfg(any(test, feature = "test-support"))]
                    native_owner_turn(room, "profile_transaction", "begin_refused");
                })?;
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
                #[cfg(any(test, feature = "test-support"))]
                native_owner_turn(room, "profile_transaction", "scope_refused");
            })
            .map_err(|_| DurabilityError::Unavailable)?;
            TurnReads::Database { tx, authority }
        }
    };
    let catalogue = states.native_profile_pass.catalogue(native);
    // Deferred source tasks precede fresh movement/thinks. Read the
    // same current party basis only when their retained older casts
    // can need it, then release this read transaction after one task.
    let source_parties = if has_due_source
        || runtime.has_pending_source_creature_deaths()
        || native_pending.is_some()
        || states.spite_steps.creatures.is_pending()
    {
        let required = catalogue.lowest_member_levels;
        reads.parties(owner.root, runtime, states, required).await
    } else {
        Default::default()
    };
    let source_instance = matches!(scope, crate::foundation::RuntimeScopeRefV1::Instance { .. })
        && room.source_world().is_some();
    let wave_boss_present = source_instance && rotten_waves::has_boss(runtime);
    let wave_enabled = source_instance && states.rotten_waves.observe_source_attempt(runtime);
    let wave_taints = if wave_enabled && wave_boss_present {
        let sessions = runtime
            .positioned_player_census()
            .inspect_err(|_| {
                #[cfg(any(test, feature = "test-support"))]
                native_owner_turn(room, "profile_transaction", "census_refused");
            })
            .map_err(|_| crate::durability::DurabilityError::Unavailable)?
            .into_iter()
            .map(|(_, _, session)| session)
            .collect::<Vec<_>>();
        let (tx, authority) = reads.database()?;
        crate::durability::quest_state::rotten_blood::room_taints::read_in_transaction(
            tx,
            authority,
            owner.holder,
            &sessions,
            native.source_digest(),
        )
        .await
        .inspect_err(|_| {
            #[cfg(any(test, feature = "test-support"))]
            native_owner_turn(room, "profile_transaction", "taints_refused");
        })
        .map_err(|_| crate::durability::DurabilityError::Unavailable)?
    } else {
        Vec::new()
    };
    let objects = owner
        .door
        .try_lock()
        .map_err(|_| crate::durability::DurabilityError::Unavailable)?;
    let mut map = reads.map(runtime, room, &objects, native);
    map.bind_monster_push_holder(owner.holder);
    map.bind_source_ground_steps(Arc::clone(&states.spite_steps.creatures), owner.reset_epoch)
        .inspect_err(|_| {
            #[cfg(any(test, feature = "test-support"))]
            native_owner_turn(room, "profile_transaction", "ground_bind_refused");
        })
        .map_err(|_| crate::durability::DurabilityError::Unavailable)?;
    // An older real timer also precedes the first movement of a
    // fresh turn. No invented Think reservation is needed to drain it.
    if !resume_profile
        && (has_due_source
            || runtime.has_pending_source_creature_deaths()
            || native_pending.is_some()
            || states.spite_steps.creatures.is_pending())
    {
        let complete = owner
            .host.drive_one_source_creature_death(
                runtime,
                states,
                attack,
                room,
                native,
                &mut map,
                &source_parties,
                execution_now,
                native_health_names,
            )
            .await
            .inspect_err(|_| {
                #[cfg(any(test, feature = "test-support"))]
                native_owner_turn(room, "profile_source", "work_drive_refused");
            })
            .map_err(oteryn_gameplay_dispatch_core::gameplay_transport::source_death::KillDrainError::into_durability)?;
        if !complete || !map.validate_transaction(runtime).await {
            #[cfg(any(test, feature = "test-support"))]
            native_owner_turn(
                room,
                "profile_source",
                if complete {
                    "work_map_refused"
                } else {
                    "work_unfinished"
                },
            );
            return Err(crate::durability::DurabilityError::Unavailable);
        }
        drop(map);
        reads
            .finish()
            .await
            .inspect_err(|_| {
                #[cfg(any(test, feature = "test-support"))]
                native_owner_turn(room, "profile_transaction", "work_rollback_refused");
            })
            .map_err(|_| crate::durability::DurabilityError::Unavailable)?;
        // Immediate continuation names actual remaining source/AI
        // work; it does not replace a source timer deadline.
        #[cfg(any(test, feature = "test-support"))]
        native_owner_turn(room, "profile_source", "work_completed");
        return Ok(Some((
            Some(now),
            Vec::new(),
            Vec::new(),
            ProfileProgress::Deferred,
        )));
    }
    if states.spite_steps.creatures.is_pending() {
        #[cfg(any(test, feature = "test-support"))]
        native_owner_turn(room, "profile_guard", "spite_pending");
        return Err(crate::durability::DurabilityError::Unavailable);
    }
    // A raw STEP must not hide an older selected timer. Check it
    // only after the due-only branch, immediately before Think.
    // Later movement still waits behind this retained original pass.
    if runtime
        .pending_rotten_movement(1)
        .inspect_err(|_| {
            #[cfg(any(test, feature = "test-support"))]
            native_owner_turn(room, "profile_guard", "movement_read_refused");
        })
        .map_err(|_| crate::durability::DurabilityError::Unavailable)?
        .first()
        .is_some_and(|event| native_pending.is_none() || event.observed_us() <= now)
    {
        #[cfg(any(test, feature = "test-support"))]
        native_owner_turn(room, "profile_guard", "movement_before_think");
        return Err(crate::durability::DurabilityError::Unavailable);
    }
    let root = native_think_root(native);
    let bloodjaw_players = if wave_enabled {
        bloodjaw_targeting::current_players(runtime, states)
    } else {
        None
    };
    // What the tasks beside this owner worked out since the last turn, and the facts for the
    // next questions. Without either the turn works everything out itself.
    let plans = &mut states.native_profile_pass.plans;
    let path_world = plans.world(
        owner.active_generation,
        runtime,
        &objects,
        room,
        turn_facts.as_ref(),
    );
    let table = &mut states.monster_melee.creature_ai;
    table.plan_beside(path_world.is_some());
    if path_world.is_some()
        && let Some(answers) = plans.take()
    {
        table.take_answers(answers);
    }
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
            .await
            .map_err(
                oteryn_gameplay_dispatch_core::gameplay_transport::spell_item_durability_error,
            )?;
        if map.ground_push_written() {
            let planned = map.take_planned_push();
            drop(map);
            return reads.finish_push(planned, &owner.states.loop_ground).await;
        }
        if states.spite_steps.creatures.is_pending() {
            #[cfg(any(test, feature = "test-support"))]
            native_owner_turn(room, "profile_guard", "spite_after_movement");
            return Err(crate::durability::DurabilityError::Unavailable);
        }
        attack.drain_chase_searches(
            runtime,
            room,
            oteryn_simulation_determinism::SemanticTimeMicros::from_micros(now),
            &|at| owner.host.chase_path_tile(room.movement_cells(), doors, at),
        );
        let player_waiting_now = attack.players_waiting(now);
        if runtime.rotten_movement_pending() {
            #[cfg(any(test, feature = "test-support"))]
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
                .await
                .map_err(
                    oteryn_gameplay_dispatch_core::gameplay_transport::spell_item_durability_error,
                )?;
            if map.ground_push_written() {
                let planned = map.take_planned_push();
                drop(map);
                return reads.finish_push(planned, &owner.states.loop_ground).await;
            }
            if states.spite_steps.creatures.is_pending() {
                #[cfg(any(test, feature = "test-support"))]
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
            #[cfg(any(test, feature = "test-support"))]
            native_owner_turn(room, "native_reservation", "retained");
            Arc::clone(pending)
        }
        None => {
            let batch = match primal_pending.as_ref() {
                Some(pending) => {
                    #[cfg(any(test, feature = "test-support"))]
                    native_owner_turn(room, "native_reservation", "retained");
                    pending.shared_batch()
                }
                None => {
                    #[cfg(any(test, feature = "test-support"))]
                    native_owner_turn(room, "native_reservation", "begin");
                    Arc::new(
                        table
                            .reserve_current_thinks_up_to(runtime, now, PROFILES_PER_PASS)
                            .inspect(|_batch| {
                                #[cfg(any(test, feature = "test-support"))]
                                native_owner_turn(
                                    room,
                                    "native_reservation",
                                    if _batch.occurrences().is_empty() {
                                        "empty"
                                    } else {
                                        "nonempty"
                                    },
                                );
                            })
                            .ok_or(crate::durability::DurabilityError::Unavailable)
                            .inspect_err(|_| {
                                #[cfg(any(test, feature = "test-support"))]
                                native_owner_turn(room, "native_reservation", "refused");
                            })?,
                    )
                }
            };
            // Retain the SAME bounded reservation before the first
            // source/Map await; AI reports will append synchronously.
            states
                .native_profile_pass
                .prepare(batch)
                .inspect_err(|_| {
                    #[cfg(any(test, feature = "test-support"))]
                    native_owner_turn(room, "native_reservation", "retain_refused");
                })
                .map_err(|_| crate::durability::DurabilityError::Unavailable)?
        }
    };
    map.link_source_ground_steps_to_pass(&pending)
        .inspect_err(|_| {
            #[cfg(any(test, feature = "test-support"))]
            native_owner_turn(room, "native_reservation", "link_refused");
        })
        .map_err(|_| crate::durability::DurabilityError::Unavailable)?;
    let batch = pending.batch();
    if !pending.source_known() {
        if let Some(claim) = crate::gameplay_transport::rotten_blood_callbacks::advanced::bak_preparation::before_drive(
            runtime,
            states,
            room,
            native,
            batch.occurrences(),
            now,
        )
        .inspect(|_claim| {
            #[cfg(any(test, feature = "test-support"))]
            native_owner_turn(
                room,
                "bak_prepare",
                if _claim.is_some() { "claim" } else { "none" },
            );
        })
        .inspect_err(|_| {
            #[cfg(any(test, feature = "test-support"))]
            native_owner_turn(room, "bak_prepare", "refused");
        })
        .map_err(|()| crate::durability::DurabilityError::Unavailable)?
        {
            // Decide the source GLOBAL phase in this exact first-think
            // transaction. Commit it BEFORE any HP/AI source consumer;
            // the retained original occurrence resumes after publication.
            if !map.validate_transaction(runtime).await {
                return Err(crate::durability::DurabilityError::Unavailable);
            }
            drop(map);
            let mut tx = reads.into_transaction()?;
            crate::durability::quest_state::rotten_flame::capture_bak_first_think_in_transaction(
                &mut tx,
                owner.holder,
                &claim,
            )
            .await?;
            tx.commit()
                .await
                .map_err(|_| crate::durability::DurabilityError::Unavailable)?;
            return Ok(Some((
                Some(0),
                Vec::new(),
                Vec::new(),
                ProfileProgress::Deferred,
            )));
        }
        let published_soul_war_world = owner
            .active_generation
            .and_then(|active| active.qualify_published_world_context(room, runtime.content_pin()));
        if crate::gameplay_transport::monster_profile_cycle::rotten_area::drive(
            owner,
            runtime,
            states,
            room,
            native,
            batch,
            published_soul_war_world.as_ref(),
            now,
        )
        .map_err(|()| crate::durability::DurabilityError::Unavailable)?
        {
            // The native occurrence remains reserved until the original
            // cohort finishes. Close the Item transaction before the
            // detached scoped read outside runtime/state guards.
            drop(map);
            drop(reads);
            return Ok(Some((
                Some(0),
                Vec::new(),
                Vec::new(),
                ProfileProgress::Deferred,
            )));
        }
        owner
            .host
            .taints_refresh(
                owner.root,
                runtime,
                states,
                room,
                native,
                &mut map,
                execution_now,
                published_soul_war_world.as_ref(),
            )
            .await
            .map_err(|()| crate::durability::DurabilityError::Unavailable)?;
        crate::gameplay_transport::soul_war_callbacks::drive(
            runtime,
            states,
            attack,
            room,
            native,
            &mut map,
            batch.occurrences(),
            now,
            execution_now,
            &owner.states.server_messages,
        )
        .await
        .map_err(|()| crate::durability::DurabilityError::Unavailable)?;
        if let Some(cleanup) = states.soul_war_callbacks.pending_megalomania_flood() {
            // This pass keeps its existing read-only contract. Flood owns
            // a separate commit and resumes the same reserved Think after ACK.
            drop(map);
            reads.into_transaction()?.rollback().await?;
            let Some((holder, deadline)) = database.as_mut() else {
                return Err(crate::durability::DurabilityError::Unavailable);
            };
            let deadline = *deadline;
            let mut tx = begin_spell_owner_transaction(holder, deadline).await?;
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
            .map_err(|_| crate::durability::DurabilityError::Unavailable)?;
            cleanup
                .execute_in_transaction(&mut tx, &authority, runtime)
                .await
                .inspect_err(|_error| {
                    #[cfg(any(test, feature = "test-support"))]
                    eprintln!("SRX3_MEGALOMANIA_FLOOD_PREPARE_REFUSED: {_error:?}");
                })
                .map_err(|_| crate::durability::DurabilityError::Unavailable)?;
            crate::durability::spell_item_transaction::commit_creature_item_owner_transaction(
                tx, deadline,
            )
            .await
            .inspect_err(|_error| {
                #[cfg(any(test, feature = "test-support"))]
                eprintln!("SRX3_MEGALOMANIA_FLOOD_COMMIT_REFUSED: {_error:?}");
            })?;
            owner.states.loop_ground.invalidate();
            #[cfg(any(test, feature = "test-support"))]
            if std::mem::take(&mut states.soul_war_callbacks.interrupt_flood_ack) {
                return Err(crate::durability::DurabilityError::Unavailable);
            }
            states
                .soul_war_callbacks
                .acknowledge_megalomania_flood()
                .map_err(|_| crate::durability::DurabilityError::Unavailable)?;
            return Ok(Some((
                Some(now),
                Vec::new(),
                Vec::new(),
                ProfileProgress::Deferred,
            )));
        }
        let primal_due = if room.pinned_activity_source_room()
            == Some(crate::content::bosses::activity_template::PinnedActivitySourceRoom::Primal)
            && matches!(
                runtime.binding().runtime_scope(),
                crate::foundation::RuntimeScopeRefV1::Instance { .. }
            ) {
            if primal_pending.is_none() {
                states
                    .primal_callbacks
                    .prepare_normal_shared(pending.shared_batch())
                    .map_err(|_| crate::durability::DurabilityError::Unavailable)?;
                drop(map);
                drop(reads);
                return Ok(Some((
                    Some(0),
                    Vec::new(),
                    Vec::new(),
                    ProfileProgress::Deferred,
                )));
            }
            states.primal_callbacks.next_retained_due_us()
        } else {
            None
        };
        let rotten_due = if matches!(room.pinned_activity_source_room(),
                    Some(crate::content::bosses::activity_template::PinnedActivitySourceRoom::Murcion
                        | crate::content::bosses::activity_template::PinnedActivitySourceRoom::Ichgahal
                        | crate::content::bosses::activity_template::PinnedActivitySourceRoom::Vemiath
                        | crate::content::bosses::activity_template::PinnedActivitySourceRoom::Chagorz
                        | crate::content::bosses::activity_template::PinnedActivitySourceRoom::Bakragore)) {
                    owner.host.refresh_taints(owner.root, runtime, states, &mut map)
                        .await.map_err(|()| crate::durability::DurabilityError::Unavailable)?;
                    crate::gameplay_transport::rotten_blood_callbacks::drive(runtime, states, attack, &owner.states.server_messages, room, native, &mut map,
                        batch.occurrences(), now).await
                        .map_err(|()| crate::durability::DurabilityError::Unavailable)?
                } else {
                    states.rotten_blood_callbacks = Default::default();
                    None
                };

        if let Some(active) = owner.active_generation {
            let callbacks = states.native_callbacks.clone();
            callbacks
                .think(
                    active,
                    runtime,
                    room,
                    native,
                    &mut map,
                    &mut states.monster_melee.creature_ai,
                    batch.occurrences(),
                    now,
                )
                .await
                .map_err(|()| crate::durability::DurabilityError::Unavailable)?;
        }
        pending.finish_source(primal_due, rotten_due);
    }
    let table = &mut states.monster_melee.creature_ai;
    if !pending.ai_known() {
        for occurrence in batch.occurrences() {
            if runtime.contains_live_creature(occurrence.actor) {
                table
                    .refresh_current_native_creature(runtime, native, occurrence.actor)
                    .map_err(|_| crate::durability::DurabilityError::Unavailable)?;
            }
        }
    }
    if wave_enabled {
        rotten_waves::warm(runtime, &mut map).await;
    }
    let mut reader = NativeMonsterThinkRead::new(
        map,
        native,
        &mut attack.path_budget,
        now,
        player_waiting_now,
    );
    // Native spell proposals carry the source closure's actual formula revision.
    let formula_revision = catalogue
        .formula_revision
        .as_deref()
        .unwrap_or(revisions.formula());
    let schedule_revisions = crate::ability::RevisionSet::new(
        revisions.ruleset(),
        revisions.content(),
        revisions.world_policy(),
        formula_revision,
        revisions.simulation(),
    )
    .map_err(|_| crate::durability::DurabilityError::Unavailable)?;
    let summons = &mut states.monster_summons;
    let sounds = &mut states.sounds;
    let waves = &mut states.rotten_waves;
    if !pending.ai_known() {
        table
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
                        table
                            .state(actor)?
                            .profile()
                            .behavior()
                            .voices
                            .as_ref()?
                            .entries
                            .get(index)
                    }) {
                        owner
                            .states
                            .chat
                            .publish_monster_speech(runtime, actor, voice);
                    }
                    let selected = report
                        .proposals
                        .iter()
                        .filter(|proposal| {
                            catalogue.attack_abilities.contains(&proposal.ability)
                                || accepts_source_overlay(runtime, native, actor, &proposal.ability)
                        })
                        .filter(|proposal| {
                            crate::gameplay_transport::monster_profile_cycle::physical_spell::reaches_players(runtime, native, proposal)
                        })
                        .cloned()
                        .collect::<Vec<_>>();
                    if let Some(primal) = primal_pending.as_ref() {
                        primal.record_report(actor, selected.iter().cloned());
                    }
                    pending.record_report(runtime, room, native, actor, selected);
                    summons.consume_report(runtime, table, native, actor, report, reader, now);
                    for child in summons.take_born() {
                        sounds.record_summon(runtime, actor, child.position);
                    }
                    if wave_enabled
                        && !report.over_budget
                        && bloodjaw_targeting::retarget(
                            runtime,
                            table,
                            actor,
                            bloodjaw_players.as_deref(),
                            now,
                        )
                        .is_err()
                    {
                        oteryn_error_codes::emit(
                            "oteryn-game-server",
                            &oteryn_error_codes::Line::new(
                                oteryn_error_codes::Level::Warn,
                                "gameplay_transport",
                                "bloodjaw_target_refused",
                            )
                            .field(
                                "current_owner",
                                oteryn_error_codes::FieldValue::Token("true"),
                            ),
                        );
                    }
                    if wave_enabled
                        && waves
                            .consume(
                                runtime,
                                table,
                                native,
                                actor,
                                report,
                                reader.map.view(),
                                room,
                                &wave_taints,
                                now,
                            )
                            .is_err()
                    {
                        oteryn_error_codes::emit(
                            "oteryn-game-server",
                            &oteryn_error_codes::Line::new(
                                oteryn_error_codes::Level::Warn,
                                "gameplay_transport",
                                "rotten_wave_refused",
                            )
                            .field(
                                "current_owner",
                                oteryn_error_codes::FieldValue::Token("true"),
                            ),
                        );
                    }
                },
            )
            .await;
    }
    if !batch.current_for(runtime) {
        return Err(crate::durability::DurabilityError::Unavailable);
    }
    pending
        .finish_ai()
        .map_err(|_| crate::durability::DurabilityError::Unavailable)?;
    let (proposals, native_actors) = if let Some(primal) = primal_pending.as_ref() {
        primal.finish_ai();
        primal
            .results()
            .map_err(|_| crate::durability::DurabilityError::Unavailable)?
    } else {
        pending
            .results()
            .map_err(|_| crate::durability::DurabilityError::Unavailable)?
    };
    let next_step = match pending.movement() {
        Some(due) => due,
        None => {
            let due = table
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
                .await
                .map_err(
                    oteryn_gameplay_dispatch_core::gameplay_transport::spell_item_durability_error,
                )?;
            if reader.map.ground_push_written() {
                let planned = reader.map.take_planned_push();
                drop(reader);
                return reads.finish_push(planned, &owner.states.loop_ground).await;
            }
            if states.spite_steps.creatures.is_pending() {
                return Err(crate::durability::DurabilityError::Unavailable);
            }
            pending.finish_movement(due);
            due
        }
    };
    if !reader.map.validate_transaction(runtime).await {
        return Err(crate::durability::DurabilityError::Unavailable);
    }
    // Leave the next searches and thinks to the worker pool; this turn does not wait for them.
    let plans = &mut states.native_profile_pass.plans;
    if let Some(world) = path_world
        && plans.idle()
        && let Some((planner, questions)) = table.questions(
            runtime,
            execution_now,
            &root,
            &schedule_revisions,
            candidates,
            world,
        )
    {
        plans.launch(planner, questions);
    }
    // Keep the Item scope lock until every synchronous consumer ends.
    let mut map = reader.map;
    let next_due = table.earliest_due().into_iter().chain(next_step).min();
    if !pending.heals_known() {
        source_heals::execute(
            runtime,
            &mut states.native_self_heals,
            &mut states.native_self_heal_content,
            &source_heals::DefenceTurn::new(native, room, execution_now),
            &proposals,
        );
        pending.finish_heals();
    }
    let tile_heal_due = source_heals::execute_tile_ticks(
        runtime,
        &mut states.native_self_heals,
        native,
        room,
        &mut map,
        now,
    )
    .await;
    if !pending.fields_known() {
        let herald_parties = if runtime.activity_herald_is_alive() {
            let Some((tx, authority)) = map.scope_transaction() else {
                if let Some(facts) = map.facts() {
                    facts.require_database();
                }
                return Err(crate::durability::DurabilityError::Unavailable);
            };
            Some(
                crate::durability::world_party::read_world_party_views_for_death_in_transaction(
                    tx, owner.root, authority, runtime,
                )
                .await
                .map_err(|_| crate::durability::DurabilityError::Unavailable)?,
            )
        } else {
            None
        };
        let tick = owner
            .host
            .tick_creature_fields(
                &mut map,
                runtime,
                states,
                attack,
                native,
                now,
                native_health_names,
            )
            .await;
        if let Some(views) = herald_parties {
            runtime.freeze_herald_periodic_parties(views);
        }
        tick?;
        owner
            .queue_herald_periodic_kill(runtime, states, attack)
            .map_err(|_| crate::durability::DurabilityError::Unavailable)?;
        pending.finish_fields();
    }
    if !map.validate_transaction(runtime).await {
        return Err(crate::durability::DurabilityError::Unavailable);
    }
    drop(map);
    let parties = reads
        .parties(owner.root, runtime, states, catalogue.lowest_member_levels)
        .await;
    let mut map = reads.map(runtime, room, &objects, native);
    map.bind_source_ground_steps(Arc::clone(&states.spite_steps.creatures), owner.reset_epoch)
        .map_err(|_| crate::durability::DurabilityError::Unavailable)?;
    map.link_source_ground_steps_to_pass(&pending)
        .map_err(|_| crate::durability::DurabilityError::Unavailable)?;
    // Current combat facts are scoped to this physical execution,
    // including a retry after the source callback was already ACKed.
    let published_soul_war_world = owner
        .active_generation
        .and_then(|active| active.qualify_published_world_context(room, runtime.content_pin()));
    owner
        .host
        .taints_refresh(
            owner.root,
            runtime,
            states,
            room,
            native,
            &mut map,
            execution_now,
            published_soul_war_world.as_ref(),
        )
        .await
        .map_err(|_| crate::durability::DurabilityError::Unavailable)?;
    // Preserve the native scheduler's proposal order across ordinary
    // attacks and source callbacks. Delayed work also runs on idle turns.
    while !pending.items_ready() {
        if crate::gameplay_transport::monster_profile_cycle::physical_spell::is_detached_ghulosh_beam(runtime, states, native, &pending)
            .map_err(|()| crate::durability::DurabilityError::Unavailable)?
        {
            // Drop queues the rollback. The outer owner releases its
            // runtime guards and lane before SQLx flushes it and pings.
            drop(map);
            drop(reads);
            return Ok(None);
        }
        if !crate::gameplay_transport::monster_profile_cycle::retained::resume_one_due(
            owner,
            runtime,
            states,
            attack,
            room,
            native,
            &mut map,
            &parties,
            now,
            execution_now,
            native_health_names,
        )
        .await
        .map_err(|()| crate::durability::DurabilityError::Unavailable)?
        {
            return Err(crate::durability::DurabilityError::Unavailable);
        }
    }

    drop(map);
    let next_due = next_due
        .into_iter()
        .chain(tile_heal_due)
        .chain(pending.source_due())
        .chain(states.rotten_blood_callbacks.next_due_time())
        .chain(states.native_callbacks.next_due_time())
        .chain(states.soul_war_callbacks.next_native_due())
        .chain(
            states
                .soul_war_callbacks
                .next_splinter_due(runtime, native)
                .map_err(|_| crate::durability::DurabilityError::Unavailable)?,
        )
        .chain(
            states
                .monster_spells
                .next_windup_due_time()
                .map(|due| due.get()),
        )
        .chain(
            states
                .monster_chains
                .as_ref()
                .and_then(|chains| chains.next_due_time())
                .map(|due| due.get()),
        )
        .min();
    reads.finish().await?;
    Ok(Some((
        next_due,
        proposals,
        native_actors,
        ProfileProgress::Complete,
    )))
}
