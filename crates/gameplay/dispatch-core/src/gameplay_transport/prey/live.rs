//! Core part of `gameplay_transport::prey::live`, moved unchanged from `oteryn-gameplay-dispatch`.

use super::super::task_board::host::AdmittedSession;
use super::super::task_board::host::ChannelSpellStates;
use super::*;
use crate::durability::prey::PreyCheckpoint;
use crate::durability::prey::PreyCheckpointBatch;
use crate::foundation::ChannelRuntimeV1;
use crate::foundation::ExactActorRef;
use crate::foundation::GameSessionId;
use oteryn_gameplay_characters::stamina::HuntingActivityClock;
use oteryn_gameplay_progression::prey::difficulty::PreyActivityKind;
use oteryn_gameplay_progression::prey::difficulty::PreyDefenseMode;

#[derive(Debug, Default, Clone, Copy)]
pub struct SlotActivity {
    clock: HuntingActivityClock,
    spent: u32,
    expired_at: Option<u64>,
}

/// A committed combat fact. The caller supplies the canonical race from its current
/// creature snapshot; client commands never supply activity or semantic time.
pub struct PreyActivity<'a> {
    pub creature: &'a str,
    pub kind: PreyActivityKind,
    pub now: u64,
}

#[derive(Debug)]
pub struct LivePrey {
    pub actor: ExactActorRef,
    pub session: GameSessionId,
    pub reply: wire::Reply,
    pub permanent: [bool; 3],
    pub activity: [SlotActivity; 3],
    pub defense_mode: PreyDefenseMode,
    pub pending: Vec<PreyCheckpointBatch>,
}

impl ChannelSpellStates {
    pub(in crate::gameplay_transport) fn house_prey_transfer_ready(
        &self,
        actor: ExactActorRef,
        source: GameSessionId,
        destination: GameSessionId,
    ) -> bool {
        !self.prey.iter().any(|state| state.session == destination)
            && self
                .prey
                .iter()
                .filter(|state| state.actor == actor && state.session == source)
                .all(|state| !state.has_spending() && state.pending.is_empty())
    }

    /// Preserve the same selected slots and clocks after the real native
    /// handoff; only the session lookup changes. Pending native writes must
    /// have settled under their original source before the handoff starts.
    pub(in crate::gameplay_transport) fn move_house_prey(
        &mut self,
        actor: ExactActorRef,
        source: GameSessionId,
        destination: GameSessionId,
    ) {
        for state in &mut self.prey {
            if state.actor == actor && state.session == source {
                state.session = destination;
            }
        }
        for entry in &mut self.prey_deferred {
            if entry.runtime_actor == Some(actor) && entry.game_session_id == source {
                entry.game_session_id = destination;
            }
        }
    }

    /// Remember an admitted session whose Prey is not loaded. Installing the actor's Prey
    /// ends it.
    pub fn defer_prey(&mut self, admitted: AdmittedSession) {
        self.prey_deferred
            .retain(|entry| entry.runtime_actor != admitted.runtime_actor);
        self.prey_deferred.push(admitted);
    }

    pub fn prey_is_deferred(&self, session: GameSessionId) -> bool {
        self.prey_deferred
            .iter()
            .any(|entry| entry.game_session_id == session)
    }

    /// Whether combat has no slots of this session and a later attempt of the load gives them.
    pub fn prey_is_late(&self, session: GameSessionId) -> bool {
        self.prey_deferred
            .iter()
            .any(|entry| entry.game_session_id == session)
            && !self.prey.iter().any(|prey| prey.session == session)
    }

    /// The next deferred session that still controls its actor. It goes to the back, so one
    /// that keeps failing never holds up the others.
    pub fn next_deferred_prey(&mut self, runtime: &ChannelRuntimeV1) -> Option<AdmittedSession> {
        self.prey_deferred.retain(|entry| {
            entry.runtime_actor.is_some_and(|actor| {
                runtime
                    .player_control_facts(actor, entry.game_session_id)
                    .is_ok()
                    || runtime
                        .house_player_control_facts(actor, entry.game_session_id)
                        .is_ok()
            })
        });
        let next = *self.prey_deferred.first()?;
        self.prey_deferred.rotate_left(1);
        Some(next)
    }

