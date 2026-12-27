//! LEVELUP-LIVE-1: install a committed level increase into the live actor.
//!
//! The kill settlement marks each Character whose XP award crossed a level boundary. The
//! actor's own vitals cadence then reads the committed cast facts, raises the live maxima and
//! base speed and fills health and mana (Crystal `Player::addExperience`). Without it the actor keeps
//! the admission maxima until it is admitted again.
use std::collections::BTreeSet;
use std::sync::Mutex;

use super::ComposedFreshAdmission;
use super::character_progression_binding::level_up_binding_matches;
use super::spell_character_facts::{CastFactsLoad, load_character_cast_facts};
use crate::domain::CharacterId;
use crate::durability::character_progression::ExperienceCommitOutcome;
use crate::foundation::{ExactActorRef, GameSessionId};
use crate::spell::Vocation;
use crate::spell::cast::CharacterCastFacts;
use oteryn_protocol_oteryn::zones_nologout::ServerMessage;

/// The Characters with a committed level increase not yet installed live.
#[derive(Default)]
pub struct LevelRefresh(Mutex<BTreeSet<CharacterId>>);

impl LevelRefresh {
    /// Called while the activity owner holds both scope lanes and the
    /// Character revision. A settled notification follows the live Character.
    pub(super) fn transfer_activity(
        &self,
        destination: &Self,
        character: CharacterId,
    ) -> Result<(), ()> {
        if std::ptr::eq(self, destination) {
            return Ok(());
        }
        let mut source = self.0.lock().map_err(|_| ())?;
        let mut target = destination.0.lock().map_err(|_| ())?;
        if source.contains(&character) {
            target.insert(character);
            source.remove(&character);
        }
        Ok(())
    }

    pub(super) fn mark(&self, characters: impl IntoIterator<Item = CharacterId>) {
        if let Ok(mut marked) = self.0.lock() {
            marked.extend(characters);
        }
    }

    pub(super) fn is_marked(&self, character: CharacterId) -> bool {
        self.0
            .lock()
            .is_ok_and(|marked| marked.contains(&character))
    }

    pub(super) fn unmark(&self, character: CharacterId) {
        if let Ok(mut marked) = self.0.lock() {
            marked.remove(&character);
        }
    }
}

/// The Character of an award that crossed a level boundary, replayed awards included.
pub(super) fn leveled_character(outcome: &ExperienceCommitOutcome) -> Option<CharacterId> {
    let (ExperienceCommitOutcome::Committed(award)
    | ExperienceCommitOutcome::AlreadyCommitted(award)) = outcome;
    (award.level_after > award.level_before).then_some(award.character_id)
}

/// Crystal data-global/scripts/creaturescripts/others/rookgaard_advance.lua: said at level 8 to
/// a player that has no vocation yet.
fn island_advice(facts: &CharacterCastFacts) -> Option<&'static str> {
    (facts.level == 8 && facts.vocation == Vocation::None).then_some(
        "Congratulations! You are ready to leave this island and choose a vocation now. \
         Go see the Oracle over the academy in Rookgaard before you advance to level 10!",
    )
}

impl ComposedFreshAdmission<'_, '_, '_> {
    /// A failed read keeps the mark for the next tick. A pending commit or a dead actor waits
    /// too. A stale mark (already installed, or refused) is dropped.
    pub(super) async fn refresh_level_up_vitals(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
    ) {
        let character = {
            let runtime = self.runtime.lock().await;
            let Ok(lease) = runtime.bound_attacker_lease(actor, session) else {
                return;
            };
            let Ok(character) = CharacterId::from_bytes(*lease.character_id().as_bytes()) else {
                return;
            };
            character
        };
        if !self.states.level_refresh.is_marked(character) || self.states.owes_level(session) {
            return;
        }
        let Ok(Some(binding)) = self.current_quest_fence(session).await else {
            return;
        };
        if binding.character_id != character {
            return;
        }
        // A Character without a vocation has the same maxima to install, but no spells to learn.
        let (facts, character_revision, learns) =
            match load_character_cast_facts(self.root, self.character, character).await {
                CastFactsLoad::Ready {
                    facts,
                    character_revision,
                } => (facts, character_revision, true),
                CastFactsLoad::NoVocation {
                    facts,
                    character_revision,
                } => (facts, character_revision, false),
                CastFactsLoad::Unavailable => return,
            };
        // The durable projection is reconciled before the live level becomes observable. A
        // transient store failure keeps the level mark, so the ordinary cadence retries it.
        if learns
            && !self
                .reconcile_automatic_spells(
                    character,
                    session,
                    character_revision,
                    facts.level,
                    facts.vocation,
                )
                .await
        {
            return;
        }
        #[cfg(test)]
        install_pause::after_spell_reconciliation().await;

        // Keep the Character revision stable from the final durable read through installation.
        // A writer in flight or a superseded snapshot leaves the committed award marked.
        let Some(_revision) = self.revision_sequencer.try_acquire(character) else {
            return;
        };
        let Ok(Some(current)) = self.current_quest_fence(session).await else {
            return;
        };
        if !level_up_binding_matches(binding, character_revision, current) {
            return;
        }
        let runtime = self.runtime.lock().await;
        let mut states = self.states.spell_states.lock().await;
        let Ok(lease) = runtime.bound_attacker_lease(actor, session) else {
            return;
        };
        if lease.character_id().as_bytes() != character.as_bytes()
            || lease.generation() != current.character_lease_generation
            || runtime.binding().runtime_scope() != current.runtime_scope
            || runtime.binding().scope_generation() != current.scope_ownership_generation
            || states.has_pending_spell_commit(actor, session)
            || runtime.actor_spell_reserved(actor)
        {
            return;
        }
        // Damage parked by a lost field receipt installs over exactly the state it captured.
        // Replacing that state first would leave the receipt, and the lane, unresolvable.
        let Some(_lane) = self.spell_lane.try_acquire_unparked() else {
            return;
        };
        let Some(state) = states.get(&runtime, actor, session) else {
            return;
        };
        if state.health == 0 {
            return;
        }
        let next = (facts.level > state.facts.level)
            .then(|| state.after_level_up(facts))
            .flatten();
        let advice = next
            .as_ref()
            .and_then(|_| island_advice(&facts))
            .map(|text| ServerMessage::Advance(text.to_owned()));
        if let Some(next) = next
            && let Some(state) = states.get_mut(&runtime, actor, session)
        {
            *state = next;
        }
        if let Some(advice) = advice {
            self.states.server_messages.send_current(session, advice);
        }
        self.states.level_refresh.unmark(character);
    }
}

