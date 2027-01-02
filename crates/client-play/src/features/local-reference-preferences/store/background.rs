use super::*;
#[cfg(all(any(test, feature = "test-support"), bevy_shell))]
use crate::play::SettingsState;

const MAX_PENDING_WRITES: usize = 8;

impl PreferenceStore {
    pub(in super::super) fn save_impact_records(
        &mut self,
        preferences: ReferencePreferences,
        background: bool,
    ) -> io::Result<()> {
        let records = preferences.impact_records;
        if background {
            self.deferred_impact_records = Some(records);
            if self.retry_impact_at.is_some() {
                self.preferences.impact_records = records;
                return Ok(());
            }
        }
        let result = if background {
            self.apply_in_background(preferences)
        } else {
            self.apply(preferences)
        };
        match result {
            Err(error) if self.saving() && error.kind() == io::ErrorKind::WouldBlock => {
                self.deferred_impact_records = Some(records);
                self.preferences.impact_records = records;
                Ok(())
            }
            other => other,
        }
    }

    pub(super) fn flush_impact_records(&mut self) -> io::Result<()> {
        if let Some(records) = self.deferred_impact_records {
            let mut preferences = self.preferences.clone();
            preferences.impact_records = records;
            self.apply_in_background(preferences)?;
        }
        Ok(())
    }

    pub(in super::super) fn apply_in_background(
        &mut self,
        preferences: ReferencePreferences,
    ) -> io::Result<()> {
        self.apply_then(preferences, false, |_| ())
    }

    pub(in super::super) fn apply_then(
        &mut self,
        preferences: ReferencePreferences,
        recover_malformed: bool,
        complete: impl FnOnce(bool) + Send + 'static,
    ) -> io::Result<()> {
        preferences.validate().map_err(io::Error::other)?;
        let baseline = self
            .io_baseline
            .get_or_insert_with(|| {
                std::sync::Arc::new(std::sync::Mutex::new(self.preferences.clone()))
            })
            .clone();
        let edited = preferences.clone();
        let replacing = self.replacing;
        let save = move |path: PathBuf, recover_malformed: bool| -> SaveResult {
            let mut previous = baseline
                .lock()
                .map_err(|error| io::Error::other(error.to_string()))?;
            let active = Self::write_edits(&path, &previous, &edited, recover_malformed)?;
            *previous = edited;
            Ok(replacing.then_some(active))
        };
        self.enqueue_newest(save, recover_malformed, complete)?;
        self.preferences = preferences;
        Ok(())
    }