    pub fn clear_prey(&mut self, session: GameSessionId) {
        self.prey.retain(|p| p.session != session);
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn house_prey_transfer_observation(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
    ) -> Option<(Vec<u8>, [bool; 3], u32, bool)> {
        let state = self
            .prey
            .iter()
            .find(|state| state.actor == actor && state.session == session)?;
        Some((
            wire::encode_reply(&state.reply).ok()?,
            state.permanent,
            state.activity.iter().map(|activity| activity.spent).sum(),
            !state.pending.is_empty(),
        ))
    }

    pub fn load_prey(
        &mut self,
        runtime: &ChannelRuntimeV1,
        actor: ExactActorRef,
        session: GameSessionId,
        reply: wire::Reply,
        permanent: [bool; 3],
        defense_mode: PreyDefenseMode,
    ) {
        self.prey.retain(|p| {
            runtime.player_control_facts(p.actor, p.session).is_ok()
                || runtime
                    .house_player_control_facts(p.actor, p.session)
                    .is_ok()
        });
        if self.get(runtime, actor, session).is_none() {
            return;
        }
        self.install_admitted_prey(actor, session, reply, permanent, defense_mode);
    }

    /// Only data prepared by the real source admission is installed here.
    /// House combat/Prey commands retain their existing unsupported gates.
    #[allow(
        clippy::too_many_arguments,
        reason = "House admission also requires its current inventory fence alongside the configured Prey defense mode"
    )]
    pub fn load_house_prey(
        &mut self,
        runtime: &ChannelRuntimeV1,
        actor: ExactActorRef,
        session: GameSessionId,
        fence: crate::durability::item_transfer::CurrentCharacterItemFence,
        reply: wire::Reply,
        permanent: [bool; 3],
        defense_mode: PreyDefenseMode,
    ) -> Option<()> {
        self.house_state_mut(runtime, actor, session, fence)?;
        self.prey.retain(|p| {
            runtime.player_control_facts(p.actor, p.session).is_ok()
                || runtime
                    .house_player_control_facts(p.actor, p.session)
                    .is_ok()
        });
        self.install_admitted_prey(actor, session, reply, permanent, defense_mode);
        Some(())
    }

    fn install_admitted_prey(
        &mut self,
        actor: ExactActorRef,
        session: GameSessionId,
        reply: wire::Reply,
        permanent: [bool; 3],
        defense_mode: PreyDefenseMode,
    ) {
        self.prey_deferred
            .retain(|entry| entry.runtime_actor != Some(actor));
        if let Some(p) = self
            .prey
            .iter_mut()
            .find(|p| p.actor == actor && p.session == session)
        {
            if !p.has_spending() && p.pending.is_empty() {
                p.install(reply, permanent, defense_mode);
            }
        } else {
            self.prey.push(LivePrey {
                actor,
                session,
                reply,
                permanent,
                activity: [SlotActivity::default(); 3],
                defense_mode,
                pending: Vec::new(),
            });
        }
    }
    pub fn prey_activity(
        &mut self,
        runtime: &ChannelRuntimeV1,
        actor: ExactActorRef,
        session: GameSessionId,
        event: PreyActivity<'_>,
    ) {
        if runtime.owner_fence().is_err() || self.get(runtime, actor, session).is_none() {
            return;
        }
        let premium = self
            .get(runtime, actor, session)
            .is_some_and(|state| state.hunting_premium_current(event.now));
        if let Some(p) = self
            .prey
            .iter_mut()
            .find(|p| p.actor == actor && p.session == session)
        {
            p.record_activity(event, premium);
        }
    }

    /// Snapshot the active chosen race for the principal's durable kill descendant.
    pub fn prey_kill_checkpoint(
        &self,
        runtime: &ChannelRuntimeV1,
        actor: ExactActorRef,
        session: GameSessionId,
        creature: &str,
        now: u64,
    ) -> Option<PreyCheckpoint> {
        runtime.player_control_facts(actor, session).ok()?;
        let premium = self
            .get(runtime, actor, session)
            .is_some_and(|state| state.hunting_premium_current(now));
        let live = self
            .prey
            .iter()
            .find(|p| p.actor == actor && p.session == session)?;
        live.kill_checkpoint(creature, now, premium)
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn swap_prey_selection_for_test(
        &mut self,
        session: GameSessionId,
        slot: u8,
        creature: &mut String,
    ) -> Option<()> {
        let prey = self.prey.iter_mut().find(|prey| prey.session == session)?;
        let selected = prey
            .reply
            .slots
            .iter_mut()
            .find(|entry| entry.slot == slot)?;
        std::mem::swap(&mut selected.selected, creature);
        Some(())
    }

    pub fn prey_percent(
        &self,
        runtime: &ChannelRuntimeV1,
        actor: ExactActorRef,
        session: GameSessionId,
        creature: &str,
        kind: u8,
        now: u64,
    ) -> u8 {
        if runtime.player_control_facts(actor, session).is_err() {
            return 0;
        }
        let premium = self
            .get(runtime, actor, session)
            .is_some_and(|s| s.hunting_premium_current(now));
        self.prey
            .iter()
            .find(|p| p.actor == actor && p.session == session && p.pending.is_empty())
            .and_then(|p| {
                p.reply.slots.iter().find(|s| {
                    (s.slot != 2 || p.permanent[1] || premium)
                        && s.state == 2
                        && s.hunting_seconds > 0
                        && s.selected == creature
                        && s.bonus == kind
                        && s.slot
                            .checked_sub(1)
                            .and_then(|i| p.activity.get(usize::from(i)))
                            .is_some_and(|activity| activity.spent < 300)
                })
            })
            .map_or(0, |s| s.percent)
    }
}

