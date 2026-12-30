//! The background task that saves the list. Each stream has one save at a time, the same one again
//! until its result is known. With one write connection there is one stream; with more, saves that
//! share no owner are on their way at once ([`List::cut`]).

use super::ChannelJournal;
use super::Kinds;
use super::list::List;
use super::list::Settled;
use super::new_id;
use crate::domain::CharacterId;
use crate::durability::channel_batch::ChannelSave;
use crate::durability::channel_batch::ChannelStore;
use crate::durability::channel_batch::OpenFailure;
use crate::durability::channel_batch::SAVE_STREAMS;
use crate::durability::channel_batch::SaveRefusalReason;
use crate::durability::character_revision_sequencer::CharacterRevisionSequencer;
use crate::durability::character_revision_sequencer::RevisionSlot;
use oteryn_foundation::CancellationToken;
use std::collections::BTreeSet;
use std::pin::Pin;
use std::task::Poll;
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
    Again { unsaved: usize },
    /// Nothing was sent, because another writer kept the revision slot of this Character for a
    /// whole attempt. One slow writer does this now and then. The same Character again and again
    /// is a caller that waits for this list while it holds the slot.
    Blocked {
        character: CharacterId,
        unsaved: usize,
    },
    /// Refused as a whole. Smaller saves follow until the refused entry stands alone.
    Halved { unsaved: usize },
    /// Refused for good. These sessions end with [`super::Ended::Over`] and load again.
    Dropped {
        characters: Vec<CharacterId>,
        entries: usize,
        kinds: Kinds,
        reason: SaveRefusalReason,
    },
    /// `site` names the check of the store that found it, see [`ChannelStore::lost_at`].
    LostRight { site: &'static str },
    /// A planned stop leaves so many bodies with loot unsaved, the oldest ones. Everything that
    /// players took or did is not among them.
    BodiesLeft { bodies: usize },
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

/// How [`ChannelJournal::save_all`] ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SavedAll {
    /// The switch is off, so every action was written when it happened. The positions of players
    /// who are in the game are written when they leave.
    Off,
    /// Everything that happened up to `at` is durable, the positions of that moment included.
    Saved { at: Instant },
    /// The time was over, or the values of somebody could not be read. So many entries wait.
    Unsaved(usize),
    /// So many entries were refused for good meanwhile. Their players went back.
    Refused(usize),
    /// Another owner has the scope.
    LostRight,
}

/// The wait of a save of everything before it looks again at those who were busy.
const LOOK_AGAIN: Duration = Duration::from_millis(50);

impl ChannelJournal {
    /// Save everything now: the present values of everybody and the whole list, through the saves
    /// that the saver makes anyway. No lock is held while this waits. Play goes on, and what
    /// happens meanwhile belongs to the next save.
    ///
    /// Bodies of monsters that lie in memory alone are never saved, so they are not part of it.
    pub async fn save_all(&self, deadline: Instant) -> SavedAll {
        let Some((mut ask, refused)) = self.with(List::ask_for_all) else {
            return SavedAll::Off;
        };
        self.wake.notify_one();
        let all = async {
            loop {
                let end = self.saved_since(ask, refused).await;
                if !matches!(end, SavedAll::Unsaved(_)) {
                    return end;
                }
                // Somebody was busy during the look, most often with a write of their own.
                tokio::time::sleep(LOOK_AGAIN).await;
                let Some((again, _)) = self.with(List::ask_for_all) else {
                    return SavedAll::Off;
                };
                ask = again;
                self.wake.notify_one();
            }
        };
        tokio::time::timeout_at(deadline, all)
            .await
            .unwrap_or_else(|_| SavedAll::Unsaved(self.unsaved()))
    }

    /// The end of one ask of [`Self::save_all`].
    async fn saved_since(&self, ask: u64, refused: usize) -> SavedAll {
        loop {
            let mut moved = std::pin::pin!(self.moved.notified());
            // Registered before the look, so nothing between the two is missed.
            moved.as_mut().enable();
            if let Some(end) = self
                .with(|list| list.all_saved_since(ask, refused))
                .unwrap_or(Some(SavedAll::Off))
            {
                return end;
            }
            self.wake.notify_one();
            moved.await;
        }
    }

    /// The present look did not put the values of everybody into the list.
    pub fn values_left_out(&self) {
        self.with(List::leave_out);
    }

    /// Ask the owner for the present values of everybody.
    async fn look<O: ChannelOwner>(&self, owner: &O) {
        let began = Instant::now();
        let served = self.with(List::look_begins);
        owner.collect(self).await;
        if let Some(served) = served {
            self.with(|list| list.look_ended(served, (began, Instant::now())));
            self.moved.notify_waiters();
        }
    }

