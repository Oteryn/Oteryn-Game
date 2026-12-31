//! LEVELUP-LIVE-1: install a committed level increase into the live actor.
//!
//! The kill settlement marks each Character whose XP award crossed a level boundary. The
//! actor's own vitals cadence then reads the committed cast facts, raises the live maxima and
//! base speed and fills health and mana (Crystal `Player::addExperience`). Without it the actor keeps
//! the admission maxima until it is admitted again.

use crate::domain::CharacterId;
use crate::durability::character_progression::ExperienceCommitOutcome;
use crate::foundation::{ExactActorRef, GameSessionId};
use crate::gameplay_transport::host::{ProgressionHost, ProgressionOwner};
use crate::spell::Vocation;
use crate::spell::cast::CharacterCastFacts;
use oteryn_gameplay_dispatch_core::gameplay_transport::character_progression_binding::level_up_binding_matches;
use oteryn_protocol_oteryn::zones_nologout::ServerMessage;

/// The Character of an award that crossed a level boundary, replayed awards included.
pub fn leveled_character(outcome: &ExperienceCommitOutcome) -> Option<CharacterId> {
    let (ExperienceCommitOutcome::Committed(award)
    | ExperienceCommitOutcome::AlreadyCommitted(award)) = outcome;
    (award.level_after > award.level_before).then_some(award.character_id)
}

/// Crystal data-global/scripts/creaturescripts/others/rookgaard_advance.lua: said at level 8 to
/// a player that has no vocation yet.
pub fn island_advice(facts: &CharacterCastFacts) -> Option<&'static str> {
    (facts.level == 8 && facts.vocation == Vocation::None).then_some(
        "Congratulations! You are ready to leave this island and choose a vocation now. \
         Go see the Oracle over the academy in Rookgaard before you advance to level 10!",
    )
}

#[cfg(any(test, feature = "test-support"))]
pub mod install_pause {
    use std::cell::RefCell;
    use std::sync::Arc;
    use tokio::sync::Notify;

    #[derive(Default)]
    pub struct Pause {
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
    pub fn install() -> Arc<Pause> {
        let pause = Arc::new(Pause::default());
        PAUSE.set(Some(Arc::clone(&pause)));
        pause
    }

    pub async fn after_spell_reconciliation() {
        if let Some(pause) = PAUSE.take() {
            pause.reached.notify_one();
            pause.resume.notified().await;
        }
    }
}

impl<H: ProgressionHost> ProgressionOwner<'_, '_, '_, '_, H> {
    /// A failed read keeps the mark for the next tick. A pending commit or a dead actor waits
    /// too. A stale mark (already installed, or refused) is dropped.
    pub async fn refresh_level_up_vitals(&self, actor: ExactActorRef, session: GameSessionId) {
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
        let Some((facts, character_revision, learns)) =
            self.host.loaded_cast_facts(character).await
        else {
            return;
        };
        // The durable projection is reconciled before the live level becomes observable. A
        // transient store failure keeps the level mark, so the ordinary cadence retries it.
        if learns
            && !self
                .host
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
        #[cfg(any(test, feature = "test-support"))]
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
            // The level is told before the island advice.
            let messages = &self.states.server_messages;
            messages.announce_levels(session, state.trained_levels());
            messages.announce_levels(session, next.trained_levels());
            *state = next;
        }
        if let Some(advice) = advice {
            self.states.server_messages.send_current(session, advice);
        }
        self.states.level_refresh.unmark(character);
    }
}
