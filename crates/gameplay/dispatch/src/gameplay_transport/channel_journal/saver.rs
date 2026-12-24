//! The background task that saves the list: one save at a time, the same one again until its
//! result is known.
use super::list::{List, Save, Settled};
use super::{ChannelJournal, new_id};
use crate::domain::CharacterId;
use crate::durability::channel_batch::{ChannelStore, OpenFailure, SaveRefusalReason};
use crate::durability::character_revision_sequencer::{CharacterRevisionSequencer, RevisionSlot};
use oteryn_foundation::CancellationToken;
use std::time::Duration;
use tokio::time::Instant;

/// The running Channel, as the saver needs it.
pub trait ChannelOwner {
    /// Record the present positions, conditions and training of all actors. Runs once before
    /// each round of saves, so these values are never older than the round.
    fn collect(&self, journal: &ChannelJournal) -> impl Future<Output = ()>;

    /// One line for the log and the counters. A dropped entry and a lost right are alarms: both
    /// mean a defect of ours or a second owner, and neither may be silent.
    fn report(&self, report: SaveReport);
}

/// What happened to the list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SaveReport {
    Saved {
        entries: usize,
        characters: usize,
        took: Duration,
    },
    /// Not written yet, or the answer is missing. Sent again until it is known.
    Again {
        unsaved: usize,
    },
    /// Nothing was sent, because another writer kept the revision slot of this Character for a
    /// whole attempt. One slow writer does this now and then. The same Character again and again
    /// is a caller that waits for this list while it holds the slot.
    Blocked {
        character: CharacterId,
        unsaved: usize,
    },
    /// Refused without a name. Smaller saves follow until the entry is found.
    Halved {
        unsaved: usize,
    },
    /// Refused for good. These sessions end with [`super::Ended::Over`] and load again.
    Dropped {
        characters: Vec<CharacterId>,
        entries: usize,
        reason: SaveRefusalReason,
    },
    LostRight,
}

/// How the saver ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RunEnd {
    /// The switch is off. Nothing was in the list at any time.
    Off,
    /// A planned stop with everything saved.
    Saved,
    /// A planned stop in which so many entries could not be saved. The stop is cancelled and
    /// reported, or forced by an operator who accepts the loss (design 3.5).
    Unsaved(usize),
    /// Another owner has the scope. Disconnect everybody and answer nothing more.
    LostRight,
}

impl ChannelJournal {
    /// Save the list until `shutdown`, then what is left of it. Run this in a background holder,
    /// once per journal, before the first session enters.
    pub async fn run<S: ChannelStore, O: ChannelOwner>(
        &self,
        store: &S,
        owner: &O,
        sequencer: &CharacterRevisionSequencer,
        shutdown: &CancellationToken,
    ) -> RunEnd {
        let Some((scope, generation)) = self.lock().map(|list| list.scope()) else {
            return RunEnd::Off;
        };
        let mut stop_by = None;
        loop {
            let attempt = Instant::now() + self.timing.attempt;
            match store.open(scope, generation, attempt).await {
                Ok(saved) => {
                    self.with(|list| list.opened(saved));
                    break;
                }
                Err(OpenFailure::LostRight) => {
                    self.with(List::lose);
                    self.moved.notify_waiters();
                    owner.report(SaveReport::LostRight);
                    return RunEnd::LostRight;
                }
                Err(OpenFailure::Later) => {}
            }
            if self.stopping(shutdown, &mut stop_by) {
                return self.stopped();
            }
            tokio::time::sleep(self.timing.retry).await;
        }
        let mut last = Instant::now();
        loop {
            self.wait(last, shutdown, stop_by.is_some()).await;
            last = Instant::now();
            // Once for a round, however many saves it takes. Also before a stop closes the list:
            // these are the last values of everybody.
            let next_round = !self.with(|list| list.in_round()).unwrap_or(false);
            if stop_by.is_none() && (next_round || shutdown.is_cancelled()) {
                owner.collect(self).await;
            }
            if next_round {
                self.with(List::begin_round);
            }
            let late = self.stopping(shutdown, &mut stop_by);
            if late || (stop_by.is_some() && self.unsaved() == 0) {
                return self.stopped();
            }
            match self.save_next(store, owner, sequencer).await {
                Some(Settled::LostRight) => return RunEnd::LostRight,
                Some(Settled::Again) => tokio::time::sleep(self.timing.retry).await,
                // No identifier could be made. The entries stay.
                None if self.unsaved() > 0 => tokio::time::sleep(self.timing.retry).await,
                _ => {}
            }
        }
    }

