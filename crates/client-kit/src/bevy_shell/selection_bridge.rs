//! Bounded handoff from the existing blocking selector callback to the UI thread.
use crate::character_selection::{
    CharacterRow, CharacterSelector, SelectionAction, TopologySelection, TopologySelector,
    TrainingSelection, WorldChoice, select_preselected_character,
};
use oteryn_foundation::CancellationToken;
use std::sync::{
    Arc,
    atomic::{AtomicBool, AtomicU64, Ordering},
    mpsc::{self, Receiver, SyncSender},
};
use std::time::{Duration, Instant};

const POLL: Duration = Duration::from_millis(50);
const MAX_ROWS: usize = 64;

pub struct SelectionRequest {
    pub id: u64,
    pub rows: Vec<CharacterRow>,
    pub preselect: String,
    cancellation: CancellationToken,
    reply: Option<SyncSender<SelectionAction>>,
    epoch: u64,
    expires_at: Option<Instant>,
}

impl SelectionRequest {
    pub fn training_only(&self) -> bool {
        self.reply.is_none()
    }
}

pub struct TopologyRequest {
    pub id: u64,
    pub worlds: Vec<WorldChoice>,
    pub suggested_world: String,
    pub invalid: bool,
    cancellation: CancellationToken,
    reply: SyncSender<TopologySelection>,
    epoch: u64,
    expires_at: Option<Instant>,
}

/// Receiver stays on the UI thread. The callback owns no core or mailbox lock.
pub struct SelectionBridge {
    pub chosen_directory: bool,
    /// The World and Channel of the session that ended; its chooser is answered with them.
    pub return_to: Option<TopologySelection>,
    requests: Receiver<SelectionRequest>,
    topology_sender: SyncSender<TopologyRequest>,
    topology_requests: Receiver<TopologyRequest>,
    topology_pending: Option<TopologyRequest>,
    timeout: Duration,
    pending: Option<SelectionRequest>,
    preview_reply: Option<Receiver<SelectionAction>>,
    responses_paused: bool,
    submit_preselection: bool,
    sequence: Arc<AtomicU64>,
    training_result: Option<Vec<TrainingSelection>>,
    worlds: Vec<(String, String)>,
    closed: Arc<AtomicBool>,
    epoch: Arc<AtomicU64>,
}
impl SelectionBridge {
    pub fn new() -> (Self, CharacterSelector) {
        Self::with_timeout(Duration::from_secs(300))
    }
    fn with_timeout(timeout: Duration) -> (Self, CharacterSelector) {
        let (sender, requests) = mpsc::sync_channel(1);
        let (topology_sender, topology_requests) = mpsc::sync_channel(1);
        let closed = Arc::new(AtomicBool::new(false));
        let callback_closed = closed.clone();
        let epoch = Arc::new(AtomicU64::new(1));
        let callback_epoch = epoch.clone();
        let sequence = Arc::new(AtomicU64::new(1));
        let callback_sequence = sequence.clone();
        let callback: CharacterSelector = Arc::new(move |rows, preselect, cancellation| {
            if callback_closed.load(Ordering::Acquire)
                || cancellation.is_cancelled()
                || rows.len() > MAX_ROWS
            {
                return SelectionAction::Cancel;
            }
            let current_epoch = callback_epoch.load(Ordering::Acquire);
            let expires_at = Instant::now()
                .checked_add(timeout)
                .unwrap_or_else(Instant::now);
            let Some(id) = next_id(&callback_sequence, &callback_closed) else {
                return SelectionAction::Cancel;
            };
            let (reply, result) = mpsc::sync_channel(1);
            let request = SelectionRequest {
                id,
                rows: rows.to_vec(),
                preselect: preselect.into(),
                cancellation: cancellation.clone(),
                reply: Some(reply),
                epoch: current_epoch,
                expires_at: Some(expires_at),
            };
            if sender.try_send(request).is_err() {
                return SelectionAction::Cancel;
            }
            loop {
                if cancellation.is_cancelled()
                    || callback_closed.load(Ordering::Acquire)
                    || callback_epoch.load(Ordering::Acquire) != current_epoch
                    || Instant::now() >= expires_at
                {
                    return SelectionAction::Cancel;
                }
                match result.recv_timeout(POLL) {
                    Ok(action) => {
                        return if cancellation.is_cancelled()
                            || callback_closed.load(Ordering::Acquire)
                            || callback_epoch.load(Ordering::Acquire) != current_epoch
                            || Instant::now() >= expires_at
                        {
                            SelectionAction::Cancel
                        } else {
                            action
                        };
                    }
                    Err(mpsc::RecvTimeoutError::Timeout) => {}
                    Err(mpsc::RecvTimeoutError::Disconnected) => return SelectionAction::Cancel,
                }
            }
        });
        (
            Self {
                requests,
                topology_sender,
                topology_requests,
                topology_pending: None,
                timeout,
                pending: None,
                chosen_directory: false,
                return_to: None,
                preview_reply: None,
                responses_paused: false,
                submit_preselection: false,
                sequence,
                training_result: None,
                worlds: Vec::new(),
                closed,
                epoch,
            },
            callback,
        )
    }
    pub fn topology_selector(&self) -> TopologySelector {
        let sender = self.topology_sender.clone();
        let closed = self.closed.clone();
        let epoch = self.epoch.clone();
        let sequence = self.sequence.clone();
        let timeout = self.timeout;
        Arc::new(move |worlds, suggested_world, invalid, cancellation| {
            let id = next_id(&sequence, &closed)?;
            let current_epoch = epoch.load(Ordering::Acquire);
            let expires_at = Instant::now().checked_add(timeout)?;
            let active = || {
                !closed.load(Ordering::Acquire)
                    && !cancellation.is_cancelled()
                    && epoch.load(Ordering::Acquire) == current_epoch
                    && Instant::now() < expires_at
            };
            if !active() {
                return None;
            }
            let (reply, result) = mpsc::sync_channel(1);
            sender
                .try_send(TopologyRequest {
                    id,
                    worlds: worlds.to_vec(),
                    suggested_world: suggested_world.into(),
                    invalid,
                    cancellation: cancellation.clone(),
                    reply,
                    epoch: current_epoch,
                    expires_at: Some(expires_at),
                })
                .ok()?;
            while active() {
                match result.recv_timeout(POLL) {
                    Ok(selection) => return active().then_some(selection),
                    Err(mpsc::RecvTimeoutError::Timeout) => {}
                    Err(mpsc::RecvTimeoutError::Disconnected) => return None,
                }
            }
            None
        })
    }

