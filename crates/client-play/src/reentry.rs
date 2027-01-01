//! Window-independent native entry lifecycle.
mod device;

use crate::play::{PlayLink, PlayView};
use crate::{AdmittedSession, ClientBootstrap, GameplayEntryError};
use oteryn_client_runtime::connection::AdmissionWait;
use oteryn_client_ui::login_queue::QueueWait;
use oteryn_foundation::{Cancellable, CancellationToken, cancellable};
use oteryn_input_actions::{ButtonState, NormalizedInputEvent};
use oteryn_platform_client::native_login::PublicClass;
use std::sync::{
    Arc,
    mpsc::{self, Receiver, TryRecvError},
};
use std::time::Instant;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum EntryState {
    Offline,
    Entering,
    Playing,
}

impl EntryState {
    fn begin(&mut self) -> bool {
        if *self != Self::Offline {
            return false;
        }
        *self = Self::Entering;
        true
    }

    fn finish(&mut self, admitted: bool) {
        *self = if admitted {
            Self::Playing
        } else {
            Self::Offline
        };
    }
}

/// One attempt at a time on the existing runtime. Every request starts native entry afresh;
/// no credential, ticket, grant or admitted stream is retained for the next attempt.
pub struct Reentry {
    bulletin: Option<String>,
    client: ClientBootstrap,
    state: EntryState,
    /// The last attempt failed: the next one shows the choosers instead of quick login.
    entry_failed: bool,
    attempt_cancellation: Option<CancellationToken>,
    browser_delivery: Arc<crate::native_entry::BrowserEpoch>,
    progress: Option<tokio::sync::watch::Receiver<Option<AdmissionWait>>>,
    world_info: Option<tokio::sync::watch::Receiver<Option<String>>>,
    waiting: Option<(AdmissionWait, QueueWait)>,
    last_wait_text: Option<String>,
    pending: Option<Receiver<Result<AdmittedSession, GameplayEntryError>>>,
    revocations: Vec<device::Revocation>,
    admitted_target: Option<crate::character_selection::TopologySelection>,
    /// The character of the last admission: a Channel switch keeps it.
    admitted_character: Option<String>,
    training_completion: Option<Box<dyn Fn() -> bool + Send>>,
    #[cfg(bevy_shell)]
    training_roster: Vec<crate::character_selection::CharacterRow>,
    #[cfg(bevy_shell)]
    training_preselect: String,
    #[cfg(bevy_shell)]
    world_names: Vec<(String, String)>,
}

impl Reentry {
    /// Whether native admission is pending, including a queued training character.
    pub fn is_entering(&self) -> bool {
        self.state == EntryState::Entering
    }

    #[cfg(all(target_os = "linux", bevy_shell))]
    pub fn take_storage_notice(&self) -> bool {
        self.client
            .native_login
            .as_ref()
            .is_some_and(|config| config.device_sessions.take_storage_notice())
    }

    pub fn take_bulletin(&mut self) -> Option<String> {
        self.bulletin.take()
    }
    pub fn new(client: ClientBootstrap) -> Self {
        Self {
            bulletin: None,
            client,
            state: EntryState::Offline,
            entry_failed: false,
            attempt_cancellation: None,
            browser_delivery: Arc::default(),
            progress: None,
            world_info: None,
            waiting: None,
            last_wait_text: None,
            pending: None,
            training_completion: None,
            admitted_target: None,
            admitted_character: None,
            #[cfg(bevy_shell)]
            training_roster: Vec::new(),
            #[cfg(bevy_shell)]
            training_preselect: String::new(),
            #[cfg(bevy_shell)]
            world_names: Vec::new(),
            revocations: Vec::new(),
        }
    }

