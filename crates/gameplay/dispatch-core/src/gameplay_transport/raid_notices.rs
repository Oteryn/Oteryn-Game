//! Core part of `gameplay_transport::raid_notices`, moved unchanged from `oteryn-gameplay-dispatch`.

use super::ChannelPlayerLimit;
use super::capabilities::SelectedCapabilities;
use super::connection::AdmittedSession;
use crate::durability::raid_runner::RaidStepIdentity;
use crate::foundation::GameSessionId;
use crate::spell::cast::TrainedLevels;
use oteryn_gameplay_encounter_rules::raid::MAX_ANNOUNCEMENTS;
use oteryn_gameplay_encounter_rules::raid::MAX_CANDIDATES;
use oteryn_protocol_oteryn::zones_nologout::CAPABILITY_BOSS_DEFEATED_V1;
use oteryn_protocol_oteryn::zones_nologout::CAPABILITY_LEADER_MONSTER_KILLED_V1;
use oteryn_protocol_oteryn::zones_nologout::CAPABILITY_SERVER_MESSAGE_CATEGORY_V1;
use oteryn_protocol_oteryn::zones_nologout::CAPABILITY_ZONES_NOLOGOUT_V1;
use oteryn_protocol_oteryn::zones_nologout::PartyLootNotice;
use oteryn_protocol_oteryn::zones_nologout::ServerMessage;
use oteryn_protocol_oteryn::zones_nologout::ServerMessageCategory;
use oteryn_protocol_oteryn::zones_nologout::ServerNotification;
use oteryn_protocol_oteryn::zones_nologout::encode_server_message;
use std::collections::BTreeMap;
use std::collections::HashMap;
use std::collections::VecDeque;
use std::sync::Arc;
use std::sync::Mutex;

// Ordinary kill traffic has its own bounded queue so it does not consume the
// reserved raid notification capacity. Each entry is one complete report.
pub const MAX_LOOT_REPORTS: usize = 64;

pub const MAX_RECEIPTS: usize = MAX_CANDIDATES * MAX_ANNOUNCEMENTS;

pub type NoticeKey = ([u8; 16], u64, u32);

pub type ConnectionRoot = (GameSessionId, u64);

pub struct Recipient {
    pub connection_generation: u64,
    connection_root: ConnectionRoot,
    boss_defeats: bool,
    pub categorized: bool,
    party_loot: bool,
    raid_subscribed: bool,
    delivered_raid_revisions: VecDeque<u64>,
    leader_monster_killed: bool,
    soulpit_completion: Option<[u8; 16]>,
    announced_levels: Option<TrainedLevels>,
    queue: VecDeque<Arc<ServerNotification>>,
    loot_queue: VecDeque<QueuedLoot>,
    loot_reports: VecDeque<VecDeque<String>>,
}

/// Crystal `getSkillName`, in the order of `SkillFamily::ALL`.
const SKILL_NAMES: [&str; 7] = [
    "fist fighting",
    "club fighting",
    "sword fighting",
    "axe fighting",
    "distance fighting",
    "shielding",
    "fishing",
];

fn advances(before: TrainedLevels, now: TrainedLevels) -> Vec<String> {
    let mut lines = Vec::new();
    if now.level > before.level {
        lines.push(format!(
            "You advanced from Level {} to Level {}.",
            before.level, now.level
        ));
    }
    for level in before.magic.saturating_add(1)..=now.magic {
        lines.push(format!("You advanced to magic level {level}."));
    }
    if let (Some(before), Some(now)) = (before.skills, now.skills) {
        for ((name, before), now) in SKILL_NAMES.iter().zip(before).zip(now) {
            for level in before.saturating_add(1)..=now {
                lines.push(format!("You advanced to {name} level {level}."));
            }
        }
    }
    lines
}

pub struct QueuedLoot {
    pub message: ServerMessage,
    // Legacy loot is a status delta in the original announcement order.
    announcements_ahead: usize,
}

#[derive(Default)]
pub struct NoticeState {
    pub recipients: HashMap<GameSessionId, Recipient>,
    pub published: BTreeMap<NoticeKey, Arc<ServerNotification>>,
    pub staff_published: HashMap<String, StaffPublication>,
}

