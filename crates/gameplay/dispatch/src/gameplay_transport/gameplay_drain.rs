//! A planned reset signal carries only the durable owner's sealed RETIRING
//! witness. Ordinary process shutdown cannot request it.
use super::channel_journal::{ChannelJournal, SavedAll};
use super::raid_notices::ChannelMessages;
use crate::durability::world_reset::RetiringWorldReset;
use oteryn_foundation::CancellationToken;
use std::sync::{Arc, Mutex, OnceLock};
use tokio::time::Instant;

#[derive(Default)]
pub struct GameplayDrain {
    reset: Mutex<Option<RetiringWorldReset>>,
    epoch: u64,
    requested: CancellationToken,
    messages: ChannelMessages,
    saves: ChannelSaves,
}

/// The way to the background save of the Channel, for the operator's save. Empty until the
/// Channel is loaded; `None` inside while the background save is off.
#[derive(Clone, Default)]
pub struct ChannelSaves(
    Arc<OnceLock<Option<Arc<ChannelJournal>>>>,
    #[cfg(any(test, feature = "test-support"))] Arc<std::sync::atomic::AtomicUsize>,
);

impl ChannelSaves {
    pub(super) fn opened(&self, journal: Option<Arc<ChannelJournal>>) {
        // One owner serves a Channel, and it opens its list once.
        let _ = self.0.set(journal);
    }

    /// A loaded Channel whose background save is off.
    #[cfg(any(test, feature = "test-support"))]
    pub fn off_for_test() -> Self {
        let saves = Self::default();
        saves.opened(None);
        saves
    }

    /// How many saves of everything were asked for.
    #[cfg(any(test, feature = "test-support"))]
    pub fn asked_for_test(&self) -> usize {
        self.1.load(std::sync::atomic::Ordering::Relaxed)
    }

    /// See [`ChannelJournal::save_all`]. `None`: the Channel is not loaded yet.
    pub async fn save_all(&self, deadline: Instant) -> Option<SavedAll> {
        #[cfg(any(test, feature = "test-support"))]
        self.1.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        match self.0.get()? {
            Some(journal) => Some(journal.save_all(deadline).await),
            None => Some(SavedAll::Off),
        }
    }
}

impl GameplayDrain {
    /// Boot supplies the durable active epoch before any map view is served.
    pub fn at_reset_epoch(epoch: u64) -> Self {
        Self {
            epoch,
            ..Self::default()
        }
    }

    /// The notification owner of the Channel this drain controls.
    pub fn messages(&self) -> &ChannelMessages {
        &self.messages
    }

    /// The background save of the Channel this drain controls.
    pub fn saves(&self) -> &ChannelSaves {
        &self.saves
    }

    pub(super) fn epoch(&self) -> u64 {
        self.epoch
    }

    pub fn request(&self, reset: RetiringWorldReset) {
        let mut current = self
            .reset
            .lock()
            .unwrap_or_else(|poison| poison.into_inner());
        if current.is_none() {
            *current = Some(reset);
            self.requested.cancel();
        }
    }

    pub(super) fn reset(&self) -> Option<RetiringWorldReset> {
        *self
            .reset
            .lock()
            .unwrap_or_else(|poison| poison.into_inner())
    }

    pub(super) async fn requested(&self) {
        self.requested.cancelled().await;
    }
}
