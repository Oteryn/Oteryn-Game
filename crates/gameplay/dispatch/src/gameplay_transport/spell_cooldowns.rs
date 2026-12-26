//! Own-actor cooldowns captured at the state installation boundary.
use super::actor_spell::{ActorVitals, ChannelSpellStates};
use super::connection::AdmittedSession;
use crate::durability::item_transfer::CurrentCharacterItemFence;
use crate::foundation::{ChannelRuntimeV1, ExactActorRef, GameSessionId};
use crate::spell::{Cooldowns, SpellBook, cast::PlayerSpellState};
use oteryn_protocol_oteryn::presentation as wire;
use std::collections::{BTreeMap, BTreeSet};
use std::future::{Future, poll_fn};
use std::sync::{Arc, Mutex, OnceLock, Weak};
use std::task::Poll;
use tokio::sync::{Notify, futures::OwnedNotified};

pub(super) use oteryn_gameplay_dispatch_core::gameplay_transport::spell_cooldowns::PausedTransportViews;

type Key = (wire::ActorCooldownKind, u32);

#[cfg(test)]
tokio::task_local! {
    pub(super) static TEST_PUBLICATION_DELAY_US: Arc<std::sync::atomic::AtomicU64>;
}
/// The command and semantic owner clock of a committed cooldown change.
#[derive(Debug, Clone, Copy)]
pub(super) struct CooldownCommit {
    pub(super) command_id: u64,
    pub(super) clock_us: u64,
}

pub type Vitals = (u64, ActorVitals);
pub type JoinVitals = (Option<Vitals>, Option<CooldownFeed>);

/// One transport's receipt mailbox. The owner coalesces changes by catalogue key,
/// so a stalled connection cannot grow an unbounded queue.
#[derive(Debug)]
pub struct CooldownFeed {
    snapshot: BTreeMap<Key, u64>,
    pending: Arc<Mutex<Option<CommittedCooldowns>>>,
    connection_generation: u64,
    pub(super) game_session_id: GameSessionId,
    recovery: Arc<RecoveringTransportViews>,
}

/// Shared by the retained actor's views and its transport mailbox. The lock
/// covers only local checks and updates, so a database wait is session-local.
#[derive(Debug, Default)]
pub(super) struct RecoveringTransportViews {
    state: Mutex<TransportViewState>,
    changed: Arc<Notify>,
}

#[derive(Debug, Default)]
struct TransportViewState {
    paused: Vec<Arc<PausedTransportViews>>,
    generation_floor: u64,
    retired: bool,
    #[cfg(test)]
    pause_after_write: bool,
}

impl RecoveringTransportViews {
    fn state(&self) -> std::sync::MutexGuard<'_, TransportViewState> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub(super) fn retire(&self) {
        self.state().retired = true;
        self.changed.notify_waiters();
    }

    fn wait_for_decision(&self, generation: u64) -> Option<OwnedNotified> {
        // Register under the same lock used to clear a pause so rollback cannot
        // race the waiter between its check and registration.
        self.state()
            .paused
            .iter()
            .any(|paused| paused.0 == generation)
            .then(|| self.changed.clone().notified_owned())
    }
}

/// A snapshot may keep its partially written frame across a refused recovery.
#[derive(Default)]
pub struct JoinSnapshotFence(Option<(Arc<RecoveringTransportViews>, u64)>);

impl JoinSnapshotFence {
    /// A fence over a fresh recovery view that pauses its own generation in the same
    /// locked poll that completes the fenced write, the tightest point a pause can land.
    #[cfg(test)]
    pub(in crate::gameplay_transport) fn pausing_after_write(generation: u64) -> Self {
        let recovery = Arc::<RecoveringTransportViews>::default();
        recovery.state().pause_after_write = true;
        Self(Some((recovery, generation)))
    }

    pub(super) async fn publish<T>(&self, write: impl Future<Output = T>) -> Option<T> {
        let Some((recovery, generation)) = &self.0 else {
            return Some(write.await);
        };
        let mut write = std::pin::pin!(write);
        loop {
            let changed = recovery.changed.notified();
            let step = poll_fn(|cx| {
                // Serialize each socket poll with the recovery pause and replacement.
                // A pending write releases the lock, but cannot resume after replacement.
                #[cfg_attr(not(test), allow(unused_mut))]
                let mut state = recovery.state();
                if state.retired || state.generation_floor > *generation {
                    Poll::Ready(None)
                } else if state.paused.iter().any(|pause| pause.0 == *generation) {
                    Poll::Pending
                } else {
                    let step = write.as_mut().poll(cx).map(Some);
                    #[cfg(test)]
                    if step.is_ready() && std::mem::take(&mut state.pause_after_write) {
                        state
                            .paused
                            .push(Arc::new(PausedTransportViews(*generation)));
                    }
                    step
                }
            });
            tokio::select! {
                biased;
                () = changed => {}
                result = step => return result,
            }
        }
    }
}