pub struct StaffPublication {
    pub target: Option<GameSessionId>,
    pub message: Arc<ServerNotification>,
    pub recipients: u32,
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
pub struct ServerMessageHub {
    /// A recipient is a player who plays here now, never an unbounded historical session.
    /// The drain makes the hub before the configured number is known; without one the default.
    pub recipients: std::sync::OnceLock<ChannelPlayerLimit>,
    pub state: Mutex<NoticeState>,
    pub changed: tokio::sync::Notify,
}

impl ServerMessageHub {
    pub fn limit_players(&self, players: ChannelPlayerLimit) {
        // One owner serves a Channel, and it names the number once.
        let _ = self.recipients.set(players);
    }

    fn player_limit(&self) -> usize {
        self.recipients
            .get()
            .copied()
            .unwrap_or(ChannelPlayerLimit::DEFAULT)
            .get()
    }

    pub fn connection_root(
        &self,
        session: GameSessionId,
        generation: u64,
    ) -> Option<(GameSessionId, u64)> {
        let state = self.state.lock().ok()?;
        let recipient = state.recipients.get(&session)?;
        (recipient.connection_generation == generation).then_some(recipient.connection_root)
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn join(&self, session: GameSessionId, connection_generation: u64) -> bool {
        self.join_selected(session, connection_generation, &SelectedCapabilities::NONE)
    }

    pub fn join_selected(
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
        if !state.recipients.contains_key(&session) && state.recipients.len() >= self.player_limit()
        {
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
                announced_levels: None,
                queue: VecDeque::new(),
                loot_queue: VecDeque::new(),
                loot_reports: VecDeque::new(),
            },
        );
        true
    }