    /// Whether a planned stop has used up its time. Its start closes the list.
    fn stopping(&self, shutdown: &CancellationToken, stop_by: &mut Option<Instant>) -> bool {
        if !shutdown.is_cancelled() {
            return false;
        }
        let by = *stop_by.get_or_insert_with(|| {
            self.with(List::stop);
            Instant::now() + self.timing.stop
        });
        Instant::now() >= by
    }

    fn stopped(&self) -> RunEnd {
        match self.unsaved() {
            0 => RunEnd::Saved,
            entries => RunEnd::Unsaved(entries),
        }
    }

    fn unsaved(&self) -> usize {
        self.with(|list| list.unsaved()).unwrap_or(0)
    }

    fn with<T>(&self, work: impl FnOnce(&mut List) -> T) -> Option<T> {
        self.lock().map(|mut list| work(&mut list))
    }

    /// Until the next save is due.
    async fn wait(&self, last: Instant, shutdown: &CancellationToken, stopping: bool) {
        loop {
            let due = self.with(|list| list.due(last)).unwrap_or(last);
            if due <= Instant::now() {
                return;
            }
            tokio::select! {
                () = tokio::time::sleep_until(due) => return,
                // Kept as a permit when nobody waits, so no early save is missed.
                () = self.wake.notified() => {}
                () = shutdown.cancelled(), if !stopping => return,
            }
        }
    }

    /// Send the next save once and take its answer. `None` when nothing waits.
    async fn save_next<S: ChannelStore, O: ChannelOwner>(
        &self,
        store: &S,
        owner: &O,
        sequencer: &CharacterRevisionSequencer,
    ) -> Option<Settled> {
        let save = self.with(|list| list.cut(&mut new_id))??;
        let started = Instant::now();
        let mut slots = match revision_slots(&save, sequencer, started + self.timing.attempt).await
        {
            Ok(slots) => slots,
            // The save stays the next one. The slots that were taken are free again meanwhile.
            Err(character) => {
                owner.report(SaveReport::Blocked {
                    character,
                    unsaved: self.unsaved(),
                });
                return Some(Settled::Again);
            }
        };
        let deadline = Instant::now() + self.timing.attempt;
        let (outcome, saved) = match &save {
            Save::Batch(batch) => (store.save(batch, deadline).await, batch.characters.len()),
            Save::Item(item) => (store.save_item(item, deadline).await, 1),
        };
        // The save moved these revisions, or may have. The next writer reads them again.
        for slot in &mut slots {
            slot.observe_committed_action();
        }
        drop(slots);
        let settled = self.with(|list| list.settle(outcome, Instant::now()))?;
        self.moved.notify_waiters();
        owner.report(match &settled {
            Settled::Saved { entries } => SaveReport::Saved {
                entries: *entries,
                characters: saved,
                took: started.elapsed(),
            },
            Settled::Again => SaveReport::Again {
                unsaved: self.unsaved(),
            },
            Settled::Halved => SaveReport::Halved {
                unsaved: self.unsaved(),
            },
            Settled::Dropped {
                characters,
                entries,
                reason,
            } => SaveReport::Dropped {
                characters: characters.clone(),
                entries: *entries,
                reason: *reason,
            },
            Settled::LostRight => SaveReport::LostRight,
        });
        Some(settled)
    }
}

/// The revision slots of every Character whose revision the save moves, in Character order. An
/// item action takes the slot of its Character always: some of them move or name the revision. All
/// other writers of a Character wait in the same queue, and none of them holds two slots out of
/// this order. `Err` names the Character whose slot was not free by `deadline`: a caller that holds
/// it while it waits in `commit_first` waits for this save, so this must not wait for ever.
async fn revision_slots(
    save: &Save,
    sequencer: &CharacterRevisionSequencer,
    deadline: Instant,
) -> Result<Vec<RevisionSlot>, CharacterId> {
    let mut slots = Vec::new();
    let characters: Vec<_> = match save {
        Save::Batch(batch) => batch
            .characters
            .iter()
            .filter(|save| save.experience.is_some() || save.training.is_some())
            .map(|save| save.session.character)
            .collect(),
        Save::Item(item) => vec![item.session.character],
    };
    for character in characters {
        let slot = tokio::time::timeout_at(deadline, sequencer.acquire(character)).await;
        slots.push(slot.map_err(|_| character)?);
    }
    Ok(slots)
}