    /// Applies edited settings only while offline; the runtime is reused.
    pub fn configure(&mut self, mut config: crate::NativeLoginConfig) -> bool {
        if self.state != EntryState::Offline {
            return false;
        }
        if let Some(previous) = &self.client.native_login
            && previous.platform_url == config.platform_url
            && previous.oauth_client_id == config.oauth_client_id
        {
            config.device_sessions = previous.device_sessions.clone();
        } else if let Some(previous) = self
            .revocations
            .iter()
            .find(|previous| previous.matches(&config))
        {
            previous.reuse_device(&mut config);
        }
        self.client.set_native_login(config);
        true
    }

    #[cfg(bevy_shell)]
    pub fn set_session_options(&mut self, options: crate::play::MiscellaneousPreferences) {
        if let Some(config) = &mut self.client.native_login {
            config.session_options = Some(options);
        }
    }

    /// Starts one attempt without blocking the window. Existing native entry owns bounded
    /// admission retries; only the owner of a lost session repeats whole attempts.
    pub fn request(&mut self) -> bool {
        self.request_entry(false)
    }

    #[cfg(bevy_shell)]
    pub fn request_picker(&mut self) -> bool {
        self.request_entry(true)
    }

    /// Opens the character list with the sign-in that this run holds, after a session that did
    /// not end with a logout. Without one it starts nothing, and it never opens the browser.
    #[cfg(bevy_shell)]
    pub fn return_to_characters(&mut self) -> bool {
        let Some(config) = &mut self.client.native_login else {
            return false;
        };
        if !config.device_sessions.holds_session() {
            return false;
        }
        config.reconnect_only = true;
        let started = self.request_picker();
        if let Some(config) = &mut self.client.native_login {
            config.reconnect_only = false;
        }
        started
    }

    pub(crate) fn prepare_attempt(
        mut config: crate::NativeLoginConfig,
        require_character_picker: bool,
    ) -> crate::NativeLoginConfig {
        // Route explicit sign-in to the selector for automatic entry.
        config.require_character_picker = require_character_picker
            || (!config.character_id.is_empty() && config.channel_switch.is_none());
        if require_character_picker {
            config.training_queue.clear();
            // The preselection belongs to the login; this list is for any character.
            config.character_id.clear();
        }
        config
    }

    fn request_entry(&mut self, require_character_picker: bool) -> bool {
        if !self.state.begin() {
            return false;
        }
        let (sender, receiver) = mpsc::channel();
        self.pending = Some(receiver);
        let mut config = self
            .client
            .native_login
            .clone()
            .map(|config| Self::prepare_attempt(config, require_character_picker));
        if std::mem::take(&mut self.entry_failed)
            && let Some(config) = &mut config
        {
            config.require_character_picker = true;
        }
        let cancellation = self.client.runtime.cancellation();
        let attempt_cancellation = CancellationToken::new();
        self.attempt_cancellation = Some(attempt_cancellation.clone());
        if let Some(config) = &mut config {
            std::mem::take(&mut self.browser_delivery).close();
            config.open_browser = self.browser_delivery.opener(config);
        }
        let (progress, updates) = tokio::sync::watch::channel(None);
        self.progress = Some(updates);
        let world_info = if cfg!(bevy_shell) {
            let (sender, receiver) = tokio::sync::watch::channel(None);
            self.world_info = Some(receiver);
            Some(sender)
        } else {
            None
        };
        self.waiting = None;
        self.last_wait_text = None;
        // Dropping the sender on a stopped runtime is handled as a public refusal by poll.
        let revocation = self.revocation_for_entry();
        let _task = self.client.runtime.spawn(async move {
            let work = async {
                if let Some(mut revocation) = revocation {
                    let _ = revocation.wait_for(Option::is_some).await;
                }
                match config {
                    Some(config) => {
                        crate::native_entry::enter_observed(
                            &config,
                            attempt_cancellation.clone(),
                            Some(progress),
                            world_info,
                        )
                        .await
                    }
                    None => Err(GameplayEntryError::NativeProtocolUnavailable),
                }
            };
            let result = match cancellable(
                cancellation,
                cancellable(attempt_cancellation.clone(), work),
            )
            .await
            {
                Cancellable::Completed(Cancellable::Completed(result)) => result,
                _ => Err(GameplayEntryError::Rejected(
                    PublicClass::SessionUnavailable,
                )),
            };
            let _ = sender.send(result);
        });
        true
    }

