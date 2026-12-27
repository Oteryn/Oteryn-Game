//! The background save of the running Channel: its list, the task that saves it, and what the log
//! says about it.
use super::channel_journal::{
    ChannelJournal, ChannelOwner, RunEnd, SaveReport, SavedCredits, Timing,
};
use super::{ComposedFreshAdmission, operator_event};
use crate::durability::WriteCounts;
use crate::durability::channel_batch::{ChannelStore, DurableChannelStore};
use crate::durability::cyclopedia_tracker::TrackerKind;
use crate::foundation::RuntimeScopeRefV1;
use oteryn_error_codes::{FieldValue, Level, Line};
use oteryn_foundation::CancellationToken;
use oteryn_protocol_oteryn::character_info::TRACKED_CREATURES;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::time::Instant;

/// How long a planned stop of the node waits for the list. The host kills the node 30 seconds
/// after it asked for the stop, and the last positions, the withdrawal and the drain of the
/// connections come after this. In the usual case one save takes some milliseconds.
pub const LIST_SAVED_AT_STOP: Duration = Duration::from_secs(15);

/// The most time the positions of one round may take. The save of what waits already is not held
/// up by a lock of the running game.
const POSITIONS_WITHIN: Duration = Duration::from_secs(1);

/// As [`POSITIONS_WITHIN`], for the tries, the mana and the stamina. The players that it does not
/// reach are taken in a later round.
const TRAINING_WITHIN: Duration = Duration::from_secs(1);

/// As [`POSITIONS_WITHIN`], for the time that worn items were used up.
const WEAR_WITHIN: Duration = Duration::from_secs(1);

/// From one line about the saves to the next. Without play there is none.
const LINE_EVERY: Duration = Duration::from_secs(10);

impl ComposedFreshAdmission<'_, '_, '_> {
    /// Make the list of this Channel, before the first session enters. Without `on` there is none,
    /// and every action is written at once. `None`: this owner has a list already.
    ///
    /// The first kill of a session that has experience rules gives them to the list.
    pub(super) async fn open_list(&self, on: bool) -> Option<()> {
        let (scope, generation) = {
            let runtime = self.runtime.lock().await;
            let binding = runtime.binding();
            (binding.runtime_scope(), binding.scope_generation())
        };
        let on = on && matches!(scope, RuntimeScopeRefV1::Channel { .. });
        oteryn_error_codes::emit(
            "oteryn-game-server",
            &Line::new(Level::Info, "gameplay_transport", "channel_background_save")
                .field("state", FieldValue::Token(if on { "on" } else { "off" })),
        );
        let timing = Timing {
            stop: LIST_SAVED_AT_STOP,
            group_items: self.root.group_limits().items,
            ..Timing::default()
        };
        let journal = ChannelJournal::new(on, scope, generation, None, timing);
        if !journal.is_on() {
            return Some(());
        }
        self.states.journal.set(Arc::new(journal)).ok()
    }

    /// Save the list until `stop`, and then what is left of it. Only then the owner may end.
    pub(super) async fn run_list_saver(&self, stop: &CancellationToken) -> RunEnd {
        let store = DurableChannelStore::new(self.root, self.character, self.holder);
        self.run_list_with(&store, stop).await
    }

    /// As [`Self::run_list_saver`], with the store given.
    pub(super) async fn run_list_with(
        &self,
        store: &impl ChannelStore,
        stop: &CancellationToken,
    ) -> RunEnd {
        let Some(journal) = self.states.journal.get() else {
            return RunEnd::Off;
        };
        let owner = ListOwner {
            owner: self,
            log: Mutex::new(Log::new(Instant::now())),
            writes: Mutex::new(self.root.write_figures().counts),
        };
        let end = journal
            .run(store, &owner, &self.revision_sequencer, stop)
            .await;
        if let RunEnd::Unsaved(entries) = end {
            operator_event(&format!("event=channel_save_incomplete unsaved={entries}"));
        }
        end
    }
}

struct ListOwner<'o, 'a, 'f, 's> {
    owner: &'o ComposedFreshAdmission<'a, 'f, 's>,
    log: Mutex<Log>,
    /// The counts of the write connections in the last line.
    writes: Mutex<WriteCounts>,
}

