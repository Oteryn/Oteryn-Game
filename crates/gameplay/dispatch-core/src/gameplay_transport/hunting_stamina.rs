//! Core part of `gameplay_transport::hunting_stamina`, moved unchanged from `oteryn-gameplay-dispatch`.

use super::actor_spell::ChannelSpellStates;
use crate::durability::character_build::BuildOccurrence;
use crate::foundation::ChannelRuntimeV1;
use crate::foundation::ExactActorRef;
use crate::foundation::GameSessionId;
use oteryn_gameplay_characters::stamina::HuntingClock;
use oteryn_gameplay_characters::stamina::MAX_STAMINA_MINUTES;

#[derive(Debug)]
pub struct LiveStamina {
    pub actor: ExactActorRef,
    pub session: GameSessionId,
    pub minutes: u16,
    pub durable: u16,
    clock: HuntingClock,
    experience_started: bool,
    pub pending_gain: Option<(BuildOccurrence, u16, u16)>,
    pub pending_debit: Option<(BuildOccurrence, u16, u16)>,
}

impl ChannelSpellStates {
    pub fn house_stamina_transfer_ready(
        &self,
        actor: ExactActorRef,
        source: GameSessionId,
        destination: GameSessionId,
    ) -> bool {
        !self
            .hunting_stamina
            .iter()
            .any(|state| state.session == destination)
            && self
                .hunting_stamina
                .iter()
                .filter(|state| state.actor == actor && state.session == source)
                .all(|state| {
                    state.minutes == state.durable
                        && state.pending_gain.is_none()
                        && state.pending_debit.is_none()
                })
    }

    /// Caller retains native runtime/state ownership and has checked the
    /// successor handoff. Keep the exact HuntingClock and Prey activity clock.
    pub fn move_house_stamina(
        &mut self,
        actor: ExactActorRef,
        source: GameSessionId,
        destination: GameSessionId,
    ) {
        for state in &mut self.hunting_stamina {
            if state.actor == actor && state.session == source {
                state.session = destination;
            }
        }
    }

    pub fn load_stamina(
        &mut self,
        runtime: &ChannelRuntimeV1,
        actor: ExactActorRef,
        session: GameSessionId,
        minutes: u16,
    ) {
        self.load_stamina_at(runtime, actor, session, minutes, 0);
    }

    pub fn load_stamina_at(
        &mut self,
        runtime: &ChannelRuntimeV1,
        actor: ExactActorRef,
        session: GameSessionId,
        minutes: u16,
        now: u64,
    ) {
        self.hunting_stamina.retain(|state| {
            runtime
                .player_control_facts(state.actor, state.session)
                .is_ok()
                || runtime
                    .house_player_control_facts(state.actor, state.session)
                    .is_ok()
        });
        if self.get(runtime, actor, session).is_some() {
            self.install_admitted_stamina(actor, session, minutes, now);
        }
    }

    /// Explicit House admission only; no generic Channel gameplay access is widened.
    pub fn load_house_stamina(
        &mut self,
        runtime: &ChannelRuntimeV1,
        actor: ExactActorRef,
        session: GameSessionId,
        fence: crate::durability::item_transfer::CurrentCharacterItemFence,
        minutes: u16,
        now: u64,
    ) -> Option<()> {
        let house = runtime.house_actor_state(actor, session).ok()?;
        if fence.game_session_id != session
            || house.scope != fence.runtime_scope
            || house.generation != fence.scope_ownership_generation
            || house.lease.character_id().as_bytes() != fence.character_id.as_bytes()
            || house.lease.generation() != fence.character_lease_generation
            || !self
                .actors
                .iter()
                .any(|(a, s, _)| *a == actor && *s == session)
        {
            return None;
        }
        self.install_admitted_stamina(actor, session, minutes, now);
        Some(())
    }

    fn install_admitted_stamina(
        &mut self,
        actor: ExactActorRef,
        session: GameSessionId,
        minutes: u16,
        now: u64,
    ) {
        if let Some(state) = self
            .hunting_stamina
            .iter_mut()
            .find(|s| s.actor == actor && s.session == session)
        {
            // Admission settlement may regenerate before the first hunting event.
            // A same-session reconnect must preserve live spending and replay state.
            if !state.experience_started
                && state.pending_gain.is_none()
                && state.pending_debit.is_none()
                && state.minutes == state.durable
            {
                state.minutes = minutes;
                state.durable = minutes;
            }
        } else {
            self.hunting_stamina.push(LiveStamina {
                actor,
                session,
                minutes,
                durable: minutes,
                clock: HuntingClock::new(now),
                experience_started: false,
                pending_gain: None,
                pending_debit: None,
            });
        }
    }

