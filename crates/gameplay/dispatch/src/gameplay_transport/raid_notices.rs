//! Transient raid announcements use the existing Channel session owner and
//! selected server-message domain. A durable step is acknowledged only after
//! one atomic publication to the currently connected recipient snapshot.
use super::{
    ComposedFreshAdmission,
    connection::{AdmittedSession, FreshAdmissionAuthority},
};
use crate::durability::DurabilityError;
use crate::durability::raid_runner::{CommittedRaidAction, CommittedRaidStep, RaidStepIdentity};
use crate::foundation::GameSessionId;
use crate::map::boot::BundleCollisionIndexExt;
use oteryn_gameplay_encounter_rules::raid::{MAX_ANNOUNCEMENTS, MAX_CANDIDATES};
use oteryn_protocol_oteryn::zones_nologout::{
    CAPABILITY_ZONES_NOLOGOUT_V1, PartyLootNotice, ServerMessage, ServerMessageCategory,
    ServerNotification, encode_server_message,
};
use std::collections::{BTreeMap, HashMap, VecDeque};
use std::sync::{Arc, Mutex};

// Existing GameplayListenerConfig / ListenerLimits registration. A recipient
// is a currently serving connection, never an unbounded historical session.
const MAX_RECIPIENTS: usize = 256;
const MAX_RECEIPTS: usize = MAX_CANDIDATES * MAX_ANNOUNCEMENTS;
type NoticeKey = ([u8; 16], u64, u32);
type ConnectionRoot = (GameSessionId, u64);

struct Recipient {
    connection_generation: u64,
    connection_root: ConnectionRoot,
    boss_defeats: bool,
    categorized: bool,
    party_loot: bool,
    soulpit_completion: Option<[u8; 16]>,
    queue: VecDeque<Arc<ServerNotification>>,
    loot_queue: VecDeque<QueuedLoot>,
}

struct QueuedLoot {
    message: ServerMessage,
    // Legacy loot is a status delta in the original announcement order.
    announcements_ahead: usize,
}

#[derive(Default)]
struct NoticeState {
    recipients: HashMap<GameSessionId, Recipient>,
    published: BTreeMap<NoticeKey, Arc<ServerNotification>>,
    staff_published: HashMap<String, (Option<GameSessionId>, Arc<ServerNotification>)>,
}

#[derive(Default)]
pub(super) struct ServerMessageHub {
    state: Mutex<NoticeState>,
    changed: tokio::sync::Notify,
}

impl ServerMessageHub {
    pub(super) fn connection_root(
        &self,
        session: GameSessionId,
        generation: u64,
    ) -> Option<(GameSessionId, u64)> {
        let state = self.state.lock().ok()?;
        let recipient = state.recipients.get(&session)?;
        (recipient.connection_generation == generation).then_some(recipient.connection_root)
    }

    #[cfg(test)]
    pub(super) fn join(&self, session: GameSessionId, connection_generation: u64) -> bool {
        self.join_selected(session, connection_generation, false, false, false)
    }

    pub(super) fn join_selected(
        &self,
        session: GameSessionId,
        connection_generation: u64,
        boss_defeats: bool,
        categorized: bool,
        party_loot: bool,
    ) -> bool {
        if connection_generation == 0 {
            return false;
        }
        let Ok(mut state) = self.state.lock() else {
            return false;
        };
        if let Some(current) = state.recipients.get(&session) {
            if current.connection_generation > connection_generation {
                return false;
            }
            if current.connection_generation == connection_generation {
                return true;
            }
        }
        if !state.recipients.contains_key(&session) && state.recipients.len() >= MAX_RECIPIENTS {
            return false;
        }
        let connection_root = (session, connection_generation);
        if state
            .recipients
            .values()
            .any(|recipient| recipient.connection_root == connection_root)
        {
            return false;
        }
        state.recipients.insert(
            session,
            Recipient {
                connection_generation,
                connection_root,
                boss_defeats,
                categorized,
                party_loot,
                soulpit_completion: None,
                queue: VecDeque::new(),
                loot_queue: VecDeque::new(),
            },
        );
        true
    }

