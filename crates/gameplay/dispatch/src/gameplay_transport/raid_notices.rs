//! Transient raid announcements use the existing Channel session owner and
//! selected server-message domain. A durable step is acknowledged only after
//! one atomic publication to the currently connected recipient snapshot.
use super::{
    ComposedFreshAdmission,
    capabilities::SelectedCapabilities,
    connection::{AdmittedSession, FreshAdmissionAuthority},
};
use crate::durability::DurabilityError;
use crate::durability::raid_runner::{CommittedRaidAction, CommittedRaidStep, RaidStepIdentity};
use crate::foundation::{
    ChannelRuntimeV1, GameSessionId, RuntimeScopeRefV1, ScopeOwnershipGeneration,
};
use crate::map::boot::BundleCollisionIndexExt;
use oteryn_gameplay_encounter_rules::raid::{MAX_ANNOUNCEMENTS, MAX_CANDIDATES};
use oteryn_protocol_oteryn::zones_nologout::{
    CAPABILITY_BOSS_DEFEATED_V1, CAPABILITY_LEADER_MONSTER_KILLED_V1,
    CAPABILITY_SERVER_MESSAGE_CATEGORY_V1, CAPABILITY_ZONES_NOLOGOUT_V1, PartyLootNotice,
    ServerMessage, ServerMessageCategory, ServerNotification, encode_server_message,
};
use std::collections::{BTreeMap, HashMap, VecDeque};
use std::sync::{Arc, Mutex};

// Existing GameplayListenerConfig / ListenerLimits registration. A recipient
// is a currently serving connection, never an unbounded historical session.
const MAX_RECIPIENTS: usize = 256;
// Ordinary kill traffic has its own bounded queue so it does not consume the
// reserved raid notification capacity. Each entry is one complete report.
const MAX_LOOT_REPORTS: usize = 64;
const MAX_RECEIPTS: usize = MAX_CANDIDATES * MAX_ANNOUNCEMENTS;
type NoticeKey = ([u8; 16], u64, u32);
type ConnectionRoot = (GameSessionId, u64);

struct Recipient {
    connection_generation: u64,
    connection_root: ConnectionRoot,
    boss_defeats: bool,
    categorized: bool,
    party_loot: bool,
    raid_subscribed: bool,
    delivered_raid_revisions: VecDeque<u64>,
    leader_monster_killed: bool,
    soulpit_completion: Option<[u8; 16]>,
    queue: VecDeque<Arc<ServerNotification>>,
    loot_queue: VecDeque<QueuedLoot>,
    loot_reports: VecDeque<VecDeque<String>>,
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
    staff_published: HashMap<String, StaffPublication>,
}

struct StaffPublication {
    target: Option<GameSessionId>,
    message: Arc<ServerNotification>,
    recipients: u32,
}