impl LivePrey {
    pub fn request_checkpoints(&self) -> Option<Vec<PreyCheckpointBatch>> {
        let mut pending = self.pending.clone();
        if !self.has_spending() {
            return Some(pending);
        }
        // A retained occurrence may already be durable. Preserve its exact sample and
        // give only the activity collected since then a new occurrence.
        let mut remaining = self.checkpoints();
        for delta in pending.iter().flat_map(|(_, sample)| sample) {
            if let Some(live) = remaining.iter_mut().find(|live| {
                live.slot == delta.slot && live.selection_epoch == delta.selection_epoch
            }) {
                live.seconds = live.seconds.saturating_sub(delta.seconds);
            }
        }
        remaining.retain(|delta| delta.seconds != 0);
        if !remaining.is_empty() {
            let mut occurrence = super::super::task_board::host::SecureIdentifiers::random::<16>()?;
            occurrence[6] = (occurrence[6] & 15) | 0x70;
            occurrence[8] = (occurrence[8] & 63) | 0x80;
            pending.push((occurrence, remaining));
        }
        Some(pending)
    }

    pub fn apply_checkpoint(
        &mut self,
        checkpoints: &[PreyCheckpointBatch],
        reply: wire::Reply,
        permanent: [bool; 3],
    ) {
        for checkpoint in checkpoints.iter().flat_map(|(_, sample)| sample) {
            if let Some(activity) = checkpoint
                .slot
                .checked_sub(1)
                .and_then(|index| self.activity.get_mut(usize::from(index)))
            {
                activity.spent = activity.spent.saturating_sub(checkpoint.seconds);
            }
        }
        let retained = self.pending.len().min(checkpoints.len());
        self.pending.drain(..retained);
        self.install(reply, permanent, self.defense_mode);
        // Activity received during the database turn belongs to the next checkpoint.
        for slot in &mut self.reply.slots {
            if slot.state == 2
                && let Some(activity) = slot
                    .slot
                    .checked_sub(1)
                    .and_then(|index| self.activity.get_mut(usize::from(index)))
            {
                slot.hunting_seconds = slot.hunting_seconds.saturating_sub(activity.spent);
            }
        }
    }