    /// The one physical connection guard retains its original identity across
    /// committed scope handoffs. Resolve that exact root in the bounded current
    /// recipient set, even if cancellation happened before destination serve.
    pub(super) fn leave(&self, session: GameSessionId, connection_generation: u64) {
        if let Ok(mut state) = self.state.lock()
            && let Some(current) = state.recipients.iter().find_map(|(current, recipient)| {
                (recipient.connection_root == (session, connection_generation)).then_some(*current)
            })
        {
            state.recipients.remove(&current);
        }
    }

    /// A source callback's personal notice uses the currently joined native
    /// session, without a broadcast identity or a durable gameplay grant.
    pub(super) fn send_current(&self, session: GameSessionId, message: ServerMessage) -> bool {
        if encode_server_message(&message).is_err() {
            return false;
        }
        let Ok(mut state) = self.state.lock() else {
            return false;
        };
        let Some(recipient) = state.recipients.get_mut(&session) else {
            return false;
        };
        if recipient.queue.len() >= MAX_ANNOUNCEMENTS
            || (matches!(message, ServerMessage::BossDefeated(_)) && !recipient.boss_defeats)
        {
            return false;
        }
        recipient.queue.push_back(Arc::new(message.into()));
        drop(state);
        self.changed.notify_waiters();
        true
    }
    pub(super) fn loot_generation(&self, session: GameSessionId) -> Option<u64> {
        let state = self.state.lock().ok()?;
        Some(state.recipients.get(&session)?.connection_generation)
    }

    pub(super) fn loot_generations(&self) -> Option<HashMap<GameSessionId, u64>> {
        let state = self.state.lock().ok()?;
        Some(
            state
                .recipients
                .iter()
                .map(|(session, recipient)| (*session, recipient.connection_generation))
                .collect(),
        )
    }

    /// Keep the roster read bound to the connections that were present when it started.
    pub(super) fn send_party_loot(
        &self,
        source: (GameSessionId, Option<u64>),
        recipients: &[(GameSessionId, u64, bool)],
        legacy: &str,
        notices: &[PartyLootNotice],
    ) {
        let Ok(mut state) = self.state.lock() else {
            return;
        };
        if state
            .recipients
            .get(&source.0)
            .map(|r| r.connection_generation)
            != source.1
        {
            return;
        }
        let mut queued = false;
        for &(session, generation, shares_loot) in recipients {
            let Some(recipient) = state.recipients.get_mut(&session) else {
                continue;
            };
            if recipient.connection_generation != generation {
                continue;
            }
            if recipient.party_loot {
                for notice in notices {
                    let mut notice = notice.clone();
                    if session == source.0 || !shares_loot {
                        notice.tracker = None;
                    }
                    if recipient.loot_queue.len() == MAX_ANNOUNCEMENTS
                        && let Some(QueuedLoot {
                            message: ServerMessage::PartyLoot(evicted),
                            ..
                        }) = recipient.loot_queue.pop_front()
                    {
                        notice.carry_evicted_tracker_loss(&evicted);
                    }
                    recipient.loot_queue.push_back(QueuedLoot {
                        message: ServerMessage::PartyLoot(notice),
                        announcements_ahead: 0,
                    });
                    queued = true;
                }
            } else if recipient.loot_queue.len() < MAX_ANNOUNCEMENTS {
                recipient.loot_queue.push_back(QueuedLoot {
                    message: ServerMessage::StatusText(legacy.into()),
                    announcements_ahead: recipient.queue.len(),
                });
                queued = true;
            }
        }
        drop(state);
        if queued {
            self.changed.notify_waiters();
        }
    }

    /// A selected peer uses the categorized surface even if its bounded queue is full.
    pub(super) fn send_team_finder(
        &self,
        session: GameSessionId,
        generation: u64,
        text: &str,
    ) -> bool {
        let Ok(mut state) = self.state.lock() else {
            return false;
        };
        let Some(recipient) = state.recipients.get_mut(&session) else {
            return false;
        };
        if recipient.connection_generation != generation || !recipient.categorized {
            return false;
        }
        if recipient.queue.len() < MAX_ANNOUNCEMENTS {
            recipient.queue.push_back(Arc::new(ServerNotification {
                message: ServerMessage::StatusText(text.into()),
                category: ServerMessageCategory::TeamFinder,
            }));
            drop(state);
            self.changed.notify_waiters();
        }
        true
    }