    /// Preview under the same runtime/state guards as the kill XP transaction.
    pub fn stamina_after_experience(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        now: u64,
    ) -> Option<u16> {
        let state = self
            .hunting_stamina
            .iter()
            .find(|s| s.actor == actor && s.session == session)?;
        Some(state.minutes - state.clock.activity(now, state.minutes).0)
    }

    /// Publish only after the XP transaction commits or reconciles. Its original death time
    /// is already behind the new deadline on replay, so retries cannot spend twice.
    pub fn hunting_experience(
        &mut self,
        runtime: &ChannelRuntimeV1,
        actor: ExactActorRef,
        session: GameSessionId,
        now: u64,
    ) {
        if runtime.owner_fence().is_err() || self.get(runtime, actor, session).is_none() {
            return;
        }
        if let Some(state) = self
            .hunting_stamina
            .iter_mut()
            .find(|s| s.actor == actor && s.session == session)
        {
            let (spent, next) = state.clock.activity(now, state.minutes);
            state.minutes -= spent;
            state.clock = next;
            state.experience_started |= spent > 0;
        }
    }

    pub fn live_stamina(&self, actor: ExactActorRef, session: GameSessionId) -> Option<u16> {
        self.hunting_stamina
            .iter()
            .find(|s| s.actor == actor && s.session == session)
            .map(|s| s.minutes)
    }
    pub fn stamina_extension_before(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
    ) -> Option<u16> {
        self.live_stamina(actor, session)
            .filter(|_| !self.stamina_to_flush(actor, session))
    }

    pub fn publish_stamina_extension(
        &mut self,
        runtime: &ChannelRuntimeV1,
        actor: ExactActorRef,
        session: GameSessionId,
        before: u16,
        after: u16,
    ) {
        if runtime.owner_fence().is_err() || self.get(runtime, actor, session).is_none() {
            return;
        }
        if let Some(state) = self.hunting_stamina.iter_mut().find(|state| {
            state.actor == actor && state.session == session && state.durable == before
        }) {
            state.durable = after;
            // Preserve activity accrued after PREPARE, along with the current hunting clock.
            state.minutes = state
                .minutes
                .saturating_add(after - before)
                .min(MAX_STAMINA_MINUTES as u16);
        }
    }

    pub fn gain_resting_stamina(&mut self, actor: ExactActorRef, session: GameSessionId) -> bool {
        let Some(state) = self
            .hunting_stamina
            .iter_mut()
            .find(|state| state.actor == actor && state.session == session)
        else {
            return false;
        };
        let next = state.minutes.saturating_add(1).min(2520);
        let changed = next != state.minutes;
        state.minutes = next;
        changed
    }
    pub fn stamina_to_flush(&self, actor: ExactActorRef, session: GameSessionId) -> bool {
        self.hunting_stamina.iter().any(|s| {
            s.actor == actor
                && s.session == session
                && (s.minutes != s.durable || s.pending_gain.is_some() || s.pending_debit.is_some())
        })
    }
}

impl LiveStamina {
    /// The banked stamina and what hunting left of it, for the list of the Channel. `None` for
    /// another player, and while a write of this stamina is not settled.
    pub fn spent(&self, actor: ExactActorRef, session: GameSessionId) -> Option<(u16, u16)> {
        (self.activity_matches(actor, session) && !self.activity_pending(actor, session))
            .then(|| (self.durable, self.minutes.min(self.durable)))
    }
    /// The list carries the stamina down to `minutes`.
    pub fn bank(&mut self, minutes: u16) {
        self.durable = minutes;
    }
    pub(super) fn activity_matches(&self, actor: ExactActorRef, session: GameSessionId) -> bool {
        self.actor == actor && self.session == session
    }
    pub(super) fn activity_pending(&self, actor: ExactActorRef, session: GameSessionId) -> bool {
        self.activity_matches(actor, session)
            && (self.pending_gain.is_some() || self.pending_debit.is_some())
    }
    pub(super) fn rebind_activity(&mut self, actor: ExactActorRef, session: GameSessionId) {
        self.actor = actor;
        self.session = session;
    }
}