    /// chsw (capability 512): the fresh admission of a Channel switch, into `channel_id` of the
    /// same World for `character_id`, without the character picker. A character other than the
    /// admitted one is refused before any request leaves the client.
    pub fn request_switch(&mut self, character_id: String, channel_id: String) -> bool {
        let Some(config) = self.client.native_login.as_mut() else {
            return false;
        };
        if self
            .admitted_character
            .as_ref()
            .is_some_and(|admitted| *admitted != character_id)
        {
            return self.refuse_entry();
        }
        config.switch_world = self
            .admitted_target
            .as_ref()
            .map(|target| target.world_id.clone());
        config.channel_switch = Some((character_id, channel_id));
        let started = self.request();
        if let Some(config) = self.client.native_login.as_mut() {
            config.channel_switch = None;
            config.switch_world = None;
        }
        started
    }

    /// The World and Channel of the last admission.
    #[cfg(bevy_shell)]
    pub fn last_topology(&self) -> Option<crate::character_selection::TopologySelection> {
        self.admitted_target.clone()
    }

    /// Offline, with the character and Channel of an earlier admission to return to.
    #[cfg(bevy_shell)]
    pub fn can_reconnect(&self) -> bool {
        self.state == EntryState::Offline
            && self.client.native_login.is_some()
            && self.admitted_character.is_some()
            && self.admitted_target.is_some()
    }

    #[cfg(bevy_shell)]
    pub fn reconnect_last(&mut self) -> bool {
        let (Some(character), Some(target)) = (
            self.admitted_character.clone(),
            self.admitted_target.clone(),
        ) else {
            return false;
        };
        let Some(config) = self.client.native_login.as_mut() else {
            return false;
        };
        config.reconnect_only = true;
        let started = self.request_switch(character, target.channel_id);
        if let Some(config) = self.client.native_login.as_mut() {
            config.reconnect_only = false;
        }
        started
    }

    /// An attempt that ends as a refusal at the next poll, without any network work.
    fn refuse_entry(&mut self) -> bool {
        if !self.state.begin() {
            return false;
        }
        let (sender, receiver) = mpsc::channel();
        let _ = sender.send(Err(GameplayEntryError::Rejected(PublicClass::RetryLogin)));
        self.pending = Some(receiver);
        true
    }

    /// Emits only changed countdown text, so a slow form cannot accumulate frame-rate updates.
    pub fn poll_wait(&mut self, now: Instant) -> Option<String> {
        if self.state != EntryState::Entering {
            return None;
        }
        let text = if self
            .attempt_cancellation
            .as_ref()
            .is_some_and(CancellationToken::is_cancelled)
        {
            tr!("Cancelling sign-in…").to_owned()
        } else {
            let wait = (*self.progress.as_mut()?.borrow_and_update())?;
            // The optional World query starts only after admission. The queue
            // must remain visible and cancellable while that sender is idle.
            if self
                .waiting
                .as_ref()
                .is_none_or(|(held, _)| held.started != wait.started)
            {
                self.waiting = Some((
                    wait,
                    QueueWait::new(wait.queue_position, wait.started, wait.retry_in),
                ));
            }
            let (_, queue) = self.waiting.as_ref()?;
            if wait.code == 1115 {
                queue.text(now)
            } else {
                lfmt!(
                    "Admission not ready. Retrying in {}s.",
                    queue.remaining_seconds(now)
                )
            }
        };
        if self.last_wait_text.as_ref() == Some(&text) {
            return None;
        }
        self.last_wait_text = Some(text.clone());
        Some(text)
    }