    fn topology_active(&self, request: &TopologyRequest) -> bool {
        !request.cancellation.is_cancelled()
            && request.epoch == self.epoch.load(Ordering::Acquire)
            && request.expires_at.is_none_or(|t| Instant::now() < t)
    }

    pub fn topology_pending(&self) -> Option<&TopologyRequest> {
        self.topology_pending
            .as_ref()
            .filter(|request| self.topology_active(request))
    }

    pub fn respond_topology(&mut self, id: u64, world: usize, channel: usize) {
        if self.responses_paused {
            return;
        }
        let Some(request) = self.topology_pending().filter(|request| request.id == id) else {
            return;
        };
        let Some(world) = request.worlds.get(world) else {
            return;
        };
        let Some(channel) = world.channels.get(channel) else {
            return;
        };
        let selection = TopologySelection {
            world_id: world.id.clone(),
            channel_id: channel.id.clone(),
        };
        if let Some(request) = self.topology_pending.take() {
            self.chosen_directory = request.reply.try_send(selection).is_ok();
        }
    }

    pub fn open_training(&mut self, rows: &[CharacterRow], preselect: &str) {
        if self.pending.is_some() || rows.is_empty() || rows.len() > MAX_ROWS {
            return;
        }
        let Some(id) = next_id(&self.sequence, &self.closed) else {
            return;
        };
        self.pending = Some(SelectionRequest {
            id,
            rows: rows.to_vec(),
            preselect: preselect.into(),
            cancellation: CancellationToken::new(),
            reply: None,
            epoch: self.epoch.load(Ordering::Acquire),
            expires_at: Some(Instant::now() + Duration::from_secs(300)),
        });
    }