    /// An Instance session can complete only one Soulpit. Keep its occurrence
    /// after dequeue so replays cannot send it again on this connection.
    pub(super) fn send_soulpit_completion(
        &self,
        session: GameSessionId,
        generation: u64,
        occurrence: [u8; 16],
        message: &ServerMessage,
    ) {
        if encode_server_message(message).is_err() {
            return;
        }
        let Ok(mut state) = self.state.lock() else {
            return;
        };
        let Some(recipient) = state.recipients.get_mut(&session) else {
            return;
        };
        if recipient.connection_generation != generation
            || recipient.soulpit_completion == Some(occurrence)
            || recipient.queue.len() >= MAX_ANNOUNCEMENTS
        {
            return;
        }
        recipient.soulpit_completion = Some(occurrence);
        recipient.queue.push_back(Arc::new(message.clone().into()));
        drop(state);
        self.changed.notify_waiters();
    }

    pub(super) fn forget(&self, session: GameSessionId) {
        if let Ok(mut state) = self.state.lock() {
            state.recipients.remove(&session);
        }
    }

    /// A committed scope handoff keeps the same connected controller. Move
    /// only its already registered recipient; recovery or an absent source
    /// never creates a recipient that could receive historical publication.
    pub(super) fn transfer_connection(
        &self,
        source: AdmittedSession,
        destination: AdmittedSession,
    ) -> Result<(), ()> {
        if source.controller.is_none()
            || source.controller != destination.controller
            || !selected(source)
            || !selected(destination)
        {
            return Ok(());
        }
        let generation = source.continuity.connection_generation;
        let next_generation = destination.continuity.connection_generation;
        if source.world_id != destination.world_id
            || source.channel_id != destination.channel_id
            || generation == 0
            || next_generation == 0
            || source.game_session_id == destination.game_session_id
        {
            return Err(());
        }
        let mut state = self.state.lock().map_err(|_| ())?;
        let Some(current) = state.recipients.get(&source.game_session_id) else {
            return Ok(());
        };
        if current.connection_generation != generation
            || state.recipients.contains_key(&destination.game_session_id)
        {
            return Err(());
        }
        let Some(mut recipient) = state.recipients.remove(&source.game_session_id) else {
            return Err(());
        };
        recipient.connection_generation = next_generation;
        recipient.loot_queue.clear();
        state
            .recipients
            .insert(destination.game_session_id, recipient);
        drop(state);
        self.changed.notify_waiters();
        Ok(())
    }

    fn publish(&self, identity: RaidStepIdentity, message: ServerMessage) -> Result<(), ()> {
        // Validate before retaining either the publication or any recipient.
        encode_server_message(&message).map_err(|_| ())?;
        let message = ServerNotification {
            message,
            category: ServerMessageCategory::Raid,
        };
        let key = (
            identity.firing_id,
            identity.generation.get(),
            identity.ordinal,
        );
        let mut state = self.state.lock().map_err(|_| ())?;
        if let Some(previous) = state.published.get(&key) {
            return if previous.as_ref() == &message {
                Ok(())
            } else {
                Err(())
            };
        }
        if state.published.len() >= MAX_RECEIPTS
            || state
                .recipients
                .values()
                .any(|recipient| recipient.queue.len() >= MAX_ANNOUNCEMENTS)
        {
            return Err(());
        }
        let message = Arc::new(message);
        for recipient in state.recipients.values_mut() {
            recipient.queue.push_back(message.clone());
        }
        state.published.insert(key, message);
        drop(state);
        self.changed.notify_waiters();
        Ok(())
    }

    /// The caller has received a committed Applied/Replayed acknowledgement.
    /// Subsequent broadcast attempts independently observe the acknowledged
    /// durable effect and cannot republish it. Recipient queues own their Arcs,
    /// so reclaiming this receipt never removes an undelivered message.
    fn acknowledge(&self, identity: RaidStepIdentity) -> Result<(), ()> {
        let key = (
            identity.firing_id,
            identity.generation.get(),
            identity.ordinal,
        );
        self.state.lock().map_err(|_| ())?.published.remove(&key);
        Ok(())
    }

    /// A committed terminal ACK proves earlier effects acknowledged or LOST.
    /// Reclaim receipts whose individual ACK committed but its response was
    /// lost, including a predecessor generation retired by LOST cleanup.
    fn acknowledge_end(&self, identity: RaidStepIdentity) -> Result<(), ()> {
        self.state
            .lock()
            .map_err(|_| ())?
            .published
            .retain(|(firing, _, _), _| *firing != identity.firing_id);
        Ok(())
    }