    #[cfg(bevy_shell)]
    pub fn world_info_text(&self) -> Option<String> {
        self.world_info.as_ref()?.borrow().clone()
    }

    #[cfg(bevy_shell)]
    pub fn take_world_info(&mut self) -> Option<String> {
        self.world_info.take()?.borrow().clone()
    }

    /// Both initial admission and subsequent admissions start play through this same path.
    pub fn poll(&mut self) -> Option<Result<(PlayView, PlayLink), GameplayEntryError>> {
        self.poll_with_admission(|_| ())
            .map(|result| result.map(|(view, link, ())| (view, link)))
    }

    /// Projects admission details for the caller before the session moves into play.
    pub fn poll_with_admission<T>(
        &mut self,
        project: impl FnOnce(&AdmittedSession) -> T,
    ) -> Option<Result<(PlayView, PlayLink, T), GameplayEntryError>> {
        let result = match self.pending.as_ref()?.try_recv() {
            Ok(result) => result,
            Err(TryRecvError::Empty) => return None,
            Err(TryRecvError::Disconnected) => Err(GameplayEntryError::Rejected(
                PublicClass::SessionUnavailable,
            )),
        };
        // Cancel and poll are serialized by the UI owner. A completed worker may have
        // queued its result just before cancellation. Keep gate refusals and discard
        // any result that could start play or allow another sign-in immediately.
        let result = if !matches!(
            &result,
            Err(GameplayEntryError::ClientUpdateRequired { .. }
                | GameplayEntryError::Maintenance { .. }
                | GameplayEntryError::Rejected(PublicClass::ClientUpdateRequired))
        ) && self
            .attempt_cancellation
            .as_ref()
            .is_some_and(CancellationToken::is_cancelled)
        {
            self.world_info = None;
            Err(GameplayEntryError::Rejected(
                PublicClass::SessionUnavailable,
            ))
        } else {
            result
        };
        self.pending = None;
        self.progress = None;
        self.waiting = None;
        self.last_wait_text = None;
        let result = result.and_then(|admitted| {
            let bulletin = admitted.bulletin().map(str::to_owned);
            #[cfg(bevy_shell)]
            {
                self.training_preselect = admitted.character_id().to_owned();
                self.training_roster = admitted.roster.clone();
                self.world_names = admitted.worlds.clone();
            }
            let target = crate::character_selection::TopologySelection {
                world_id: admitted.world_id().to_owned(),
                channel_id: admitted.channel_id().to_owned(),
            };
            let character = admitted.character_id().to_owned();
            let details = project(&admitted);
            let (view, link) = self.client.start_play(admitted)?;
            self.admitted_target = Some(target);
            self.admitted_character = Some(character);
            #[cfg(bevy_shell)]
            if self.world_info_text().is_none()
                && let Some(updates) = self.world_info.take()
            {
                let _ = self.client.runtime.spawn(link.receive_world_info(updates));
            }
            self.bulletin = bulletin;
            Ok((view, link, details))
        });
        self.training_completion = result.as_ref().ok().map(|(_, link, _)| {
            Box::new(link.training_completion()) as Box<dyn Fn() -> bool + Send>
        });
        if result.is_err()
            && let Some(config) = &self.client.native_login
        {
            config.training_queue.clear();
        }
        if result.is_err()
            && let Some(cancel) = self.attempt_cancellation.take()
        {
            std::mem::take(&mut self.browser_delivery).close();
            cancel.cancel();
        }
        self.entry_failed = result.is_err();
        self.state.finish(result.is_ok());
        Some(result)
    }

    #[cfg(bevy_shell)]
    pub fn training_roster(&self) -> (&[crate::character_selection::CharacterRow], &str) {
        (&self.training_roster, &self.training_preselect)
    }

    #[cfg(bevy_shell)]
    pub fn world_names(&self) -> &[(String, String)] {
        &self.world_names
    }