#[derive(Debug, Default)]
pub(super) struct CommittedCooldowns {
    // Keep provenance per slot so coalesced changes retain their own command.
    pub(super) commits: BTreeMap<Key, CooldownCommit>,
    pub(super) deadlines: Option<BTreeMap<Key, u64>>,
    pub(super) started: BTreeSet<Key>,
    pub(super) rescued: Option<Vitals>,
}

#[derive(Debug)]
pub(super) struct Subscriber {
    fence: CurrentCharacterItemFence,
    spell_indices: BTreeMap<String, u32>,
    pending: Weak<Mutex<Option<CommittedCooldowns>>>,
    sparse: bool,
    recovery: Arc<RecoveringTransportViews>,
}

impl CooldownFeed {
    pub(super) async fn take_snapshot(&mut self) -> Option<BTreeMap<Key, u64>> {
        loop {
            let decision = {
                let recovery = self.recovery.state();
                let pending = self.pending.lock().unwrap_or_else(|e| e.into_inner());
                pending.as_ref()?;
                if !recovery
                    .paused
                    .iter()
                    .any(|paused| paused.0 == self.connection_generation)
                {
                    return Some(std::mem::take(&mut self.snapshot));
                }
                self.recovery.changed.clone().notified_owned()
            };
            decision.await;
        }
    }

    pub(super) fn take(
        &self,
        connection_generation: u64,
        cast_revision: Option<u64>,
    ) -> Option<CommittedCooldowns> {
        if self.connection_generation != connection_generation {
            return None;
        }
        let recovery = self.recovery.state();
        if recovery
            .paused
            .iter()
            .any(|paused| paused.0 == connection_generation)
        {
            return None;
        }
        let mut mailbox = self.pending.lock().unwrap_or_else(|e| e.into_inner());
        let pending = mailbox.as_mut()?;
        // A rescue at or after the paid cast can satisfy its post-result
        // vitals requirement. Leave the whole receipt for the spell follow-up.
        if let Some(cast_revision) = cast_revision
            && pending
                .rescued
                .is_some_and(|(revision, _)| revision >= cast_revision)
        {
            return None;
        }
        Some(std::mem::take(pending))
    }
}

impl Subscriber {
    fn invalidate(&self) {
        if let Some(mailbox) = self.pending.upgrade() {
            *mailbox.lock().unwrap_or_else(|e| e.into_inner()) = None;
            self.recovery.changed.notify_waiters();
        }
    }

    fn keys(&self, cooldowns: &Cooldowns) -> BTreeMap<Key, u64> {
        static GROUPS: OnceLock<Vec<String>> = OnceLock::new();
        let groups = GROUPS.get_or_init(|| {
            let value: serde_json::Value = serde_json::from_str(include_str!(
                "../../../../../tools/content-schema/spell-authoring/cooldown-groups.json"
            ))
            .unwrap_or_default();
            value["groups"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|group| group["key"].as_str().map(str::to_owned))
                .collect()
        });
        cooldowns
            .spells
            .iter()
            .filter_map(|(key, expiry)| {
                Some((
                    (
                        wire::ActorCooldownKind::Spell,
                        *self.spell_indices.get(key)?,
                    ),
                    expiry.get(),
                ))
            })
            .chain(cooldowns.groups.iter().filter_map(|(key, expiry)| {
                let ordinal = groups.iter().position(|known| known == key)? + 1;
                Some((
                    (wire::ActorCooldownKind::Group, u32::try_from(ordinal).ok()?),
                    expiry.get(),
                ))
            }))
            .collect()
    }
}