    /// Whether somebody waits for the save of everything, so that a look leaves nothing for later.
    pub fn wants_values(&self) -> bool {
        self.with(|list| list.wants_values()).unwrap_or(false)
    }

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
        let mut looked = Instant::now();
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
                    owner.report(SaveReport::LostRight {
                        site: store.lost_at(),
                    });
                    return RunEnd::LostRight;
                }
                Err(OpenFailure::Later) => {}
            }
            // A stop closes the list below, so the last values of everybody come before it.
            if stop_by.is_none() && shutdown.is_cancelled() {
                self.look(owner).await;
            }
            if self.stopping(owner, shutdown, &mut stop_by) {
                return self.stopped();
            }
            // Players may walk meanwhile. Without a look nothing would tell how old that is.
            if stop_by.is_none() && looked.elapsed() >= self.timing.save {
                self.look(owner).await;
                looked = Instant::now();
            }
            tokio::time::sleep(self.timing.retry).await;
        }
        let streams = u8::try_from(store.streams().clamp(1, SAVE_STREAMS)).unwrap_or(1);
        let mut last = Instant::now();
        loop {
            self.wait(last, shutdown, stop_by.is_some()).await;
            last = Instant::now();
            // Once for a round, however many saves it takes. Also before a stop closes the list:
            // these are the last values of everybody.
            // An action that waits for its values keeps the round open until a look brings them.
            let next_round = self.wants_values()
                || !self.with(|list| list.in_round()).unwrap_or(false)
                || (false && self.owes_values_to_any() && looked.elapsed() >= self.timing.retry);
            if stop_by.is_none() && (next_round || shutdown.is_cancelled()) {
                self.look(owner).await;
                looked = Instant::now();
            }
            if next_round {
                self.with(List::begin_round);
            }
            let late = self.stopping(owner, shutdown, &mut stop_by);
            if late || (stop_by.is_some() && self.unsaved() == 0) {
                return self.stopped();
            }
            if streams > 1 {
                let may_start = || {
                    shutdown.is_cancelled() == stop_by.is_some()
                        && stop_by.is_none_or(|by| Instant::now() < by)
                };
                // The values that a stop asked for were the last ones.
                let collect = stop_by.is_none().then(|| last + self.timing.save);
                let sent = self
                    .save_round(store, owner, sequencer, (streams, collect), may_start)
                    .await;
                if self.with(|list| list.is_lost()).unwrap_or(false) {
                    return RunEnd::LostRight;
                }
                // No identifier could be made. The entries stay.
                if !sent && self.unsaved() > 0 {
                    tokio::time::sleep(self.timing.retry).await;
                }
                continue;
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
    fn stopping(
        &self,
        owner: &impl ChannelOwner,
        shutdown: &CancellationToken,
        stop_by: &mut Option<Instant>,
    ) -> bool {
        if !shutdown.is_cancelled() {
            return false;
        }
        let by = *stop_by.get_or_insert_with(|| {
            let bodies = self.with(|list| list.stop(Instant::now())).unwrap_or(0);
            if bodies > 0 {
                owner.report(SaveReport::BodiesLeft { bodies });
            }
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

    fn owes_values_to_any(&self) -> bool {
        self.with(|list| list.owes_any_values()).unwrap_or(false)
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

    /// Save what waited when the round began, in up to `streams` saves at once. A free stream takes
    /// the next save as soon as another one ends, so a slow save holds up only what shares an owner
    /// with it. This ends when nothing is left that may be sent and every save has its answer: a
    /// save on its way is never given up. `false` when nothing was sent.
    ///
    /// `collect`: when the owner is asked again for what nobody recorded yet. Early saves may keep
    /// a round going for as long as somebody plays, and those values would never be saved.
    ///
    /// `may_start`: whether another save may begin. A planned stop that begins or runs out of its
    /// time ends the round.
    async fn save_round<S: ChannelStore, O: ChannelOwner>(
        &self,
        store: &S,
        owner: &O,
        sequencer: &CharacterRevisionSequencer,
        (streams, mut collect): (u8, Option<Instant>),
        may_start: impl Fn() -> bool,
    ) -> bool {
        let (mut out, mut sent) = (Vec::new(), false);
        let mut collecting = None;
        loop {
            // Nothing for one free stream is nothing for the next one either.
            let mut nothing_new = false;
            for stream in 0..streams {
                if !may_start() {
                    break;
                }
                if out.iter().any(|(busy, _)| *busy == stream) {
                    continue;
                }
                let next = self.with(|list| {
                    (!nothing_new || list.has_sent(stream))
                        .then(|| list.cut(stream, true, &mut new_id))
                        .flatten()
                });
                let Some(save) = next.flatten() else {
                    nothing_new = true;
                    continue;
                };
                let send = async move {
                    let settled = self.send(store, owner, sequencer, save).await;
                    if matches!(settled, Some(Settled::Again)) {
                        tokio::time::sleep(self.timing.retry).await;
                    }
                };
                out.push((stream, Box::pin(send)));
                sent = true;
            }
            if out.is_empty() && collecting.is_none() {
                return sent;
            }
            let ask = collect.filter(|_| collecting.is_none() && may_start());
            tokio::select! {
                () = first_ended(&mut out), if !out.is_empty() => {}
                // Beside the saves: the owner may wait for something that one of them holds.
                () = tokio::time::sleep_until(ask.unwrap_or_else(Instant::now)), if ask.is_some() => {
                    collecting = Some(Box::pin(self.look(owner)));
                }
                () = async {
                    if let Some(values) = &mut collecting {
                        values.await;
                    }
                }, if collecting.is_some() => {
                    collecting = None;
                    // Somebody may have asked while the last look was under way.
                    let pause = if self.wants_values() {
                        Duration::ZERO
                    } else if false && self.owes_values_to_any() {
                        self.timing.retry
                    } else {
                        self.timing.save
                    };
                    collect = Some(Instant::now() + pause);
                    self.with(List::begin_round);
                }
                // Somebody waits for entries that came after the round began. They go out beside
                // the saves that are under way.
                () = self.wake.notified() => {
                    self.with(List::widen_round);
                    if self.wants_values() {
                        collect = collect.map(|_| Instant::now());
                    }
                }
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
        let save = self.with(|list| list.cut(0, false, &mut new_id))??;
        self.send(store, owner, sequencer, save).await
    }

    /// Send `save` once and take its answer.
    async fn send<S: ChannelStore, O: ChannelOwner>(
        &self,
        store: &S,
        owner: &O,
        sequencer: &CharacterRevisionSequencer,
        save: ChannelSave,
    ) -> Option<Settled> {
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
        let outcome = store.save(&save, deadline).await;
        // The save moved these revisions, or may have. The next writer reads them again.
        for slot in &mut slots {
            slot.observe_committed_action();
        }
        drop(slots);
        let (known, settled) = self.with(|list| {
            let known = list.is_lost();
            let settled = list.settle(save.stream, outcome, Instant::now());
            if let Settled::Dropped { entries, .. } = &settled {
                list.count_refused(*entries);
            }
            (known, settled)
        })?;
        if known {
            // The save of another stream told it already.
            return Some(settled);
        }
        self.moved.notify_waiters();
        owner.report(match &settled {
            Settled::Saved {
                entries,
                characters,
            } => SaveReport::Saved {
                entries: *entries,
                characters: *characters,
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
                kinds,
                reason,
            } => SaveReport::Dropped {
                characters: characters.clone(),
                entries: *entries,
                kinds: *kinds,
                reason: *reason,
            },
            Settled::LostRight => SaveReport::LostRight {
                site: store.lost_at(),
            },
        });
        Some(settled)
    }
}

/// Wait for one of the saves that are `out`, and take it from there.
async fn first_ended<F: Future<Output = ()> + Unpin>(out: &mut Vec<(u8, F)>) {
    std::future::poll_fn(|context| {
        let ended = out
            .iter_mut()
            .position(|(_, save)| Pin::new(save).poll(context).is_ready());
        match ended {
            Some(at) => {
                out.swap_remove(at);
                Poll::Ready(())
            }
            None => Poll::Pending,
        }
    })
    .await;
}

/// The revision slots of every Character whose revision the save moves, in Character order. An
/// item action takes the slot of its Character always: some of them move or name the revision. All
/// other writers of a Character wait in the same queue, and none of them holds two slots out of
/// this order. `Err` names the Character whose slot was not free by `deadline`: a caller that holds
/// it while it waits in `commit_first` waits for this save, so this must not wait for ever.
///
/// An action under the spell lane goes without. A command may ask for a slot while it holds the
/// lane, so a saver that has the slot and asks for the lane could wait for it for ever. No such
/// action moves the Character's revision, and the writer that commits it at once takes no slot
/// either.
async fn revision_slots(
    save: &ChannelSave,
    sequencer: &CharacterRevisionSequencer,
    deadline: Instant,
) -> Result<Vec<RevisionSlot>, CharacterId> {
    let mut slots = Vec::new();
    let characters: BTreeSet<_> = save
        .batch
        .iter()
        .flat_map(|batch| &batch.characters)
        .filter(|save| save.experience.is_some() || save.training.is_some())
        .map(|save| save.session.character)
        .chain(
            save.items
                .iter()
                .filter(|item| item.lane.is_none())
                .map(|item| item.session.character),
        )
        .collect();
    for character in characters {
        let slot = tokio::time::timeout_at(deadline, sequencer.acquire(character)).await;
        slots.push(slot.map_err(|_| character)?);
    }
    Ok(slots)
}