    #[cfg(bevy_shell)]
    pub fn accepts_training_batch(
        &self,
        batch: &[crate::character_selection::TrainingSelection],
    ) -> bool {
        self.state == EntryState::Playing
            && self.admitted_target.as_ref().is_some_and(|target| {
                crate::character_selection::TrainingQueue::valid_batch(
                    &self.training_roster,
                    batch,
                    target,
                )
            })
    }

    #[cfg(bevy_shell)]
    pub fn start_statue_batch(
        &mut self,
        batch: Vec<crate::character_selection::TrainingSelection>,
    ) -> bool {
        let Some(target) = self.admitted_target.clone() else {
            return false;
        };
        self.state == EntryState::Offline
            && self.client.native_login.as_ref().is_some_and(|config| {
                config
                    .training_queue
                    .enqueue(&self.training_roster, batch, target)
            })
            && self.request()
    }

    pub fn leave_play(&mut self) {
        if self.state == EntryState::Playing {
            if let Some(cancel) = self.attempt_cancellation.take() {
                std::mem::take(&mut self.browser_delivery).close();
                cancel.cancel();
            }
            self.state = EntryState::Offline;
            let confirmed = self
                .training_completion
                .take()
                .is_some_and(|completed| completed());
            if self
                .client
                .native_login
                .as_ref()
                .is_some_and(|config| config.training_queue.finish_current(confirmed))
            {
                self.request();
            }
        }
    }

    pub fn shutdown(self) {
        drop(self);
    }
}

impl Drop for Reentry {
    fn drop(&mut self) {
        self.browser_delivery.close();
        if let Some(cancel) = &self.attempt_cancellation {
            cancel.cancel();
        }
        if let Some(config) = &self.client.native_login {
            config.system_browser.shutdown();
        }
        self.client.runtime.stop(std::time::Duration::ZERO);
    }
}

/// Enter and keypad Enter, pressed once without modifiers, in the offline scene.
pub fn login_key(events: &[NormalizedInputEvent]) -> bool {
    events.iter().any(|event| {
        matches!(event,
        NormalizedInputEvent::Key { code, state: ButtonState::Pressed, modifiers, repeat: false }
        if matches!(code.get(), 40 | 88) && *modifiers == oteryn_input_actions::Modifiers::NONE)
    })
}

#[cfg(any(test, feature = "test-support"))]
mod tests {
    use super::*;
    use oteryn_input_actions::{KeyCode, Modifier, Modifiers};

    #[test]
    fn offline_entering_admitted_end_and_repeat() {
        let mut state = EntryState::Offline;
        for _ in 0..2 {
            assert!(state.begin());
            assert_eq!(state, EntryState::Entering);
            assert!(!state.begin());
            state.finish(true);
            assert_eq!(state, EntryState::Playing);
            assert!(!state.begin());
            state = EntryState::Offline;
        }
    }

    #[test]
    fn refusal_returns_offline_and_allows_another_attempt() {
        let mut state = EntryState::Offline;
        for _ in 0..2 {
            assert!(state.begin());
            state.finish(false);
            assert_eq!(state, EntryState::Offline);
        }
    }

