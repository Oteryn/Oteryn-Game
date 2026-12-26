//! The switch between the two sources of a monster turn's rows, and what a turn
//! from memory leaves to be written once its guards are released.
//!
//! On, which is the default, a turn reads [`MonsterTurnFacts`] and needs no
//! connection. Off, every turn reads through one semantic pass, as before. A
//! pinned quest room keeps the database turn: its callbacks fix durable quest
//! phases inside the turn's own transaction. So does a Channel while its Herald
//! lives: the turn reads the parties of his attackers in that transaction.
use super::source_items::SOURCE_CASTS;
use super::*;
use crate::durability::monster_turn_facts::{FactArea, MonsterTurnFacts, MonsterTurnFactsRequest};
use crate::durability::spell_item_transaction::{
    SpellItemError, assert_spell_item_scope_in_transaction, begin_spell_owner_transaction,
    commit_creature_item_owner_transaction,
};
use crate::durability::spell_owner_commit::SpellLanePermit;
use crate::foundation::{ExactActorRef, GameSessionId, RuntimeScopeRefV1};
use crate::movement::monster_map::{PlannedMonsterPush, apply_planned_monster_push};

#[cfg(test)]
#[allow(unused_imports)]
use oteryn_gameplay_dispatch_core::gameplay_transport::monster_profile_cycle::memory_turn::{DROPPED_CASTS_LOG_EVERY, switch};
pub(in crate::gameplay_transport) use oteryn_gameplay_dispatch_core::gameplay_transport::monster_profile_cycle::memory_turn::enabled;
#[cfg(test)]
#[allow(unused_imports)]
pub(in crate::gameplay_transport) use oteryn_gameplay_dispatch_core::gameplay_transport::monster_profile_cycle::memory_turn::MONSTER_TURN_MEMORY_ENV;
#[cfg(test)]
#[allow(unused_imports)]
pub(super) use oteryn_gameplay_dispatch_core::gameplay_transport::monster_profile_cycle::memory_turn::MemoryTurnState;

/// Reads that a raid effect may spend until its whole area is in memory.
const AREA_READS: usize = 4;

/// How often the copy is refreshed beside the turns while something changed.
const REFRESH_EVERY: std::time::Duration = std::time::Duration::from_millis(100);

/// Whether this owner's turns read the facts in memory.
pub(in crate::gameplay_transport) fn reads_memory(
    states: &ChannelSpellStates,
    room: &QualifiedNativeEntryRoom,
) -> bool {
    states
        .native_profile_pass
        .memory_turn_override()
        .unwrap_or_else(enabled)
        && room.pinned_activity_source_room().is_none()
        && room.source_world().is_none()
        && matches!(
            room.movement_cells().index(),
            crate::content::native_cell_lookup::NativeMovementCollisionIndex::Bundle(_)
        )
}