/// The connection's admission fence is compared with independent runtime custody.
fn current(
    runtime: &ChannelRuntimeV1,
    actor: ExactActorRef,
    fence: CurrentCharacterItemFence,
) -> bool {
    let session = fence.game_session_id;
    runtime.owner_fence().is_ok()
        && if let Ok(house) = runtime.house_actor_state(actor, session) {
            house.scope == fence.runtime_scope
                && house.generation == fence.scope_ownership_generation
                && house.lease.character_id().as_bytes() == fence.character_id.as_bytes()
                && house.lease.generation() == fence.character_lease_generation
                && runtime
                    .house_player_control_facts(actor, session)
                    .is_ok_and(|facts| facts.control_loss.is_none())
        } else {
            let binding = runtime.binding();
            binding.runtime_scope() == fence.runtime_scope
                && binding.scope_generation() == fence.scope_ownership_generation
                && runtime
                    .bound_attacker_lease(actor, session)
                    .is_ok_and(|lease| {
                        lease.character_id().as_bytes() == fence.character_id.as_bytes()
                            && lease.generation() == fence.character_lease_generation
                    })
                && runtime
                    .player_control_facts(actor, session)
                    .is_ok_and(|facts| facts.control_loss.is_none())
        }
}

impl ChannelSpellStates {
    fn transport_recovery(
        &mut self,
        actor: ExactActorRef,
        session: GameSessionId,
    ) -> Arc<RecoveringTransportViews> {
        let (held_actor, recovery) = self
            .recovering_transports
            .entry(session)
            .or_insert_with(|| (actor, Arc::default()));
        if *held_actor != actor {
            recovery.retire();
            *held_actor = actor;
            *recovery = Arc::default();
        }
        recovery.clone()
    }

    pub(super) fn join_snapshot_fence(
        &mut self,
        actor: ExactActorRef,
        session: GameSessionId,
        generation: u64,
    ) -> JoinSnapshotFence {
        JoinSnapshotFence(Some((self.transport_recovery(actor, session), generation)))
    }

    pub(super) fn pause_transport_views(
        &mut self,
        actor: ExactActorRef,
        session: GameSessionId,
    ) -> Arc<PausedTransportViews> {
        let paused = Arc::new(PausedTransportViews(
            self.cooldown_transport_generation(actor, session),
        ));
        let recovery = self.transport_recovery(actor, session);
        recovery.state().paused.push(paused.clone());
        recovery.changed.notify_waiters();
        paused
    }

    pub(super) fn resolve_transport_views(
        &mut self,
        actor: ExactActorRef,
        session: GameSessionId,
        resolved: &Arc<PausedTransportViews>,
        generation: Option<u64>,
    ) {
        if let Some(generation) = generation
            && generation > self.cooldown_transport_generation(actor, session)
        {
            self.replace_cooldown_transport(actor, session, generation);
        }
        if let Some((held_actor, recovery)) = self.recovering_transports.get(&session)
            && *held_actor == actor
        {
            recovery.state().paused.retain(|paused| {
                !Arc::ptr_eq(paused, resolved)
                    && generation.is_none_or(|current| paused.0 >= current)
            });
            recovery.changed.notify_waiters();
        }
    }

    pub(super) fn replace_cooldown_transport(
        &mut self,
        actor: ExactActorRef,
        session: GameSessionId,
        generation: u64,
    ) {
        let key = actor.placement_identity();
        if self
            .cooldown_generations
            .get(&key)
            .is_some_and(|(held_actor, held_session, current)| {
                *held_actor == actor && *held_session == session && *current >= generation
            })
        {
            // A durable recovery receipt can replay for the same transport.
            return;
        }
        if let Some((held_actor, recovery)) = self.recovering_transports.get(&session) {
            if *held_actor == actor {
                recovery.state().generation_floor = generation;
                recovery.changed.notify_waiters();
            } else {
                recovery.retire();
            }
        }
        self.cooldown_generations
            .insert(key, (actor, session, generation));
        if let Some(subscriber) = self.cooldown_subscribers.remove(&key) {
            subscriber.invalidate();
        }
    }

    pub(super) fn current_cooldown_transport(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        generation: u64,
    ) -> bool {
        generation == self.cooldown_transport_generation(actor, session)
            && !self
                .recovering_transports
                .get(&session)
                .is_some_and(|(held_actor, recovery)| {
                    *held_actor == actor
                        && recovery
                            .state()
                            .paused
                            .iter()
                            .any(|paused| paused.0 == generation)
                })
    }

    pub(super) fn transport_view_pause(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        generation: u64,
    ) -> Option<OwnedNotified> {
        let (held_actor, recovery) = self.recovering_transports.get(&session)?;
        if *held_actor != actor {
            return None;
        }
        recovery.wait_for_decision(generation)
    }