impl ListOwner<'_, '_, '_, '_> {
    /// The trackers and the titles read the store, so they are asked again only now.
    fn show_saved_credits(&self) {
        let states = &self.owner.states;
        let Some(journal) = states.journal.get() else {
            return;
        };
        let SavedCredits { kills, completed } = journal.take_saved_credits();
        for (character, race) in &kills {
            let tracker = &states.cyclopedia_tracker_refresh;
            tracker.mark(*character, TrackerKind::Bestiary, race);
        }
        let tracked = kills
            .iter()
            .filter(|(_, race)| TRACKED_CREATURES.contains(&race.as_str()))
            .map(|(character, _)| *character);
        states.title_refresh.mark(tracked.chain(completed));
    }
}

impl ChannelOwner for ListOwner<'_, '_, '_, '_> {
    async fn collect(&self, journal: &ChannelJournal) {
        let positions = self.owner.record_positions(journal);
        if tokio::time::timeout(POSITIONS_WITHIN, positions)
            .await
            .is_err()
        {
            operator_event("event=channel_save_positions_late");
            journal.values_left_out();
        }
        let training = self.owner.record_everybody_s_training(journal);
        if tokio::time::timeout(TRAINING_WITHIN, training)
            .await
            .is_err()
        {
            operator_event("event=channel_save_training_late");
            journal.values_left_out();
        }
        let wear = self.owner.record_everybody_s_wear(journal);
        if tokio::time::timeout(WEAR_WITHIN, wear).await.is_err() {
            operator_event("event=channel_save_wear_late");
            journal.values_left_out();
        }
    }

    fn report(&self, report: SaveReport) {
        if matches!(report, SaveReport::Saved { .. }) {
            self.show_saved_credits();
        }
        if let SaveReport::BodiesLeft { bodies } = report {
            oteryn_error_codes::emit(
                "oteryn-game-server",
                &Line::new(
                    Level::Warn,
                    "gameplay_transport",
                    "channel_stop_bodies_left",
                )
                .field(
                    "bodies",
                    FieldValue::U64(u64::try_from(bodies).unwrap_or(u64::MAX)),
                ),
            );
        }
        let Ok(mut log) = self.log.lock() else { return };
        let (alarm, due) = log.note(&report, Instant::now());
        drop(log);
        if let Some(alarm) = alarm {
            operator_event(&alarm);
        }
        let journal = self.owner.states.journal.get().filter(|_| due);
        if let Some(figures) = journal.and_then(|journal| journal.take_figures()) {
            let connections = self.owner.root.write_figures();
            let writes = self.writes.lock().map_or_else(
                |_| WriteCounts::default(),
                |mut last| {
                    let new = connections.counts.since(&last);
                    *last = connections.counts;
                    new
                },
            );
            let window = u64::try_from(figures.since.elapsed().as_millis()).unwrap_or(u64::MAX);
            let millis = |time: Duration| {
                FieldValue::U64(u64::try_from(time.as_millis()).unwrap_or(u64::MAX))
            };
            let micros = |time: Duration| {
                FieldValue::U64(u64::try_from(time.as_micros()).unwrap_or(u64::MAX))
            };
            oteryn_error_codes::emit(
                "oteryn-game-server",
                &Line::new(Level::Info, "gameplay_transport", "channel_saves")
                    .field("window_ms", FieldValue::U64(window))
                    .field("produced", FieldValue::U64(figures.produced))
                    .field("saved", FieldValue::U64(figures.saved))
                    .field("groups", FieldValue::U64(figures.groups))
                    .field(
                        "mean_group_tenths",
                        FieldValue::U64(figures.mean_group_tenths()),
                    )
                    .field("lag_p50_ms", millis(figures.lag.percentile(50)))
                    .field("lag_p99_ms", millis(figures.lag.percentile(99)))
                    .field("oldest_unsaved_ms", millis(figures.oldest))
                    .field(
                        "transaction_p50_us",
                        micros(figures.transaction.percentile(50)),
                    )
                    .field(
                        "transaction_p99_us",
                        micros(figures.transaction.percentile(99)),
                    )
                    .field("connections_in_use", FieldValue::U64(connections.in_use))
                    .field("connections_idle", FieldValue::U64(connections.idle))
                    .field("connections_waiting", FieldValue::U64(connections.waiting))
                    .field("connection_wait_p50_us", micros(writes.wait.percentile(50)))
                    .field("connection_wait_p99_us", micros(writes.wait.percentile(99)))
                    .field(
                        "commits_per_s_tenths",
                        FieldValue::U64(writes.commits.saturating_mul(10_000) / window.max(1)),
                    )
                    .field("lock_waits", FieldValue::U64(writes.lock_waits))
                    .field("deadlocks", FieldValue::U64(writes.deadlocks))
                    .field(
                        "serialization_failures",
                        FieldValue::U64(writes.serialization_failures),
                    ),
            );
        }
    }
}