    pub(in super::super) fn replace_in_background(
        &mut self,
        previous: &ReferencePreferences,
        source: Replacement,
    ) -> io::Result<()> {
        let previous = previous.clone();
        self.enqueue(move |path| {
            let mut installed = None;
            match Self::publish_replacement_into(&path, &previous, source, &mut installed) {
                Ok(replacement) => vec![Ok(Some(replacement))],
                Err(error) => installed
                    .map(|replacement| Ok(Some(replacement)))
                    .into_iter()
                    .chain([Err(error)])
                    .collect(),
            }
        })?;
        self.replacing = true;
        Ok(())
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(super) fn restore_in_background(
        &mut self,
        previous: &ReferencePreferences,
    ) -> io::Result<()> {
        self.replace_in_background(previous, Replacement::Restore)
    }

    pub(in super::super) fn load_in_background(path: PathBuf, template: Option<PathBuf>) -> Self {
        let mut store = Self::defaults(path.clone());
        store.replacing = true;
        store.loading = true;
        let task = bevy_tasks::IoTaskPool::get().spawn(async move {
            let result = (|| {
                let _lock = crate::atomic_file::lock(&path)?;
                match Self::read_transfer(&path) {
                    Ok(preferences) => Ok(preferences),
                    Err(error) if error.kind() == io::ErrorKind::NotFound => {
                        let Some(template) = template else {
                            return Ok(ReferencePreferences::default());
                        };
                        let preferences = Self::read_or_default(&template)?;
                        crate::atomic_file::replace(&path, &Self::serialized(&preferences)?, true)?;
                        Ok(preferences)
                    }
                    Err(error) => Err(error),
                }
            })();
            vec![result.map(Some)]
        });
        store.save_task = Some(task);
        store.queued = 1;
        store
    }

    pub(in super::super) fn replacing(&self) -> bool {
        self.replacing
    }

    /// Later edits are measured against what is shown while the options load.
    pub(in super::super) fn show_while_loading(&mut self, preferences: ReferencePreferences) {
        self.preferences = preferences;
    }

    pub(in super::super) fn loading(&self) -> bool {
        self.loading
    }

    /// Edits are cumulative, so a full writer keeps only the newest one instead of refusing.
    fn enqueue_newest(
        &mut self,
        save: impl FnOnce(PathBuf, bool) -> SaveResult + Send + 'static,
        recover_malformed: bool,
        complete: impl FnOnce(bool) + Send + 'static,
    ) -> io::Result<()> {
        if self.queued < MAX_PENDING_WRITES {
            return self.enqueue(move |path| {
                let result = save(path, recover_malformed);
                complete(result.is_ok());
                vec![result]
            });
        }
        let mut waiting = self
            .newest
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let first = waiting.is_none();
        let (recover_earlier, mut completions) = waiting
            .take()
            .map_or_else(Default::default, |(_, recover, earlier)| (recover, earlier));
        completions.push(Box::new(complete));
        let recover = recover_earlier || recover_malformed;
        *waiting = Some((Box::new(save), recover, completions));
        drop(waiting);
        if first {
            let newest = self.newest.clone();
            self.chain(move |path| {
                let waiting = newest
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .take();
                let Some((save, recover, completions)) = waiting else {
                    return vec![Ok(None)];
                };
                let result = save(path, recover);
                for complete in completions {
                    complete(result.is_ok());
                }
                vec![result]
            });
        }
        Ok(())
    }

    fn enqueue(
        &mut self,
        save: impl FnOnce(PathBuf) -> Vec<SaveResult> + Send + 'static,
    ) -> io::Result<()> {
        if self.queued >= MAX_PENDING_WRITES {
            return Err(io::Error::new(
                io::ErrorKind::WouldBlock,
                "Preference writer is busy",
            ));
        }
        self.queued += 1;
        self.chain(save);
        Ok(())
    }

    fn chain(&mut self, save: impl FnOnce(PathBuf) -> Vec<SaveResult> + Send + 'static) {
        let path = self.path.clone();
        let previous = self.save_task.take();
        self.save_task = Some(bevy_tasks::IoTaskPool::get().spawn(async move {
            let mut results = match previous {
                Some(previous) => previous.await,
                None => Vec::new(),
            };
            results.extend(save(path));
            results
        }));
    }

    pub(in super::super) fn saving(&self) -> bool {
        self.save_task.is_some() || self.retry_impact_at.is_some()
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(in super::super) fn background_write_finished(&self) -> bool {
        self.save_task
            .as_ref()
            .is_none_or(bevy_tasks::Task::is_finished)
    }

    pub(in super::super) fn at_path(&self, path: &Path) -> bool {
        self.path == path
    }

    pub(in super::super) fn poll_background_save(&mut self) -> Option<Vec<SaveResult>> {
        if !self.replacing
            && self
                .retry_impact_at
                .is_some_and(|at| std::time::Instant::now() >= at)
        {
            self.retry_impact_at = None;
            if let Err(error) = self.flush_impact_records() {
                return Some(vec![Err(error)]);
            }
        }
        let mut results = bevy_tasks::futures::check_ready(self.save_task.as_mut()?)?;
        self.save_task = None;
        self.queued = 0;
        self.replacing = false;
        self.loading = false;
        if let Some(baseline) = self.io_baseline.take()
            && let Ok(saved) = baseline.lock()
        {
            self.preferences = saved.clone();
        }
        if let Some(restored) = results
            .iter()
            .rev()
            .find_map(|item| item.as_ref().ok()?.as_ref())
        {
            self.preferences = restored.clone();
            // A successful import, restore or character load is the newer complete snapshot.
            // Impact observation pauses while that replacement is in flight.
            self.deferred_impact_records = None;
            self.retry_impact_at = None;
        }
        if self.deferred_impact_records == Some(self.preferences.impact_records) {
            self.deferred_impact_records = None;
        }
        if let Some(records) = self.deferred_impact_records
            && results.iter().any(Result::is_err)
        {
            // Keep the durable baseline for the retry and the latest logical value for re-entry.
            self.io_baseline = Some(std::sync::Arc::new(std::sync::Mutex::new(
                self.preferences.clone(),
            )));
            self.preferences.impact_records = records;
            self.retry_impact_at =
                Some(std::time::Instant::now() + std::time::Duration::from_secs(1));
        } else if let Err(error) = self.flush_impact_records() {
            results.push(Err(error));
        }
        Some(results)
    }
}

#[cfg(all(any(test, feature = "test-support"), bevy_shell))]
#[test]
fn a_busy_writer_keeps_the_newest_options_instead_of_refusing()
-> Result<(), Box<dyn std::error::Error>> {
    let pool = bevy_tasks::IoTaskPool::get_or_init(bevy_tasks::TaskPool::new);
    let folder = tempfile::tempdir()?;
    let path = folder.path().join("preferences.json");
    let mut settings = SettingsState::new(Some(path.clone()));
    settings.use_background_preferences();
    let (release, blocked) = tokio::sync::oneshot::channel::<()>();
    let store = settings.store_for_test().ok_or("store")?;
    store.save_task = Some(pool.spawn(async move {
        let _ = blocked.await;
        Vec::new()
    }));
    store.queued = 1;
    for step in 0..12 {
        let mut preferences = settings.preferences.clone();
        preferences.tooltip_delay_ms = 100 + step;
        settings.persist_for_test(&preferences)?;
        settings.preferences = preferences;
    }
    release.send(()).map_err(|()| "writer")?;
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    while settings.preference_save_pending() {
        settings.poll_background_save();
        if std::time::Instant::now() >= deadline {
            return Err("writer did not finish".into());
        }
        std::thread::yield_now();
    }
    assert_eq!(PreferenceStore::read_transfer(&path)?.tooltip_delay_ms, 111);
    Ok(())
}

#[cfg(all(any(test, feature = "test-support"), bevy_shell))]
#[test]
fn a_superseded_waiting_save_still_reports_its_completion() -> Result<(), Box<dyn std::error::Error>>
{
    let pool = bevy_tasks::IoTaskPool::get_or_init(bevy_tasks::TaskPool::new);
    let folder = tempfile::tempdir()?;
    let mut settings = SettingsState::new(Some(folder.path().join("preferences.json")));
    settings.use_background_preferences();
    let (release, blocked) = tokio::sync::oneshot::channel::<()>();
    let store = settings.store_for_test().ok_or("store")?;
    store.save_task = Some(pool.spawn(async move {
        let _ = blocked.await;
        Vec::new()
    }));
    store.queued = MAX_PENDING_WRITES;
    let mut preferences = store.preferences().clone();
    preferences.tooltip_delay_ms = 123;
    let (complete, mut saved) = tokio::sync::oneshot::channel();
    store.apply_then(preferences.clone(), true, move |success| {
        let _ = complete.send(success);
    })?;
    preferences.impact_records = [1, 2];
    store.save_impact_records(preferences, true)?;
    release.send(()).map_err(|()| "writer")?;
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    while store.saving() {
        store.poll_background_save();
        if std::time::Instant::now() >= deadline {
            return Err("writer did not finish".into());
        }
        std::thread::yield_now();
    }
    assert_eq!(saved.try_recv(), Ok(true));
    Ok(())
}

#[cfg(all(any(test, feature = "test-support"), bevy_shell))]
#[test]
fn a_superseding_save_still_recovers_a_malformed_file() -> Result<(), Box<dyn std::error::Error>> {
    let pool = bevy_tasks::IoTaskPool::get_or_init(bevy_tasks::TaskPool::new);
    let folder = tempfile::tempdir()?;
    let path = folder.path().join("preferences.json");
    let mut settings = SettingsState::new(Some(path.clone()));
    settings.use_background_preferences();
    let (release, blocked) = tokio::sync::oneshot::channel::<()>();
    let store = settings.store_for_test().ok_or("store")?;
    store.save_task = Some(pool.spawn(async move {
        let _ = blocked.await;
        Vec::new()
    }));
    store.queued = MAX_PENDING_WRITES;
    let mut preferences = store.preferences().clone();
    preferences.tooltip_delay_ms = 123;
    let (complete, mut saved) = tokio::sync::oneshot::channel();
    store.apply_then(preferences.clone(), true, move |success| {
        let _ = complete.send(success);
    })?;
    preferences.tooltip_delay_ms = 124;
    store.apply_in_background(preferences)?;
    std::fs::write(&path, b"{ not json")?;
    release.send(()).map_err(|()| "writer")?;
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    while store.saving() {
        store.poll_background_save();
        if std::time::Instant::now() >= deadline {
            return Err("writer did not finish".into());
        }
        std::thread::yield_now();
    }
    assert_eq!(saved.try_recv(), Ok(true));
    assert_eq!(PreferenceStore::read_transfer(&path)?.tooltip_delay_ms, 124);
    Ok(())
}

#[cfg(all(any(test, feature = "test-support"), bevy_shell))]
#[test]
fn a_record_reset_made_during_a_transfer_is_not_lost() -> Result<(), Box<dyn std::error::Error>> {
    use oteryn_session::analyser_transport::{AnalyserFact, AnalyserImpact};
    let folder = tempfile::tempdir()?;
    let mut settings = SettingsState::new(Some(folder.path().join("settings.json")));
    settings.select_character(Some([1; 16]));
    let (link, _commands, outbox) = crate::play::play_channel();
    outbox.analyser_initialize(true);
    let now = std::time::Instant::now();
    settings.prepare_screenshots(now, Some(&link));
    outbox.push(vec![oteryn_session::SessionEvent::AnalyserFacts(
        oteryn_session::AppliedDelta {
            server_sequence: 1,
            base_revision: 0,
            new_revision: 1,
            value: vec![AnalyserFact::Impact(AnalyserImpact::Healing(
                75u32.try_into()?,
            ))],
        },
    )]);
    settings.prepare_screenshots(now, Some(&link));
    assert_eq!(settings.preferences.impact_records, [0, 75]);
    settings.store_for_test().ok_or("store")?.replacing = true;
    link.analyser_reset_high();
    settings.prepare_screenshots(now, Some(&link));
    settings.store_for_test().ok_or("store")?.replacing = false;
    settings.prepare_screenshots(now, Some(&link));
    assert_eq!(settings.preferences.impact_records, [0, 0]);
    Ok(())
}

#[cfg(all(any(test, feature = "test-support"), bevy_shell))]
#[test]
fn a_failed_options_load_does_not_claim_the_options_were_applied()
-> Result<(), Box<dyn std::error::Error>> {
    bevy_tasks::IoTaskPool::get_or_init(bevy_tasks::TaskPool::new);
    let folder = tempfile::tempdir()?;
    let base = folder.path().join("settings.json");
    let character = PreferenceStore::character_path(&base, [2; 16]);
    std::fs::create_dir_all(character.parent().ok_or("parent")?)?;
    std::fs::write(&character, b"{ not json")?;
    let mut settings = SettingsState::new(Some(base));
    settings.use_background_preferences();
    settings.select_character(Some([2; 16]));
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    let error = loop {
        if let Some(error) = settings.poll_background_save().error {
            break error;
        }
        if std::time::Instant::now() >= deadline {
            return Err("load did not finish".into());
        }
        std::thread::yield_now();
    };
    assert!(error.starts_with("Could not load"), "{error}");
    Ok(())
}