impl NoticeState {
    fn current_recipient(&mut self, admitted: AdmittedSession) -> Option<&mut Recipient> {
        self.recipients
            .get_mut(&admitted.game_session_id)
            .filter(|recipient| {
                recipient.connection_generation == admitted.continuity.connection_generation
            })
    }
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
        self.join_selected(session, connection_generation, &SelectedCapabilities::NONE)
    }

    pub(super) fn join_selected(
        &self,
        session: GameSessionId,
        connection_generation: u64,
        selected: &SelectedCapabilities,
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
                boss_defeats: selected.contains(CAPABILITY_BOSS_DEFEATED_V1),
                categorized: selected.contains(CAPABILITY_SERVER_MESSAGE_CATEGORY_V1),
                raid_subscribed: true,
                delivered_raid_revisions: VecDeque::new(),
                leader_monster_killed: selected.contains(CAPABILITY_LEADER_MONSTER_KILLED_V1),
                party_loot: selected.contains(
                    oteryn_protocol_oteryn::zones_nologout::CAPABILITY_PARTY_LOOT_NOTICE_V1,
                ),
                soulpit_completion: None,
                queue: VecDeque::new(),
                loot_queue: VecDeque::new(),
                loot_reports: VecDeque::new(),
            },
        );
        true
    }

    pub(super) fn set_raid_subscription(
        &self,
        admitted: AdmittedSession,
        subscribed: bool,
    ) -> Option<bool> {
        let mut state = self.state.lock().ok()?;
        let recipient = state.current_recipient(admitted)?;
        recipient.raid_subscribed = subscribed;
        if !subscribed {
            recipient
                .queue
                .retain(|notice| notice.category != ServerMessageCategory::Raid);
        }
        Some(subscribed)
    }

    pub(super) fn record_delivered_raid_notice(&self, admitted: AdmittedSession) {
        if let Ok(mut state) = self.state.lock()
            && let Some(recipient) = state.current_recipient(admitted)
        {
            let revisions = &mut recipient.delivered_raid_revisions;
            if revisions.len() == MAX_ANNOUNCEMENTS {
                revisions.pop_front();
            }
            revisions.push_back(admitted.continuity.server_message_revision);
        }
    }

    pub(super) fn acknowledge_delivered_raid_notice(
        &self,
        admitted: AdmittedSession,
        revision: Option<u64>,
    ) -> Option<bool> {
        let mut state = self.state.lock().ok()?;
        let revisions = &mut state.current_recipient(admitted)?.delivered_raid_revisions;
        let known = revision
            .and_then(|revision| {
                revisions
                    .iter()
                    .position(|&delivered| delivered == revision)
            })
            .and_then(|index| revisions.remove(index));
        Some(known.is_some())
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
        self.send_personal(session, None, message)
    }

    pub(super) fn send_leader_monster_killed(
        &self,
        session: GameSessionId,
        generation: u64,
        creature: &str,
        charm_points: u32,
    ) {
        self.send_personal(
            session,
            Some(generation),
            ServerMessage::LeaderMonsterKilled {
                creature: creature.to_owned(),
                charm_points,
            },
        );
    }

    fn send_personal(
        &self,
        session: GameSessionId,
        generation: Option<u64>,
        message: ServerMessage,
    ) -> bool {
        if encode_server_message(&message).is_err() {
            return false;
        }
        let Ok(mut state) = self.state.lock() else {
            return false;
        };
        let Some(recipient) = state.recipients.get_mut(&session) else {
            return false;
        };
        let selected = match &message {
            ServerMessage::BossDefeated(_) => recipient.boss_defeats,
            ServerMessage::LeaderMonsterKilled { .. } => {
                recipient.leader_monster_killed
                    && generation == Some(recipient.connection_generation)
            }
            _ => true,
        };
        // Keep bounded headroom for boss captures when ordinary notices fill the FIFO.
        let capacity = if matches!(message, ServerMessage::BossDefeated(_)) {
            2 * MAX_ANNOUNCEMENTS
        } else {
            MAX_ANNOUNCEMENTS
        };
        if !selected || recipient.queue.len() >= capacity {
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

    /// An ordinary loot report can span existing status-text frames. Enqueue
    /// the whole report together so a busy recipient never sees half of it.
    pub(super) fn send_loot_report(&self, session: GameSessionId, lines: &[String]) -> bool {
        let Ok(mut state) = self.state.lock() else {
            return false;
        };
        let Some(recipient) = state.recipients.get_mut(&session) else {
            return false;
        };
        if lines.is_empty() || recipient.loot_reports.len() >= MAX_LOOT_REPORTS {
            return false;
        }
        recipient
            .loot_reports
            .push_back(lines.iter().cloned().collect());
        drop(state);
        self.changed.notify_waiters();
        true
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
    ) -> Result<(), ()> {
        encode_server_message(message).map_err(|_| ())?;
        let mut state = self.state.lock().map_err(|_| ())?;
        let Some(recipient) = state.recipients.get_mut(&session) else {
            return Ok(());
        };
        if recipient.connection_generation != generation
            || recipient.soulpit_completion == Some(occurrence)
        {
            return Ok(());
        }
        if recipient.queue.len() >= MAX_ANNOUNCEMENTS {
            return Err(());
        }
        recipient.soulpit_completion = Some(occurrence);
        recipient.queue.push_back(Arc::new(message.clone().into()));
        drop(state);
        self.changed.notify_waiters();
        Ok(())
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
            || state.recipients.values().any(|recipient| {
                recipient.raid_subscribed && recipient.queue.len() >= MAX_ANNOUNCEMENTS
            })
        {
            return Err(());
        }
        let message = Arc::new(message);
        for recipient in state
            .recipients
            .values_mut()
            .filter(|recipient| recipient.raid_subscribed)
        {
            recipient.queue.push_back(Arc::clone(&message));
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
        self.staff_publish_to(operation, target, text, None)
    }

    /// `expected` pins the connection generation of the target and the number
    /// of recipients. A different live recipient set publishes nothing.
    fn staff_publish_to(
        &self,
        operation: &str,
        target: Option<GameSessionId>,
        text: &str,
        expected: Option<(Option<u64>, u32)>,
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
        if let Some(previous) = state.staff_published.get(operation) {
            return if previous.target == target && previous.message.as_ref() == &message {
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
        let reached = match target {
            Some(_) => 1,
            None => u32::try_from(state.recipients.len()).map_err(|_| ())?,
        };
        if let Some((generation, recipients)) = expected
            && (reached != recipients
                || target
                    .and_then(|session| state.recipients.get(&session))
                    .is_some_and(|current| Some(current.connection_generation) != generation))
        {
            return Err(());
        }
        let message = Arc::new(message);
        for (session, recipient) in &mut state.recipients {
            if target.is_none_or(|target| target == *session) {
                recipient.queue.push_back(Arc::clone(&message));
            }
        }
        state.staff_published.insert(
            operation.to_owned(),
            StaffPublication {
                target,
                message,
                recipients: reached,
            },
        );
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
    ) -> Option<ServerNotification> {
        self.take_notification(
            admitted.game_session_id,
            admitted.continuity.connection_generation,
        )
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
        if let Some(loot) = recipient.loot_queue.pop_front() {
            return Some(loot.message.into());
        }
        let front = recipient.loot_reports.front_mut()?;
        let text = front.pop_front()?;
        if front.is_empty() {
            recipient.loot_reports.pop_front();
        }
        Some(ServerMessage::StatusText(text).into())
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
                        && (!recipient.queue.is_empty()
                            || !recipient.loot_reports.is_empty()
                            || !recipient.loot_queue.is_empty())
                })
            }) {
                return;
            }
            notified.await;
        }
    }
}