impl ComposedFreshAdmission<'_, '_, '_> {
    /// What to read before a turn may run from memory. `None` when the copy still
    /// serves, or this Channel's turns run on the database. A copy just read
    /// serves one turn even if the Ground changed again meanwhile, so a busy
    /// Ground cannot hold the monsters still.
    pub(in crate::gameplay_transport) fn monster_turn_facts_due(
        &self,
        runtime: &ChannelRuntimeV1,
        states: &mut ChannelSpellStates,
        room: &QualifiedNativeEntryRoom,
        native: &NativeGameplayState,
    ) -> Option<MonsterTurnFactsRequest> {
        if !reads_memory(states, room)
            || states.native_profile_pass.facts_refused()
            || states.native_profile_pass.read_failed()
            || states.native_profile_pass.database_turn_held()
            || states.native_profile_pass.take_fresh_facts()
            || states.native_profile_pass.refreshed_beside(runtime)
        {
            return None;
        }
        // Without a refresh beside the turns every turn reads its own copy.
        let alone = !states.native_profile_pass.refresher_runs();
        self.stale_facts_request(runtime, states, room, native, alone)
    }

    /// The read that makes the copy current, when something changed or `alone`.
    fn stale_facts_request(
        &self,
        runtime: &ChannelRuntimeV1,
        states: &ChannelSpellStates,
        room: &QualifiedNativeEntryRoom,
        native: &NativeGameplayState,
        alone: bool,
    ) -> Option<MonsterTurnFactsRequest> {
        let epoch = self.states.loop_ground.epoch();
        let players = states
            .actors
            .iter()
            .map(|(actor, session, _)| (*actor, *session))
            .collect::<Vec<(ExactActorRef, GameSessionId)>>();
        let current = states.native_profile_pass.turn_facts();
        let current = current.as_deref().filter(|facts| facts.matches(runtime));
        // Without a player nothing here is seen: the copy serves until a turn
        // misses a fact.
        if !alone
            && current.is_some_and(|facts| {
                !facts.stale(epoch)
                    || (players.is_empty() && !facts.has_misses() && !facts.database_required())
            })
        {
            return None;
        }
        let published = self
            .active_generation
            .and_then(|active| active.qualify_published_world_context(room, runtime.content_pin()));
        let taints = super::super::soul_war_callbacks::taint_readers(
            runtime,
            states,
            room,
            native,
            published.as_ref(),
        )
        .unwrap_or_default();
        MonsterTurnFactsRequest::sample(runtime, epoch, &players, &taints, current)
    }

    /// Refresh the copy beside the turns, so a drop or a kill does not make the
    /// next turn wait for a read. A turn runs on the copy it has: its facts only
    /// steer, and every write reads its rows again. A Channel without monsters or
    /// players due reads nothing.
    pub(in crate::gameplay_transport) async fn run_monster_turn_facts(
        &self,
        shutdown: &oteryn_foundation::CancellationToken,
    ) {
        loop {
            if super::super::world_respawns::stopping_first(
                tokio::time::sleep(REFRESH_EVERY),
                shutdown,
            )
            .await
            .is_none()
            {
                return;
            }
            let (Some(room), Some(native)) = (
                self.monster_ai_room(),
                self.active_generation
                    .and_then(|active| active.native_gameplay()),
            ) else {
                continue;
            };
            let request = {
                let runtime = self.runtime.lock().await;
                let mut states = self.states.spell_states.lock().await;
                if !reads_memory(&states, room) {
                    continue;
                }
                states.native_profile_pass.note_refresh();
                // The first copy, and one after a refusal, belongs to a due turn.
                states
                    .native_profile_pass
                    .turn_facts()
                    .filter(|facts| facts.matches(&runtime))
                    .and_then(|_| self.stale_facts_request(&runtime, &states, room, native, false))
            };
            if let Some(request) = request {
                self.load_monster_turn_facts(room, native, request).await;
            }
        }
    }

    /// Read the facts with no guard held. After a failed read the next turn runs
    /// on the copy it has, or on the database.
    pub(in crate::gameplay_transport) async fn load_monster_turn_facts(
        &self,
        room: &QualifiedNativeEntryRoom,
        native: &NativeGameplayState,
        request: MonsterTurnFactsRequest,
    ) {
        let previous = self
            .states
            .spell_states
            .lock()
            .await
            .native_profile_pass
            .turn_facts();
        let read = self
            .root
            .load_monster_turn_facts(
                self.character,
                self.holder,
                room,
                native,
                request,
                previous.as_deref(),
            )
            .await;
        let mut states = self.states.spell_states.lock().await;
        match read {
            Ok(facts) => states
                .native_profile_pass
                .install_turn_facts(facts.map(Arc::new)),
            Err(_) => states.native_profile_pass.note_failed_read(),
        }
    }

    /// The Item facts of these areas, read now with no guard held. `None` selects
    /// the database: the switch is off, or a copy cannot hold the areas.
    pub(in crate::gameplay_transport) async fn area_facts(
        &self,
        room: &QualifiedNativeEntryRoom,
        native: &NativeGameplayState,
        areas: &[FactArea],
    ) -> Option<Arc<MonsterTurnFacts>> {
        let mut held: Option<Arc<MonsterTurnFacts>> = None;
        for _ in 0..AREA_READS {
            let (request, shared) = {
                let runtime = self.runtime.lock().await;
                let states = self.states.spell_states.lock().await;
                if !reads_memory(&states, room) || states.native_profile_pass.facts_refused() {
                    return None;
                }
                let epoch = self.states.loop_ground.epoch();
                (
                    MonsterTurnFactsRequest::sample(&runtime, epoch, &[], &[], None)?
                        .with_areas(areas),
                    states.native_profile_pass.turn_facts(),
                )
            };
            // Unchanged tiles come from the copy before; the rest is read.
            let previous = held.take().or(shared);
            let facts = self
                .root
                .load_monster_turn_facts(
                    self.character,
                    self.holder,
                    room,
                    native,
                    request,
                    previous.as_deref(),
                )
                .await
                .ok()??;
            if facts.covers_areas(areas) {
                return Some(Arc::new(facts));
            }
            held = Some(Arc::new(facts));
        }
        None
    }

    /// Write one push that a memory turn asked for. `true` when the step may run
    /// again: its blockers moved, or cannot be moved.
    pub(in crate::gameplay_transport) async fn write_planned_monster_push(
        &self,
        permit: &SpellLanePermit,
        room: &QualifiedNativeEntryRoom,
        native: &NativeGameplayState,
        (scope, generation): (RuntimeScopeRefV1, u64),
        plan: &PlannedMonsterPush,
        facts: &MonsterTurnFacts,
    ) -> bool {
        use super::super::CheckoutOutcome;
        // The checkout never waits: a busy holder refuses at once and the step asks
        // again. No guard is held here, so the write has the ordinary pass deadline;
        // a shorter one would only close the connection under a slow statement.
        let pass = match self
            .root
            .checkout_background_semantic_pass()
            .checkout_outcome()
        {
            CheckoutOutcome::Acquired(pass) => pass,
            CheckoutOutcome::Busy(_) => return false,
            CheckoutOutcome::Failed(error) => {
                super::super::report_checkout_failure(&error);
                return false;
            }
        };
        let ground = super::super::loop_move::GroundChange(Some(&self.states.loop_ground));
        let mut context = (self, permit, room, native, plan);
        let written = pass
            .run_with_context(&mut context, move |holder, deadline, context| {
                Box::pin(async move {
                    let (owner, permit, room, native, plan) = *context;
                    let mut tx = begin_spell_owner_transaction(holder, deadline).await?;
                    let authority = assert_spell_item_scope_in_transaction(
                        &mut tx,
                        permit,
                        owner.root,
                        owner.character,
                        owner.holder,
                        scope,
                        generation,
                    )
                    .await
                    .map_err(super::super::spell_item_durability_error)?;
                    match apply_planned_monster_push(
                        &mut tx,
                        &authority,
                        owner.holder,
                        room,
                        native,
                        plan,
                    )
                    .await
                    {
                        Ok(true) => {
                            commit_creature_item_owner_transaction(tx, deadline).await?;
                        }
                        // Nothing can move, or the planned rows are gone: no write.
                        Ok(false) | Err(SpellItemError::Rejected(_)) => tx.rollback().await?,
                        Err(error) => return Err(super::super::spell_item_durability_error(error)),
                    }
                    Ok(())
                })
            })
            .await
            .is_ok();
        drop(ground);
        // An unknown commit is not recorded: the same step finds its receipt then.
        if written {
            facts.resolved_pushes().record(plan.step());
        }
        written
    }

    /// Write the fields that finished turns created or removed, oldest first, with
    /// no guard held. A busy holder, a deadline and a lost COMMIT answer keep the
    /// cast and those after it; the next write then reconciles with its receipt.
    pub(in crate::gameplay_transport) async fn flush_source_casts(
        &self,
        permit: &SpellLanePermit,
        room: &QualifiedNativeEntryRoom,
        native: &NativeGameplayState,
    ) {
        for _ in 0..SOURCE_CASTS {
            let next = self
                .states
                .spell_states
                .lock()
                .await
                .native_profile_pass
                .next_source_cast();
            let Some(cast) = next else {
                return;
            };
            let ground = super::super::loop_move::GroundChange(Some(&self.states.loop_ground));
            let written = self
                .root
                .commit_captured_creature_cast(
                    permit,
                    self.character,
                    self.holder,
                    room,
                    native,
                    &cast,
                )
                .await;
            drop(ground);
            if let Err(error) = written
                && !source_cast_refused(&error)
            {
                return;
            }
            // Written, or refused for good.
            self.states
                .spell_states
                .lock()
                .await
                .native_profile_pass
                .finish_source_cast(&cast);
        }
    }
}