    #[test]
    fn login_requires_an_unmodified_fresh_enter_press()
    -> Result<(), oteryn_input_actions::InputError> {
        for code in [40, 88] {
            let event = NormalizedInputEvent::Key {
                code: KeyCode::new(code)?,
                state: ButtonState::Pressed,
                modifiers: Modifiers::NONE,
                repeat: false,
            };
            assert!(login_key(std::slice::from_ref(&event)));
            for changed in [
                NormalizedInputEvent::Key {
                    code: KeyCode::new(code)?,
                    state: ButtonState::Released,
                    modifiers: Modifiers::NONE,
                    repeat: false,
                },
                NormalizedInputEvent::Key {
                    code: KeyCode::new(code)?,
                    state: ButtonState::Pressed,
                    modifiers: Modifiers::NONE,
                    repeat: true,
                },
                NormalizedInputEvent::Key {
                    code: KeyCode::new(code)?,
                    state: ButtonState::Pressed,
                    modifiers: Modifiers::one(Modifier::Control),
                    repeat: false,
                },
            ] {
                assert!(!login_key(&[changed]));
            }
        }
        Ok(())
    }
    #[test]
    fn admission_progress_counts_down_once_and_cancels_only_this_attempt()
    -> Result<(), Box<dyn std::error::Error>> {
        let mut entry = Reentry::new(ClientBootstrap::new()?);
        assert!(!entry.cancel_entry());
        entry.state = EntryState::Entering;
        let token = CancellationToken::new();
        entry.attempt_cancellation = Some(token.clone());
        let (progress, updates) = tokio::sync::watch::channel(None);
        entry.progress = Some(updates);
        let now = Instant::now();
        progress.send_replace(Some(AdmissionWait {
            code: 1115,
            queue_position: None,
            started: now,
            retry_in: std::time::Duration::from_secs(2),
        }));
        assert_eq!(
            entry.poll_wait(now).as_deref(),
            Some("Waiting for capacity. Retrying in 2s.")
        );
        assert!(entry.poll_wait(now).is_none());
        assert_eq!(
            entry
                .poll_wait(now + std::time::Duration::from_secs(1))
                .as_deref(),
            Some("Waiting for capacity. Retrying in 1s.")
        );
        assert!(entry.cancel_entry());
        assert!(token.is_cancelled());
        assert!(!entry.client.runtime.cancellation().is_cancelled());
        assert!(!entry.cancel_entry());
        entry.shutdown();
        Ok(())
    }
    #[test]
    fn cancel_before_poll_overrides_an_already_queued_admission_result()
    -> Result<(), Box<dyn std::error::Error>> {
        let mut entry = Reentry::new(ClientBootstrap::new()?);
        entry.state = EntryState::Entering;
        entry.attempt_cancellation = Some(CancellationToken::new());
        let (sender, receiver) = mpsc::channel();
        entry.pending = Some(receiver);
        assert!(
            sender
                .send(Err(GameplayEntryError::Rejected(
                    PublicClass::TemporarilyUnavailable
                )))
                .is_ok()
        );
        assert!(entry.cancel_entry());
        let result = entry.poll().ok_or("queued result missing")?;
        assert_eq!(
            result.as_ref().err().cloned(),
            Some(GameplayEntryError::Rejected(
                PublicClass::SessionUnavailable
            ))
        );
        entry.shutdown();
        Ok(())
    }
}

#[cfg(any(test, feature = "test-support"))]
#[path = "features/0054-training/tests/reentry.rs"]
mod training_batch_tests;

#[cfg(any(test, feature = "test-support"))]
#[test]
fn cancellation_preserves_queued_build_gate_refusals() -> Result<(), Box<dyn std::error::Error>> {
    for refusal in [
        GameplayEntryError::Maintenance {
            retry_at: Instant::now() + std::time::Duration::from_secs(120),
        },
        GameplayEntryError::ClientUpdateRequired {
            manual_download_url: "https://oteryn.com/download".into(),
            updater_started: true,
        },
        GameplayEntryError::Rejected(PublicClass::ClientUpdateRequired),
    ] {
        let mut entry = Reentry::new(ClientBootstrap::new()?);
        entry.state = EntryState::Entering;
        entry.attempt_cancellation = Some(CancellationToken::new());
        let (sender, receiver) = mpsc::channel();
        entry.pending = Some(receiver);
        assert!(sender.send(Err(refusal.clone())).is_ok());
        assert!(entry.cancel_entry());
        let result = entry.poll().ok_or("queued result missing")?;
        entry.shutdown();
        assert_eq!(result.err(), Some(refusal));
    }
    Ok(())
}