    pub fn take_training(&mut self) -> Option<Vec<TrainingSelection>> {
        self.training_result.take()
    }
    /// A local request uses a reserved ID and never enters the admission worker.
    pub fn open_preview(&mut self, rows: Vec<CharacterRow>, preselect: &str) {
        let (reply, result) = mpsc::sync_channel(1);
        self.preview_reply = Some(result);
        self.pending = Some(SelectionRequest {
            id: u64::MAX,
            rows,
            preselect: preselect.into(),
            cancellation: CancellationToken::new(),
            epoch: self.epoch.load(Ordering::Acquire),
            expires_at: None,
            reply: Some(reply),
        });
    }
    pub fn preview_active(&self) -> bool {
        self.preview_reply.is_some()
    }
    pub fn take_preview_result(&mut self) -> Option<SelectionAction> {
        let receiver = self.preview_reply.as_ref()?;
        let action = match receiver.try_recv() {
            Ok(action) => action,
            Err(mpsc::TryRecvError::Disconnected) => SelectionAction::Cancel,
            Err(mpsc::TryRecvError::Empty) => return None,
        };
        self.preview_reply = None;
        Some(action)
    }

    /// Names from the accepted character picker, retained until the character scope ends.
    pub fn known_worlds(&self) -> &[(String, String)] {
        &self.worlds
    }
    /// Resolve the sign-in's preselection before it can become an interactive picker.
    pub fn submit_preselection_on_login(&mut self) {
        self.submit_preselection = true;
    }

    pub fn pending(&self) -> Option<&SelectionRequest> {
        if self.submit_preselection {
            return None;
        }
        self.current_request()
    }

    fn current_request(&self) -> Option<&SelectionRequest> {
        self.pending.as_ref().filter(|request| {
            !request.cancellation.is_cancelled()
                && request.epoch == self.epoch.load(Ordering::Acquire)
                && request
                    .expires_at
                    .is_none_or(|deadline| Instant::now() < deadline)
        })
    }
    /// Returns whether visible request identity changed; canceled rows never enter the UI.
    pub fn poll(&mut self) -> bool {
        let before = self.pending().map(|r| r.id);
        if self.topology_pending().is_none() {
            self.topology_pending = None;
        }
        while let Ok(request) = self.topology_requests.try_recv() {
            if self.topology_pending.is_none() && self.topology_active(&request) {
                let paused = self.responses_paused;
                let known = self.return_to.take().filter(|last| {
                    !paused
                        && !request.invalid
                        && request.worlds.iter().any(|world| {
                            world.id == last.world_id
                                && world.channels.iter().any(|c| c.id == last.channel_id)
                        })
                });
                if let Some(last) = known {
                    self.chosen_directory = request.reply.try_send(last).is_ok();
                } else {
                    self.topology_pending = Some(request);
                }
            }
        }
        if self.pending.as_ref().is_some_and(|r| {
            r.cancellation.is_cancelled()
                || r.expires_at
                    .is_some_and(|deadline| Instant::now() >= deadline)
        }) {
            self.pending = None;
        }
        while let Ok(request) = self.requests.try_recv() {
            if request.cancellation.is_cancelled()
                || request.epoch != self.epoch.load(Ordering::Acquire)
                || request
                    .expires_at
                    .is_some_and(|deadline| Instant::now() >= deadline)
            {
                continue;
            }
            if self.pending.is_none() {
                self.pending = Some(request);
            }
            // An overlapping invocation is refused by dropping its reply sender.
        }
        if self.submit_preselection
            && !self.responses_paused
            && let Some(request) = self.current_request()
        {
            let action = (!request.rows.is_empty())
                .then(|| select_preselected_character(&request.rows, &request.preselect));
            self.submit_preselection = false;
            if let Some(action) = action {
                self.reply(action);
            }
        }
        before != self.pending().map(|r| r.id)
    }
    pub fn pause_responses(&mut self, paused: bool) {
        self.responses_paused = paused;
    }

    pub fn respond(&mut self, id: u64, action: SelectionAction) -> bool {
        if self.responses_paused {
            return false;
        }
        let Some(request) = self.pending() else {
            return false;
        };
        if request.id != id || !allowed(request, &action) {
            return false;
        }
        if self.preview_active() && action == SelectionAction::Refresh {
            return true;
        }
        self.reply(action)
    }