    pub fn set_raid_subscription(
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

    pub fn record_delivered_raid_notice(&self, admitted: AdmittedSession) {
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

    pub fn acknowledge_delivered_raid_notice(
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
    pub fn leave(&self, session: GameSessionId, connection_generation: u64) {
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
    pub fn send_current(&self, session: GameSessionId, message: ServerMessage) -> bool {
        self.send_personal(session, None, message)
    }

    /// Crystal `Player::addExperience`, `addManaSpent` and `addSkillAdvance`: tells the player
    /// each level gained since the last call. The first call on a connection only takes the
    /// levels, and a loss is silent. While the queue has no room for all of the lines, the levels
    /// wait for the next call.
    pub fn announce_levels(&self, session: GameSessionId, levels: TrainedLevels) {
        let Ok(mut state) = self.state.lock() else {
            return;
        };
        let Some(recipient) = state.recipients.get_mut(&session) else {
            return;
        };
        let lines = recipient
            .announced_levels
            .filter(|before| *before != levels)
            .map_or_else(Vec::new, |before| advances(before, levels));
        let room = MAX_ANNOUNCEMENTS.saturating_sub(recipient.queue.len());
        if lines.len() > room && !recipient.queue.is_empty() {
            return;
        }
        recipient.announced_levels = Some(levels);
        if lines.is_empty() {
            return;
        }
        recipient.queue.extend(
            lines
                .into_iter()
                .take(room)
                .map(|text| Arc::new(ServerMessage::Advance(text).into())),
        );
        drop(state);
        self.changed.notify_waiters();
    }

    pub fn send_leader_monster_killed(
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
    pub fn loot_generation(&self, session: GameSessionId) -> Option<u64> {
        let state = self.state.lock().ok()?;
        Some(state.recipients.get(&session)?.connection_generation)
    }

    pub fn loot_generations(&self) -> Option<HashMap<GameSessionId, u64>> {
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
    pub fn send_party_loot(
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
    pub fn send_loot_report(&self, session: GameSessionId, lines: &[String]) -> bool {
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
    pub fn send_team_finder(&self, session: GameSessionId, generation: u64, text: &str) -> bool {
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
    pub fn send_soulpit_completion(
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

    pub fn forget(&self, session: GameSessionId) {
        if let Ok(mut state) = self.state.lock() {
            state.recipients.remove(&session);
        }
    }

    /// A committed scope handoff keeps the same connected controller. Move
    /// only its already registered recipient; recovery or an absent source
    /// never creates a recipient that could receive historical publication.
    pub fn transfer_connection(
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

    pub fn publish(&self, identity: RaidStepIdentity, message: ServerMessage) -> Result<(), ()> {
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
    pub fn acknowledge(&self, identity: RaidStepIdentity) -> Result<(), ()> {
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
    pub fn acknowledge_end(&self, identity: RaidStepIdentity) -> Result<(), ()> {
        self.state
            .lock()
            .map_err(|_| ())?
            .published
            .retain(|(firing, _, _), _| *firing != identity.firing_id);
        Ok(())
    }

    /// NX-1 publication uses this Channel's current recipient snapshot.
    pub fn staff_publish(
        &self,
        operation: &str,
        target: Option<GameSessionId>,
        text: &str,
    ) -> Result<(), ()> {
        self.staff_publish_to(operation, target, text, None)
    }

    /// `expected` pins the connection generation of the target and the number
    /// of recipients. A different live recipient set publishes nothing.
    pub fn staff_publish_to(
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
    /// A status line for every player of this Channel. A player whose queue is full misses it.
    pub fn tell_everyone(&self, text: &str) -> Result<(), ()> {
        self.message_everyone(ServerMessage::StatusText(text.into()))
    }
    /// The same as an event line in the middle of the screen.
    pub fn advance_everyone(&self, text: String) -> Result<(), ()> {
        self.message_everyone(ServerMessage::Advance(text))
    }
    fn message_everyone(&self, message: ServerMessage) -> Result<(), ()> {
        encode_server_message(&message).map_err(|_| ())?;
        let message = Arc::new(ServerNotification::from(message));
        let mut state = self.state.lock().map_err(|_| ())?;
        for recipient in state.recipients.values_mut() {
            if recipient.queue.len() < MAX_ANNOUNCEMENTS {
                recipient.queue.push_back(Arc::clone(&message));
            }
        }
        drop(state);
        self.changed.notify_waiters();
        Ok(())
    }

    pub fn staff_forget(&self, operation: &str) {
        if let Ok(mut state) = self.state.lock() {
            state.staff_published.remove(operation);
        }
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn take(&self, session: GameSessionId, generation: u64) -> Option<ServerMessage> {
        self.take_notification(session, generation)
            .map(|notice| notice.message)
    }

    pub fn take_for_connection(&self, admitted: AdmittedSession) -> Option<ServerNotification> {
        self.take_notification(
            admitted.game_session_id,
            admitted.continuity.connection_generation,
        )
    }

    pub fn take_notification(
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

    pub async fn wait(&self, session: GameSessionId, connection_generation: u64) {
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

pub fn selected(admitted: AdmittedSession) -> bool {
    admitted
        .continuity
        .selected_capabilities
        .contains(CAPABILITY_ZONES_NOLOGOUT_V1)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    #[test]
    fn each_gained_level_is_told_once_and_a_loss_is_silent() {
        let hub = ServerMessageHub::default();
        let mut tag = [7; 16];
        (tag[6], tag[8]) = (0x70, 0x80);
        let session = GameSessionId::decode(&tag).unwrap();
        assert!(hub.join(session, 1));
        let mut levels = TrainedLevels {
            level: 8,
            magic: 0,
            skills: Some([10; 7]),
        };
        hub.announce_levels(session, levels);
        assert_eq!(hub.take(session, 1), None);

        levels.level = 10;
        levels.magic = 2;
        levels.skills = Some([10, 10, 11, 10, 10, 10, 10]);
        hub.announce_levels(session, levels);
        hub.announce_levels(session, levels);
        for text in [
            "You advanced from Level 8 to Level 10.",
            "You advanced to magic level 1.",
            "You advanced to magic level 2.",
            "You advanced to sword fighting level 11.",
        ] {
            assert_eq!(
                hub.take(session, 1),
                Some(ServerMessage::Advance(text.into()))
            );
        }
        assert_eq!(hub.take(session, 1), None);

        levels.level = 9;
        levels.skills = Some([10; 7]);
        hub.announce_levels(session, levels);
        assert_eq!(hub.take(session, 1), None);

        // A full queue delays an advance and does not lose it.
        while hub.send_current(session, ServerMessage::Advance("Other.".into())) {}
        levels.level = 10;
        hub.announce_levels(session, levels);
        while hub.take(session, 1).is_some() {}
        hub.announce_levels(session, levels);
        assert_eq!(
            hub.take(session, 1),
            Some(ServerMessage::Advance(
                "You advanced from Level 9 to Level 10.".into()
            ))
        );
        assert_eq!(hub.take(session, 1), None);
    }
}