/// Local outcomes at the Channel notification boundary.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChannelBroadcastRefusal {
    Busy,
    StaleScope,
    PublicationRefused,
}

/// One operator publication for the live recipients of a Channel. Its ID is
/// stable for every delivery of the operation that owns it.
#[derive(Clone, Copy)]
pub struct ChannelNotice<'a> {
    pub scope: RuntimeScopeRefV1,
    pub generation: ScopeOwnershipGeneration,
    pub publication_id: [u8; 16],
    /// The exact session and connection generation, or every live recipient.
    pub target: Option<(GameSessionId, u64)>,
    pub text: &'a str,
}

/// The notification owner of one Channel, for effects that hold their own
/// durable fences and receipt.
#[derive(Clone, Default)]
pub struct ChannelMessages(Arc<ServerMessageHub>);

impl ChannelMessages {
    pub(super) fn hub(&self) -> Arc<ServerMessageHub> {
        Arc::clone(&self.0)
    }

    // Both ADM wrappers share this publication namespace. In-game staff
    // operation IDs retain their existing namespace and receipt lifecycle.
    fn key(publication_id: [u8; 16]) -> String {
        format!(
            "node-broadcast:{:032x}",
            u128::from_be_bytes(publication_id)
        )
    }

    /// Count the connections that this publication reaches. A publication that
    /// this owner retains answers with the count it reached.
    pub fn recipients(&self, notice: &ChannelNotice<'_>) -> Result<u32, ChannelBroadcastRefusal> {
        let state = self
            .0
            .state
            .lock()
            .map_err(|_| ChannelBroadcastRefusal::PublicationRefused)?;
        if let Some(published) = state.staff_published.get(&Self::key(notice.publication_id)) {
            return Ok(published.recipients);
        }
        let recipients = match notice.target {
            Some((session, generation)) => usize::from(
                state
                    .recipients
                    .get(&session)
                    .is_some_and(|current| current.connection_generation == generation),
            ),
            None => state.recipients.len(),
        };
        u32::try_from(recipients).map_err(|_| ChannelBroadcastRefusal::PublicationRefused)
    }

    /// Enqueue to this live Channel while the caller holds its durable effect
    /// fence. Never wait for the runtime under the caller's transaction. A
    /// recipient set other than `recipients` publishes nothing.
    pub fn publish(
        &self,
        runtime: &tokio::sync::Mutex<ChannelRuntimeV1>,
        notice: &ChannelNotice<'_>,
        recipients: u32,
    ) -> Result<(), ChannelBroadcastRefusal> {
        let runtime = runtime
            .try_lock()
            .map_err(|_| ChannelBroadcastRefusal::Busy)?;
        let binding = runtime.binding();
        if notice.scope.channel_id().is_none()
            || binding.runtime_scope() != notice.scope
            || binding.scope_generation() != notice.generation
            || runtime.owner_fence().is_err()
        {
            return Err(ChannelBroadcastRefusal::StaleScope);
        }
        self.0
            .staff_publish_to(
                &Self::key(notice.publication_id),
                notice.target.map(|(session, _)| session),
                notice.text,
                Some((notice.target.map(|(_, generation)| generation), recipients)),
            )
            .map_err(|()| ChannelBroadcastRefusal::PublicationRefused)
    }

    /// Release a publication whose durable receipt is committed. The receipt
    /// suppresses every later delivery of the operation.
    pub fn forget(&self, publication_id: [u8; 16]) {
        self.0.staff_forget(&Self::key(publication_id));
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn join_for_test(&self, session: GameSessionId, generation: u64) -> bool {
        self.0
            .join_selected(session, generation, &SelectedCapabilities::NONE)
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn take_for_test(
        &self,
        session: GameSessionId,
        generation: u64,
    ) -> Option<ServerNotification> {
        self.0.take_notification(session, generation)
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
        let permit = self.optional_spell_lane_permit().await.ok_or(())?;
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
        let pass = (match self.root.checkout_semantic_pass().checkout_outcome() {
            crate::durability::CheckoutOutcome::Acquired(pass) => Ok(pass),
            crate::durability::CheckoutOutcome::Busy(busy) => {
                crate::gameplay_transport::flag_busy(busy);
                Err(())
            }
            crate::durability::CheckoutOutcome::Failed(error) => {
                crate::gameplay_transport::report_checkout_failure(&error);
                Err(())
            }
        })?;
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

#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
#[path = "raid_notices_tests.rs"]
mod tests;
