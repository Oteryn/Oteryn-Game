//! The switch between the two sources of a monster turn's rows, and what a turn
//! from memory leaves to be written once its guards are released.
//!
//! On, which is the default, a turn reads [`MonsterTurnFacts`] and needs no
//! connection. Off, every turn reads through one semantic pass, as before. A
//! pinned quest room keeps the database turn: its callbacks fix durable quest
//! phases inside the turn's own transaction. So does a Channel while its Herald
//! lives: the turn reads the parties of his attackers in that transaction.
use super::*;
use crate::durability::monster_turn_facts::{FactArea, MonsterTurnFacts, MonsterTurnFactsRequest};
use crate::durability::spell_owner_commit::SpellLanePermit;
use crate::foundation::{ExactActorRef, GameSessionId, RuntimeScopeRefV1};
use crate::movement::monster_map::PlannedMonsterPush;

#[cfg(test)]
#[allow(unused_imports)]
use oteryn_gameplay_dispatch_core::gameplay_transport::monster_profile_cycle::memory_turn::{DROPPED_CASTS_LOG_EVERY, switch};
pub(in crate::gameplay_transport) use oteryn_gameplay_dispatch_core::gameplay_transport::monster_profile_cycle::memory_turn::reads_memory;
#[cfg(test)]
#[allow(unused_imports)]
pub(in crate::gameplay_transport) use oteryn_gameplay_dispatch_core::gameplay_transport::monster_profile_cycle::memory_turn::enabled;
#[cfg(test)]
#[allow(unused_imports)]
pub(in crate::gameplay_transport) use oteryn_gameplay_dispatch_core::gameplay_transport::monster_profile_cycle::memory_turn::MONSTER_TURN_MEMORY_ENV;
#[cfg(test)]
#[allow(unused_imports)]
pub(super) use oteryn_gameplay_dispatch_core::gameplay_transport::monster_profile_cycle::memory_turn::MemoryTurnState;
#[cfg(test)]
use oteryn_gameplay_dispatch_monsters::gameplay_transport::monster_profile_cycle::memory_turn::passes_later;

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(in crate::gameplay_transport) fn monster_turn_facts_due(
        &self,
        runtime: &ChannelRuntimeV1,
        states: &mut ChannelSpellStates,
        room: &QualifiedNativeEntryRoom,
        native: &NativeGameplayState,
    ) -> Option<MonsterTurnFactsRequest> {
        self.monsters()
            .monster_turn_facts_due(runtime, states, room, native)
    }

    /// The read that makes the copy current, when something changed or `alone`.
    pub(in crate::gameplay_transport) fn stale_facts_request(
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

    pub(in crate::gameplay_transport) async fn run_monster_turn_facts(
        &self,
        shutdown: &oteryn_foundation::CancellationToken,
    ) {
        self.monsters().run_monster_turn_facts(shutdown).await;
    }

    pub(in crate::gameplay_transport) async fn load_monster_turn_facts(
        &self,
        room: &QualifiedNativeEntryRoom,
        native: &NativeGameplayState,
        request: MonsterTurnFactsRequest,
    ) {
        self.monsters()
            .load_monster_turn_facts(room, native, request)
            .await;
    }

    pub(in crate::gameplay_transport) async fn area_facts(
        &self,
        room: &QualifiedNativeEntryRoom,
        native: &NativeGameplayState,
        areas: &[FactArea],
    ) -> Option<Arc<MonsterTurnFacts>> {
        self.monsters().area_facts(room, native, areas).await
    }

    pub(in crate::gameplay_transport) async fn write_planned_monster_push(
        &self,
        permit: &SpellLanePermit,
        room: &QualifiedNativeEntryRoom,
        native: &NativeGameplayState,
        arg4: (RuntimeScopeRefV1, u64),
        plan: &PlannedMonsterPush,
        facts: &MonsterTurnFacts,
    ) -> bool {
        self.monsters()
            .write_planned_monster_push(permit, room, native, arg4, plan, facts)
            .await
    }

    #[cfg(test)]
    pub(in crate::gameplay_transport) async fn flush_source_casts(
        &self,
        permit: &SpellLanePermit,
        room: &QualifiedNativeEntryRoom,
        native: &NativeGameplayState,
    ) {
        self.monsters()
            .flush_source_casts(permit, room, native)
            .await;
    }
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