    fn reply(&mut self, action: SelectionAction) -> bool {
        let Some(request) = self.pending.take() else {
            return false;
        };
        let Some(reply) = request.reply else {
            if let SelectionAction::TrainMany { characters } = action {
                self.training_result = Some(characters);
            }
            return true;
        };
        if self.preview_active() {
            return reply.try_send(action).is_ok();
        }
        let mut worlds = Vec::new();
        if matches!(action, SelectionAction::Play { .. }) {
            for row in &request.rows {
                if row.available
                    && !row.world_name.trim().is_empty()
                    && !worlds.iter().any(|(id, _)| id == &row.character.world_id)
                {
                    worlds.push((row.character.world_id.clone(), row.world_name.clone()));
                }
            }
            worlds.sort_by(|a, b| a.1.cmp(&b.1).then_with(|| a.0.cmp(&b.0)));
        }
        if reply.try_send(action).is_err() {
            return false;
        }
        self.worlds = worlds;
        true
    }
    /// Takes the names of an admission; an admission without any keeps the known ones.
    pub fn set_known_worlds(&mut self, worlds: &[(String, String)]) {
        if !worlds.is_empty() {
            self.worlds = worlds.to_vec();
        }
    }
    pub fn clear_known_worlds(&mut self) {
        self.worlds.clear();
    }
    pub fn cancel(&mut self) {
        self.chosen_directory = false;
        self.return_to = None;
        self.submit_preselection = false;
        if self.epoch.fetch_add(1, Ordering::AcqRel) == u64::MAX {
            self.closed.store(true, Ordering::Release);
        }
        self.pending = None;
        self.training_result = None;
        while self.requests.try_recv().is_ok() {}
        self.topology_pending = None;
        while self.topology_requests.try_recv().is_ok() {}
    }
}
impl Drop for SelectionBridge {
    fn drop(&mut self) {
        self.closed.store(true, Ordering::Release);
        self.cancel();
    }
}
fn next_id(sequence: &AtomicU64, closed: &AtomicBool) -> Option<u64> {
    if closed.load(Ordering::Acquire) {
        return None;
    }
    let id = sequence.fetch_add(1, Ordering::Relaxed);
    if id == 0 || id == u64::MAX {
        closed.store(true, Ordering::Release);
        return None;
    }
    Some(id)
}