    /// NX-1 publication uses this Channel's current recipient snapshot.
    pub(super) fn staff_publish(
        &self,
        operation: &str,
        target: Option<GameSessionId>,
        text: &str,
    ) -> Result<(), ()> {
        let message = if target.is_some() {
            ServerMessage::StatusText(text.into())
        } else {
            ServerMessage::Warning(text.into())
        };
        encode_server_message(&message).map_err(|_| ())?;
        let category = if target.is_none() {
            ServerMessageCategory::Global
        } else {
            ServerMessageCategory::Default
        };
        let message = ServerNotification { message, category };
        let mut state = self.state.lock().map_err(|_| ())?;
        if let Some((old_target, previous)) = state.staff_published.get(operation) {
            return if *old_target == target && previous.as_ref() == &message {
                Ok(())
            } else {
                Err(())
            };
        }
        if state.staff_published.len() >= 1024
            || target.is_some_and(|session| !state.recipients.contains_key(&session))
            || state.recipients.iter().any(|(session, recipient)| {
                target.is_none_or(|target| target == *session)
                    && recipient.queue.len() >= MAX_ANNOUNCEMENTS
            })
        {
            return Err(());
        }
        let message = Arc::new(message);
        for (session, recipient) in &mut state.recipients {
            if target.is_none_or(|target| target == *session) {
                recipient.queue.push_back(Arc::clone(&message));
            }
        }
        state
            .staff_published
            .insert(operation.to_owned(), (target, message));
        drop(state);
        self.changed.notify_waiters();
        Ok(())
    }
    pub(super) fn staff_forget(&self, operation: &str) {
        if let Ok(mut state) = self.state.lock() {
            state.staff_published.remove(operation);
        }
    }

    #[cfg(test)]
    pub(super) fn take(&self, session: GameSessionId, generation: u64) -> Option<ServerMessage> {
        self.take_notification(session, generation)
            .map(|notice| notice.message)
    }

    pub(super) fn take_for_connection(
        &self,
        admitted: AdmittedSession,
        analyser: &super::analyser::AnalyserStreams,
    ) -> Option<ServerNotification> {
        let session = admitted.game_session_id;
        let generation = admitted.continuity.connection_generation;
        let notice = self.take_notification(session, generation)?;
        if let ServerMessage::PartyLoot(loot) = &notice.message
            && loot.dropped_tracker_fragments != 0
            && let Some(actor) = admitted.runtime_actor
        {
            // Use the negotiated analyser stream's existing loss fact. Capability
            // 690 clients require the original two-field loot notice payload.
            analyser.record_dropped(actor, session, generation, loot.dropped_tracker_fragments);
        }
        Some(notice)
    }

    pub(super) fn take_notification(
        &self,
        session: GameSessionId,
        connection_generation: u64,
    ) -> Option<ServerNotification> {
        let mut state = self.state.lock().ok()?;
        let recipient = state.recipients.get_mut(&session)?;
        if recipient.connection_generation != connection_generation {
            return None;
        }
        let legacy_is_next = !recipient.party_loot
            && recipient
                .loot_queue
                .front()
                .is_some_and(|loot| loot.announcements_ahead == 0);
        if !legacy_is_next && let Some(notice) = recipient.queue.pop_front() {
            for loot in &mut recipient.loot_queue {
                loot.announcements_ahead = loot.announcements_ahead.saturating_sub(1);
            }
            return Some(notice.as_ref().clone());
        }
        recipient
            .loot_queue
            .pop_front()
            .map(|loot| loot.message.into())
    }