    pub(super) fn cooldown_transport_generation(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
    ) -> u64 {
        self.cooldown_generations
            .get(&actor.placement_identity())
            .filter(|(held_actor, held_session, _)| {
                *held_actor == actor && *held_session == session
            })
            .map_or(
                super::connection::SessionContinuity::FRESH.connection_generation,
                |(_, _, generation)| *generation,
            )
    }

    pub(super) fn subscribe_cooldowns(
        &mut self,
        runtime: &ChannelRuntimeV1,
        actor: ExactActorRef,
        admitted: AdmittedSession,
        book: &SpellBook,
    ) -> Option<CooldownFeed> {
        let fence = admitted.item_fence?;
        let session = admitted.game_session_id;
        if !admitted
            .continuity
            .selected_capabilities
            .contains(wire::CAPABILITY_PRESENTATION_V1)
            || fence.game_session_id != session
            || fence.connection_generation.get() != admitted.continuity.connection_generation
            || !self.current_cooldown_transport(actor, session, fence.connection_generation.get())
            || !current(runtime, actor, fence)
        {
            return None;
        }
        let recovery = self.transport_recovery(actor, session);
        let state = if runtime.house_actor_state(actor, session).is_ok() {
            self.house_spell_state(runtime, actor, session, fence)?
        } else {
            self.get(runtime, actor, session)?
        };
        let pending = Arc::new(Mutex::new(Some(CommittedCooldowns::default())));
        let subscriber = Subscriber {
            recovery: recovery.clone(),
            fence,
            spell_indices: (1..=u32::try_from(book.source_len()).ok()?)
                .filter_map(std::num::NonZeroU32::new)
                .filter_map(|index| {
                    let (spell, _) = book.source_indexed(index)?;
                    Some((spell.key.clone(), index.get()))
                })
                .collect(),
            pending: Arc::downgrade(&pending),
            sparse: admitted
                .continuity
                .selected_capabilities
                .contains(wire::CAPABILITY_ACTOR_COOLDOWN_DELTAS_V1),
        };
        let snapshot = subscriber.keys(&state.cooldowns);
        let key = actor.placement_identity();
        self.cooldown_subscribers
            .retain(|_, subscriber| subscriber.pending.strong_count() != 0);
        if self.cooldown_subscribers.get(&key).is_some_and(|existing| {
            existing.fence.game_session_id == session
                && existing.fence.connection_generation >= fence.connection_generation
        }) {
            return None;
        }
        if let Some(displaced) = self.cooldown_subscribers.insert(key, subscriber) {
            displaced.invalidate();
        }
        Some(CooldownFeed {
            snapshot,
            pending,
            connection_generation: fence.connection_generation.get(),
            game_session_id: session,
            recovery,
        })
    }

    pub(super) fn committed_cooldowns(
        &self,
        runtime: &ChannelRuntimeV1,
        actor: ExactActorRef,
        session: GameSessionId,
        before: &PlayerSpellState,
        after: &PlayerSpellState,
        commit: Option<CooldownCommit>,
    ) {
        after.sync_timed_equipment_life(before);
        let activation = after.wheel_gift_activation();
        let rescued = activation
            .filter(|value| Some(*value) != before.wheel_gift_activation())
            .map(|_| (after.revision(), after.vitals()));
        self.record_cooldown_changes(
            runtime,
            actor,
            session,
            &before.cooldowns,
            &after.cooldowns,
            rescued,
            commit,
        );
    }