/// Whether a failed write left nothing behind and would fail again. A statement the
/// database refused for its content counts too: one cast never holds up the fields after it.
fn source_cast_refused(error: &SpellItemError) -> bool {
    match error {
        SpellItemError::Database(sqlx::Error::Database(database)) => {
            !database.code().is_some_and(|code| passes_later(&code))
        }
        // The same refusal, classified by a shared durability helper.
        SpellItemError::Durability(crate::durability::DurabilityError::Database(
            crate::durability::SqlxFailureClass::Database(_),
        )) => true,
        error => super::super::source_commit_definitely_rejected(error),
    }
}

/// SQLSTATEs that say nothing about the cast: a lost snapshot or deadlock, a lock or statement
/// timeout, a lost connection, missing resources, a server that stops or its storage.
fn passes_later(code: &str) -> bool {
    matches!(code, "25P04" | "40001" | "40P01" | "55P03")
        || ["08", "53", "57", "58"]
            .iter()
            .any(|class| code.starts_with(class))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_exactly_zero_turns_the_memory_turn_off() {
        let on = |value: &str| switch(Some(std::ffi::OsStr::new(value)));
        assert!(switch(None), "the memory turn is the default");
        assert!(on(""));
        assert!(on("1"));
        assert!(on("false"));
        assert!(!on("0"));
        assert_eq!(MONSTER_TURN_MEMORY_ENV, "OTERYN_MONSTER_TURN_MEMORY");
    }

    #[test]
    fn dropped_casts_are_counted_and_logged_at_most_once_a_minute() {
        let start = std::time::Instant::now();
        let mut state = MemoryTurnState::default();
        assert_eq!(state.note_dropped_casts(0, start), None);
        assert_eq!(state.note_dropped_casts(3, start), Some(3));
        let within = start + DROPPED_CASTS_LOG_EVERY / 2;
        assert_eq!(state.note_dropped_casts(4, within), None);
        assert_eq!(state.note_dropped_casts(5, within), None);
        let next = start + DROPPED_CASTS_LOG_EVERY;
        assert_eq!(state.note_dropped_casts(0, next), None);
        assert_eq!(state.note_dropped_casts(1, next), Some(10));
    }

    #[test]
    fn a_cast_is_kept_while_the_server_only_cannot_write_it_now() {
        for code in [
            "25P04", "40001", "40P01", "55P03", "57014", "57P01", "53300", "08006",
        ] {
            assert!(passes_later(code), "{code}");
        }
        for code in ["23514", "23505", "22003", "P0001"] {
            assert!(!passes_later(code), "{code}");
        }
    }

    #[test]
    fn a_copy_just_read_serves_one_turn() {
        let mut owner = retained::ProfilePassOwner::default();
        assert!(!owner.take_fresh_facts());
        owner.install_turn_facts(None);
        assert!(owner.take_fresh_facts());
        assert!(!owner.take_fresh_facts());
        assert!(
            owner.facts_refused(),
            "a Ground that no copy holds keeps the database turn"
        );
    }

    #[test]
    fn a_failed_read_holds_no_turn_and_ends_with_the_next_read() {
        let mut owner = retained::ProfilePassOwner::default();
        assert!(!owner.read_failed());
        owner.note_failed_read();
        assert!(owner.read_failed(), "the next turn asks for no read");
        assert!(owner.turn_facts().is_none(), "without a copy: the database");
        owner.install_turn_facts(None);
        assert!(!owner.read_failed());
    }
}