    pub(super) async fn wait(&self, session: GameSessionId, connection_generation: u64) {
        loop {
            let mut notified = std::pin::pin!(self.changed.notified());
            // Register before inspecting the queue, so a publication between
            // that inspection and awaiting cannot be lost. Cancelled polls are
            // harmless because the retained queue is inspected on every poll.
            notified.as_mut().enable();
            if self.state.lock().is_ok_and(|state| {
                state.recipients.get(&session).is_some_and(|recipient| {
                    recipient.connection_generation == connection_generation
                        && !(recipient.queue.is_empty() && recipient.loot_queue.is_empty())
                })
            }) {
                return;
            }
            notified.await;
        }
    }
}

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(super) fn acknowledge_raid_notice(&self, identity: RaidStepIdentity) -> Result<(), ()> {
        if identity.channel != self.channel_id {
            return Err(());
        }
        self.states.server_messages.acknowledge(identity)
    }

    pub(super) fn acknowledge_raid_notice_end(&self, identity: RaidStepIdentity) -> Result<(), ()> {
        if identity.channel != self.channel_id {
            return Err(());
        }
        self.states.server_messages.acknowledge_end(identity)
    }

    pub(super) async fn broadcast_raid_notice(&self, step: &CommittedRaidStep) -> Result<(), ()> {
        let CommittedRaidAction::Announcement { text, advance } = &step.action else {
            return Err(());
        };
        let permit = self.spell_lane_permit().await.ok_or(())?;
        let runtime = self.runtime.lock().await;
        runtime.owner_fence().map_err(|_| ())?;
        let binding = runtime.binding();
        if binding.world_id() != self.world_id
            || binding.channel_id() != Some(self.channel_id)
            || step.identity.channel != self.channel_id
            || binding.scope_generation() != step.identity.generation
        {
            return Err(());
        }
        let crate::content::native_cell_lookup::NativeMovementCollisionIndex::Bundle(index) =
            self.movement_cells().index()
        else {
            return Err(());
        };
        let bundle = index.map().overlay.base().digest();
        let message = if *advance {
            ServerMessage::Advance(text.clone())
        } else {
            ServerMessage::Warning(text.clone())
        };
        let pass = self.root.try_issue_semantic_pass().map_err(|_| ())?;
        let mut context = (self, &*runtime, &permit, step, &message);
        pass.run_with_context(&mut context, move |holder, deadline, context| {
            Box::pin(async move {
                use crate::durability::raid_runner::raid_effect_pending_in_transaction;
                use crate::durability::spell_item_transaction::{
                    assert_spell_item_scope_in_transaction, begin_spell_owner_transaction,
                };
                let (owner, runtime, permit, step, message) = context;
                let binding = runtime.binding();
                let mut tx = begin_spell_owner_transaction(holder, deadline).await?;
                let _authority = assert_spell_item_scope_in_transaction(
                    &mut tx,
                    permit,
                    owner.root,
                    owner.character,
                    owner.holder,
                    binding.runtime_scope(),
                    binding.scope_generation().get(),
                )
                .await
                .map_err(|_| DurabilityError::Unavailable)?;
                let pending = raid_effect_pending_in_transaction(
                    &mut tx,
                    owner.holder,
                    step,
                    owner.world_id,
                    owner.reset_epoch,
                    bundle,
                )
                .await?;
                if pending {
                    owner
                        .states
                        .server_messages
                        .publish(step.identity, (**message).clone())
                        .map_err(|_| DurabilityError::Unavailable)?;
                }
                // Publication and its receipt are installed while assignment,
                // reset and exact effect locks remain held. An uncertain read
                // transaction rollback cannot duplicate the retained notice.
                tx.rollback()
                    .await
                    .map_err(|_| DurabilityError::Unavailable)?;
                Ok(())
            })
        })
        .await
        .map_err(|_| ())
    }
}

pub(super) fn selected(admitted: AdmittedSession) -> bool {
    admitted
        .continuity
        .selected_capabilities
        .contains(CAPABILITY_ZONES_NOLOGOUT_V1)
}

/// One guard spans the physical transport, including scope handoffs. Dropping
/// it removes its current recipient even during control-loss grace or a
/// cancelled handoff write. A resumed connection has a different root, so an
/// older connection's drop cannot erase it.
pub(super) struct ServerMessageConnection<'a, A: FreshAdmissionAuthority> {
    authority: &'a A,
    admitted: AdmittedSession,
}

impl<'a, A: FreshAdmissionAuthority> ServerMessageConnection<'a, A> {
    pub(super) fn join(authority: &'a A, admitted: AdmittedSession) -> Option<Self> {
        authority.server_messages_joined(admitted).then_some(Self {
            authority,
            admitted,
        })
    }
}

impl<A: FreshAdmissionAuthority> Drop for ServerMessageConnection<'_, A> {
    fn drop(&mut self) {
        self.authority.server_messages_left(self.admitted);
    }
}

#[cfg(test)]
#[path = "raid_notices_tests.rs"]
mod tests;