fn allowed(request: &SelectionRequest, action: &SelectionAction) -> bool {
    if request.training_only()
        && !matches!(
            action,
            SelectionAction::TrainMany { .. } | SelectionAction::Cancel
        )
    {
        return false;
    }
    match action {
        SelectionAction::Play {
            character_id,
            channel_id,
        }
        | SelectionAction::Train {
            character_id,
            channel_id,
        } => request.rows.iter().any(|row| {
            row.available
                && &row.character.character_id == character_id
                && channel_id
                    .as_ref()
                    .is_none_or(|id| row.channels.iter().any(|channel| &channel.id == id))
        }),
        SelectionAction::PreselectedCharacterUnavailable => false,
        SelectionAction::Cancel
        | SelectionAction::Refresh
        | SelectionAction::Worlds
        | SelectionAction::Create
        | SelectionAction::AccountServices => true,
        SelectionAction::TrainMany { characters } => {
            let mut seen = std::collections::HashSet::new();
            !characters.is_empty()
                && characters.len() <= request.rows.len()
                && characters.iter().all(|selection| {
                    seen.insert(selection.character_id.as_str())
                        && request.rows.iter().any(|row| {
                            row.available
                                && row.character.character_id == selection.character_id
                                && selection.channel_id.as_ref().is_none_or(|id| {
                                    row.channels.iter().any(|channel| &channel.id == id)
                                })
                        })
                })
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use oteryn_platform_client::native_login::{CharacterAvailability, OwnerCharacter};
    use std::{thread, time::Instant};
    type TestResult = Result<(), Box<dyn std::error::Error>>;
    fn rows() -> Vec<CharacterRow> {
        vec![CharacterRow {
            character: OwnerCharacter {
                level: None,
                vocation: None,
                character_id: "character".into(),
                world_id: "world".into(),
                name: "Server name".into(),
                availability: CharacterAvailability::Available,
            },
            world_name: "Server world".into(),
            channels: vec![crate::character_selection::ChannelChoice {
                ping: Default::default(),
                id: "channel".into(),
                name: "Server channel".into(),
                pvp_type: oteryn_platform_contracts::DirectoryPvpType::OptionalPvp,
                region: "EU".into(),
            }],
            available: true,
        }]
    }
    fn wait(bridge: &mut SelectionBridge) -> Result<u64, &'static str> {
        let deadline = Instant::now() + Duration::from_secs(3);
        while Instant::now() < deadline {
            bridge.poll();
            if let Some(request) = bridge.pending() {
                return Ok(request.id);
            }
            thread::yield_now();
        }
        Err("selector request did not reach UI")
    }
    #[test]
    fn in_world_training_picker_only_confirms_owned_batches_and_cancel_stays_in_play() -> TestResult
    {
        let (mut bridge, _) = SelectionBridge::new();
        let mut characters = rows();
        let mut second = characters[0].clone();
        second.character.character_id = "second".into();
        characters.push(second);
        bridge.open_training(&characters, "character");
        let id = bridge.pending().ok_or("training picker")?.id;
        assert!(!bridge.respond(
            id,
            SelectionAction::Play {
                character_id: "character".into(),
                channel_id: None,
            }
        ));
        assert!(bridge.respond(id, SelectionAction::Cancel));
        assert!(bridge.take_training().is_none());

        bridge.open_training(&characters, "character");
        let fresh = bridge.pending().ok_or("fresh training picker")?.id;
        let batch = vec![
            TrainingSelection {
                character_id: "second".into(),
                channel_id: None,
            },
            TrainingSelection {
                character_id: "character".into(),
                channel_id: Some("channel".into()),
            },
        ];
        let action = SelectionAction::TrainMany {
            characters: batch.clone(),
        };
        assert!(!bridge.respond(id, action.clone()));
        assert!(bridge.respond(fresh, action));
        assert_eq!(bridge.take_training(), Some(batch));
        assert!(bridge.take_training().is_none());
        Ok(())
    }

    #[test]
    fn accepted_picker_worlds_are_sorted_deduplicated_and_scoped() -> TestResult {
        let (mut bridge, callback) = SelectionBridge::new();
        let worker = thread::spawn(move || {
            let mut offered = rows();
            let mut alpha = offered[0].clone();
            alpha.character.world_id = "alpha".into();
            alpha.world_name = "Alpha".into();
            offered.push(alpha.clone());
            offered.push(alpha);
            let mut unavailable = offered[0].clone();
            unavailable.available = false;
            unavailable.character.world_id = "hidden".into();
            offered.push(unavailable);
            callback(&offered, "", CancellationToken::new())
        });
        let id = wait(&mut bridge)?;
        assert!(bridge.known_worlds().is_empty());
        assert!(bridge.respond(
            id,
            SelectionAction::Play {
                character_id: "character".into(),
                channel_id: None,
            }
        ));
        assert!(matches!(
            worker.join().map_err(|_| "picker panicked")?,
            SelectionAction::Play { .. }
        ));
        assert_eq!(
            bridge.known_worlds(),
            &[
                ("alpha".into(), "Alpha".into()),
                ("world".into(), "Server world".into()),
            ]
        );
        // Admission cancels the picker while keeping the accepted names.
        bridge.cancel();
        assert_eq!(bridge.known_worlds().len(), 2);
        bridge.clear_known_worlds();
        assert!(bridge.known_worlds().is_empty());
        Ok(())
    }
    #[test]
    fn an_open_question_keeps_the_last_channel_from_being_entered() -> TestResult {
        let (mut bridge, _) = SelectionBridge::new();
        bridge.return_to = Some(TopologySelection {
            world_id: "world".into(),
            channel_id: "channel".into(),
        });
        bridge.pause_responses(true);
        let worlds = [WorldChoice {
            id: "world".into(),
            name: "World".into(),
            channels: rows().remove(0).channels,
        }];
        let selector = bridge.topology_selector();
        let cancellation = CancellationToken::new();
        let token = cancellation.clone();
        let worker = std::thread::spawn(move || selector(&worlds, "world", false, token));
        let deadline = Instant::now() + Duration::from_secs(5);
        while bridge.topology_pending().is_none() && !worker.is_finished() {
            assert!(Instant::now() < deadline, "the chooser never came");
            bridge.poll();
            std::thread::yield_now();
        }
        assert!(
            bridge.topology_pending().is_some(),
            "the chooser waits for the player"
        );
        cancellation.cancel();
        assert!(worker.join().map_err(|_| "worker")?.is_none());
        Ok(())
    }

    #[test]
    fn expired_callback_returns_cancel_without_an_orphan_picker() -> TestResult {
        let (mut bridge, callback) = SelectionBridge::with_timeout(Duration::ZERO);
        let worker = thread::spawn(move || callback(&rows(), "", CancellationToken::new()));
        assert_eq!(
            worker.join().map_err(|_| "worker")?,
            SelectionAction::Cancel
        );
        bridge.poll();
        assert!(bridge.pending().is_none());
        Ok(())
    }
    #[test]
    fn callback_real_rows_and_channel_choice_return_once() -> TestResult {
        let (mut bridge, callback) = SelectionBridge::new();
        let handle =
            thread::spawn(move || callback(&rows(), "character", CancellationToken::new()));
        let id = wait(&mut bridge)?;
        assert_eq!(
            bridge.pending().ok_or("request")?.rows[0].character.name,
            "Server name"
        );
        let action = SelectionAction::Play {
            character_id: "character".into(),
            channel_id: Some("channel".into()),
        };
        assert!(bridge.respond(id, action.clone()));
        assert!(!bridge.respond(id, action.clone()));
        assert_eq!(
            handle.join().map_err(|_| "selector worker panicked")?,
            action
        );
        Ok(())
    }
    #[test]
    fn foreign_unavailable_and_unmigrated_actions_never_return_play() -> TestResult {
        let (mut bridge, callback) = SelectionBridge::new();
        let handle = thread::spawn(move || callback(&rows(), "", CancellationToken::new()));
        let id = wait(&mut bridge)?;
        for action in [
            SelectionAction::Play {
                character_id: "foreign".into(),
                channel_id: None,
            },
            SelectionAction::Play {
                character_id: "character".into(),
                channel_id: Some("foreign".into()),
            },
            SelectionAction::Train {
                character_id: "foreign".into(),
                channel_id: None,
            },
            SelectionAction::TrainMany {
                characters: Vec::new(),
            },
        ] {
            assert!(!bridge.respond(id, action));
        }
        bridge.pending.as_mut().ok_or("request")?.rows[0].available = false;
        assert!(!bridge.respond(
            id,
            SelectionAction::Play {
                character_id: "character".into(),
                channel_id: None
            }
        ));
        assert!(bridge.respond(id, SelectionAction::Cancel));
        assert_eq!(
            handle.join().map_err(|_| "worker")?,
            SelectionAction::Cancel
        );
        Ok(())
    }
    #[test]
    fn cancellation_shutdown_and_old_reply_cannot_select_next_request() -> TestResult {
        let (mut bridge, callback) = SelectionBridge::new();
        let token = CancellationToken::new();
        let worker_token = token.clone();
        let first = callback.clone();
        let handle = thread::spawn(move || first(&rows(), "", worker_token));
        let old = wait(&mut bridge)?;
        token.cancel();
        assert_eq!(
            handle.join().map_err(|_| "worker")?,
            SelectionAction::Cancel
        );
        bridge.poll();
        assert!(bridge.pending().is_none());
        let handle = thread::spawn(move || callback(&rows(), "", CancellationToken::new()));
        let fresh = wait(&mut bridge)?;
        assert_ne!(old, fresh);
        assert!(!bridge.respond(old, SelectionAction::Refresh));
        drop(bridge);
        assert_eq!(
            handle.join().map_err(|_| "worker")?,
            SelectionAction::Cancel
        );
        Ok(())
    }
    #[test]
    fn cancel_dismisses_waiting_callback_and_refresh_uses_fresh_request() -> TestResult {
        let (mut bridge, callback) = SelectionBridge::new();
        let first = callback.clone();
        let handle = thread::spawn(move || first(&rows(), "", CancellationToken::new()));
        let old = wait(&mut bridge)?;
        bridge.cancel();
        assert_eq!(
            handle.join().map_err(|_| "worker")?,
            SelectionAction::Cancel
        );
        let handle = thread::spawn(move || callback(&rows(), "", CancellationToken::new()));
        let fresh = wait(&mut bridge)?;
        assert_ne!(old, fresh);
        assert!(bridge.respond(fresh, SelectionAction::Refresh));
        assert_eq!(
            handle.join().map_err(|_| "worker")?,
            SelectionAction::Refresh
        );
        Ok(())
    }
}