    #[allow(
        clippy::too_many_arguments,
        reason = "Keep the cooldown change and its provenance in one mailbox update"
    )]
    pub(super) fn record_cooldown_changes(
        &self,
        runtime: &ChannelRuntimeV1,
        actor: ExactActorRef,
        session: GameSessionId,
        before: &Cooldowns,
        after: &Cooldowns,
        rescued: Option<Vitals>,
        commit: Option<CooldownCommit>,
    ) {
        if before == after {
            return;
        }
        let Some(subscriber) = self.cooldown_subscribers.get(&actor.placement_identity()) else {
            return;
        };
        if subscriber.fence.game_session_id != session
            || !self.current_cooldown_transport(
                actor,
                session,
                subscriber.fence.connection_generation.get(),
            )
            || !current(runtime, actor, subscriber.fence)
        {
            return;
        }
        let Some(pending) = subscriber.pending.upgrade() else {
            return;
        };
        let before = subscriber.keys(before);
        let after = subscriber.keys(after);
        let mut mailbox = pending.lock().unwrap_or_else(|e| e.into_inner());
        let Some(pending) = mailbox.as_mut() else {
            return;
        };
        if before != after {
            pending.commits.retain(|key, _| after.contains_key(key));
            for (key, deadline) in &after {
                if before.get(key) != Some(deadline) {
                    if let Some(commit) = commit {
                        pending.commits.insert(*key, commit);
                    } else {
                        pending.commits.remove(key);
                    }
                }
            }
            if subscriber.sparse {
                let changes = pending.deadlines.get_or_insert_with(BTreeMap::new);
                for (key, deadline) in &after {
                    if before.get(key) != Some(deadline) {
                        changes.insert(*key, *deadline);
                    }
                }
                for key in before.keys().filter(|key| !after.contains_key(key)) {
                    changes.insert(*key, 0);
                }
            } else {
                pending
                    .started
                    .extend(after.iter().filter_map(|(key, deadline)| {
                        before
                            .get(key)
                            .is_none_or(|old| old < deadline)
                            .then_some(*key)
                    }));
                pending.started.retain(|key| after.contains_key(key));
                pending.deadlines = Some(after);
            }
        }
        if rescued.is_some() {
            pending.rescued = rescued;
        }
    }
}

pub(super) fn payload(
    deadlines: &BTreeMap<Key, u64>,
    now_us: u64,
    complete: bool,
    started: Option<&BTreeSet<Key>>,
) -> Result<Vec<u8>, wire::PresentationWireError> {
    // A legacy delta includes a cooldown started by the commit even if it elapsed
    // before encoding. Its original absolute deadline leaves zero remaining time.
    let server_now_ms = if complete {
        (now_us / 1000).min(wire::MAX_CLOCK_MS)
    } else {
        0
    };
    let entries = deadlines
        .iter()
        .filter_map(|(&(kind, id), &deadline)| {
            if complete
                && deadline <= now_us
                && !started.is_some_and(|keys| keys.contains(&(kind, id)))
            {
                return None;
            }
            Some(wire::ActorCooldown {
                kind,
                id,
                expires_at_ms: (if complete {
                    deadline
                } else {
                    deadline.saturating_sub(now_us)
                })
                .div_ceil(1000)
                .min(wire::MAX_CLOCK_MS),
            })
        })
        .collect();
    wire::encode_actor_cooldowns(&wire::ActorCooldowns {
        server_now_ms,
        rtt_ms: None,
        entries,
    })
}

#[cfg(test)]
pub(super) struct TestReceipt {
    recovery: Arc<RecoveringTransportViews>,
    pending: Arc<Mutex<Option<CommittedCooldowns>>>,
    rescued: std::cell::Cell<Option<Vitals>>,
}

#[cfg(test)]
impl Default for TestReceipt {
    fn default() -> Self {
        Self {
            recovery: Arc::default(),
            pending: Arc::new(Mutex::new(Some(CommittedCooldowns::default()))),
            rescued: Default::default(),
        }
    }
}

#[cfg(test)]
impl TestReceipt {
    pub(super) fn feed(&self, admitted: AdmittedSession) -> CooldownFeed {
        CooldownFeed {
            snapshot: BTreeMap::new(),
            pending: Arc::clone(&self.pending),
            connection_generation: admitted.continuity.connection_generation,
            game_session_id: admitted.game_session_id,
            recovery: self.recovery.clone(),
        }
    }

    pub(super) fn set_paused(&self, generation: u64, paused: bool) {
        let mut recovery = self.recovery.state();
        recovery.paused.clear();
        if paused {
            recovery
                .paused
                .push(Arc::new(PausedTransportViews(generation)));
        }
        self.recovery.changed.notify_waiters();
    }

    pub(super) fn rescue(&self, vitals: Vitals) -> Option<()> {
        self.rescued.set(Some(vitals));
        let mut pending = self.pending.lock().unwrap_or_else(|e| e.into_inner());
        let pending = pending.as_mut()?;
        pending.rescued = Some(vitals);
        pending
            .deadlines
            .get_or_insert_with(BTreeMap::new)
            .insert((wire::ActorCooldownKind::Spell, 1), 30_000_000);
        Some(())
    }

    pub(super) fn rescued(&self) -> Option<Vitals> {
        self.rescued.get()
    }
}