    pub fn kill_checkpoint(
        &self,
        creature: &str,
        now: u64,
        premium: bool,
    ) -> Option<PreyCheckpoint> {
        let slot = self.reply.slots.iter().find(|slot| {
            let at_expiry = slot
                .slot
                .checked_sub(1)
                .and_then(|index| self.activity.get(usize::from(index)))
                .and_then(|activity| activity.expired_at)
                .is_some_and(|expired| now <= expired);
            slot.state == 2
                && slot.selected == creature
                && (slot.hunting_seconds > 0 || at_expiry)
                && (slot.slot != 2 || self.permanent[1] || premium)
        })?;
        Some(PreyCheckpoint {
            slot: slot.slot,
            creature: slot.selected.clone(),
            selection_epoch: slot.selection_epoch,
            seconds: 0,
            kills: 1,
            loot_gold: 0,
        })
    }

    pub fn has_spending(&self) -> bool {
        self.activity.iter().any(|activity| activity.spent > 0)
    }

    pub fn install(
        &mut self,
        reply: wire::Reply,
        permanent: [bool; 3],
        defense_mode: PreyDefenseMode,
    ) {
        for slot in &reply.slots {
            let unchanged = self.reply.slots.iter().any(|previous| {
                previous.slot == slot.slot
                    && previous.selection_epoch == slot.selection_epoch
                    && previous.selected == slot.selected
                    && previous.bonus == slot.bonus
            });
            if !unchanged
                && let Some(activity) = slot
                    .slot
                    .checked_sub(1)
                    .and_then(|index| self.activity.get_mut(usize::from(index)))
            {
                *activity = SlotActivity::default();
            }
        }
        self.reply = reply;
        self.permanent = permanent;
        self.defense_mode = defense_mode;
    }

    pub fn record_activity(&mut self, event: PreyActivity<'_>, premium: bool) {
        for slot in &mut self.reply.slots {
            if slot.state != 2
                || slot.hunting_seconds == 0
                || slot.selected != event.creature
                || (slot.slot == 2 && !self.permanent[1] && !premium)
                || !self.defense_mode.consumes(slot.bonus, event.kind)
            {
                continue;
            }
            let Some(activity) = slot
                .slot
                .checked_sub(1)
                .and_then(|index| self.activity.get_mut(usize::from(index)))
            else {
                continue;
            };
            // PREY-DIFF (2026-11-01): each selected race has the existing minute clock.
            // An unrelated race never refreshes it; idle and stale facts never catch up.
            let (minutes, next) = activity.clock.activity(event.now, u16::MAX);
            activity.clock = next;
            let seconds = (u32::from(minutes) * 60).min(slot.hunting_seconds);
            activity.spent += seconds;
            slot.hunting_seconds -= seconds;
            if seconds > 0 && slot.hunting_seconds == 0 {
                activity.expired_at = Some(event.now);
            }
        }
    }

    pub fn checkpoints(&self) -> Vec<PreyCheckpoint> {
        self.reply
            .slots
            .iter()
            .filter_map(|slot| {
                let activity = self.activity.get(usize::from(slot.slot.checked_sub(1)?))?;
                (activity.spent > 0).then(|| PreyCheckpoint {
                    slot: slot.slot,
                    creature: slot.selected.clone(),
                    selection_epoch: slot.selection_epoch,
                    seconds: activity.spent,
                    kills: 0,
                    loot_gold: 0,
                })
            })
            .collect()
    }

    pub(in crate::gameplay_transport) fn activity_matches(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
    ) -> bool {
        self.actor == actor && self.session == session
    }
    pub(in crate::gameplay_transport) fn activity_pending(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
    ) -> bool {
        self.activity_matches(actor, session) && !self.pending.is_empty()
    }
    pub(in crate::gameplay_transport) fn rebind_activity(
        &mut self,
        actor: ExactActorRef,
        session: GameSessionId,
    ) {
        self.actor = actor;
        self.session = session;
    }
}