/// What was said already. A failed save is sent again ten times in a second, and that is one line.
struct Log {
    since: Instant,
    failing: bool,
}

impl Log {
    fn new(now: Instant) -> Self {
        Self {
            since: now,
            failing: false,
        }
    }

    /// The line that an operator has to see now, and whether the figures are due.
    fn note(&mut self, report: &SaveReport, now: Instant) -> (Option<String>, bool) {
        let alarm = match report {
            SaveReport::Saved { .. } => {
                std::mem::take(&mut self.failing).then(|| "event=channel_save_resumed".into())
            }
            SaveReport::Again { unsaved } => (!std::mem::replace(&mut self.failing, true))
                .then(|| format!("event=channel_save_failing unsaved={unsaved}")),
            SaveReport::Blocked { unsaved, .. } => {
                Some(format!("event=channel_save_blocked unsaved={unsaved}"))
            }
            SaveReport::Halved { unsaved } => {
                Some(format!("event=channel_save_refused unsaved={unsaved}"))
            }
            SaveReport::Dropped {
                characters,
                entries,
                kinds,
                reason,
            } => Some(format!(
                "event=channel_play_dropped characters={} entries={entries} kinds={kinds} reason={}",
                characters.len(),
                reason.key()
            )),
            SaveReport::LostRight => Some("event=channel_save_right_lost".into()),
            // It has a line of its own.
            SaveReport::BodiesLeft { .. } => None,
        };
        let due = now.saturating_duration_since(self.since) >= LINE_EVERY;
        if due {
            self.since = now;
        }
        (alarm, due)
    }
}

#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
mod tests {
    use super::*;
    use crate::durability::channel_batch::SaveRefusalReason;
    use crate::gameplay_transport::channel_journal::Kinds;

    fn saved(took: u64) -> SaveReport {
        SaveReport::Saved {
            entries: 3,
            characters: 2,
            took: Duration::from_millis(took),
        }
    }

    /// An outage is two lines however often the save is sent, dropped play is never silent, and
    /// the figures are one line in ten seconds, also while nothing can be saved.
    #[tokio::test(start_paused = true)]
    async fn the_log_says_each_thing_once() {
        let start = Instant::now();
        let mut log = Log::new(start);
        let again = SaveReport::Again { unsaved: 7 };
        assert_eq!(
            log.note(&again, start).0.as_deref(),
            Some("event=channel_save_failing unsaved=7")
        );
        for _ in 0..50 {
            assert_eq!(log.note(&again, start), (None, false));
        }
        assert_eq!(
            log.note(&saved(40), start),
            (Some("event=channel_save_resumed".into()), false)
        );
        assert_eq!(log.note(&saved(90), start), (None, false));
        let dropped = SaveReport::Dropped {
            characters: Vec::new(),
            entries: 3,
            kinds: Kinds {
                training: 1,
                items: 2,
                ..Kinds::default()
            },
            reason: SaveRefusalReason::ItemChanged,
        };
        assert_eq!(
            log.note(&dropped, start).0.as_deref(),
            Some(
                "event=channel_play_dropped characters=0 entries=3 kinds=training:1,item:2 \
                 reason=item_changed"
            )
        );
        assert_eq!(log.note(&saved(1), start + LINE_EVERY), (None, true));
        assert_eq!(log.note(&saved(1), start + LINE_EVERY), (None, false));
        assert!(log.note(&again, start + 2 * LINE_EVERY).1);
    }
}