#[cfg(test)]
pub(super) mod install_pause {
    use std::cell::RefCell;
    use std::sync::Arc;
    use tokio::sync::Notify;

    #[derive(Default)]
    pub(crate) struct Pause {
        pub reached: Notify,
        pub resume: Notify,
    }

    thread_local! {
        static PAUSE: RefCell<Option<Arc<Pause>>> = const { RefCell::new(None) };
    }

    #[allow(
        dead_code,
        reason = "the level-up cases are mounted in only one PG shard"
    )]
    pub(crate) fn install() -> Arc<Pause> {
        let pause = Arc::new(Pause::default());
        PAUSE.set(Some(Arc::clone(&pause)));
        pause
    }

    pub(super) async fn after_spell_reconciliation() {
        if let Some(pause) = PAUSE.take() {
            pause.reached.notify_one();
            pause.resume.notified().await;
        }
    }
}

#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
mod tests {
    #![allow(clippy::expect_used)]

    use super::*;

    #[test]
    fn the_oracle_is_named_once_and_only_without_a_vocation() {
        let facts = |vocation, level| CharacterCastFacts {
            vocation,
            level,
            magic_level: 0,
            max_health: 185,
            max_mana: 90,
            max_soul: 100,
        };
        let advice = island_advice(&facts(Vocation::None, 8)).expect("advice");
        assert!(advice.ends_with("in Rookgaard before you advance to level 10!"));
        assert!(!advice.contains("  "));
        assert!(island_advice(&facts(Vocation::None, 7)).is_none());
        assert!(island_advice(&facts(Vocation::None, 9)).is_none());
        assert!(island_advice(&facts(Vocation::Knight, 8)).is_none());
    }

    #[test]
    fn marks_dedupe_and_unmark_exactly_one_character() {
        let refresh = LevelRefresh::default();
        let id = |last| {
            let mut bytes = [0x11; 16];
            bytes[6] = 0x70;
            bytes[8] = 0x80;
            bytes[15] = last;
            CharacterId::from_bytes(bytes).expect("UUIDv7")
        };
        let (a, b) = (id(1), id(2));
        refresh.mark([a, a, b]);
        refresh.unmark(a);
        assert!(!refresh.is_marked(a));
        assert!(refresh.is_marked(b));
    }

    #[test]
    fn activity_refresh_moves_only_its_character_and_retry_keeps_new_destination_work()
    -> Result<(), String> {
        let character = |last| {
            let mut bytes = [0x11; 16];
            bytes[6] = 0x70;
            bytes[8] = 0x80;
            bytes[15] = last;
            CharacterId::from_bytes(bytes).map_err(|error| format!("{error:?}"))
        };
        let (a, b, c) = (character(1)?, character(2)?, character(3)?);
        let source = LevelRefresh::default();
        let destination = LevelRefresh::default();
        source.mark([a, b]);
        destination.mark([c]);
        source
            .transfer_activity(&destination, a)
            .map_err(|_| "move refresh")?;
        assert!(!source.is_marked(a));
        assert!(source.is_marked(b));
        assert!(destination.is_marked(a));
        assert!(destination.is_marked(c));
        destination.unmark(a);
        source
            .transfer_activity(&destination, a)
            .map_err(|_| "retry refresh")?;
        assert!(
            !destination.is_marked(a),
            "a consumed source notification is not reissued"
        );
        destination.mark([a]);
        source
            .transfer_activity(&destination, a)
            .map_err(|_| "retry after newer mark")?;
        assert!(destination.is_marked(a));
        Ok(())
    }
}
