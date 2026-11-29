use crate::play::{Outbox, mailbox::lock};
use oteryn_client_runtime::raw_feature::GatedCommandResult;
impl Outbox {
    pub(in crate::play) fn cyclopedia_tracker_initialize(&self, selected: bool) {
        let mut mailbox = lock(&self.0);
        mailbox.cyclopedia_tracker.selected = selected;
        mailbox.tracker_snapshot_revision = None;
    }
    pub(in crate::play) fn cyclopedia_tracker_result(&self, result: &GatedCommandResult) {
        let panel = &mut lock(&self.0).cyclopedia_tracker;
        // The answered request is the one sent last, for the tracker `boss` names.
        let slot = usize::from(panel.boss);
        oteryn_client_ui::cyclopedia_tracker::apply_result(panel, result);
        panel.widget_feedback[slot] = panel.feedback;
    }
    pub(in crate::play) fn cyclopedia_tracker_publish(&self, session: &impl crate::play::Stepper) {
        let Some(revision) = session.feature_snapshot_revision(98) else {
            return;
        };
        self.cyclopedia_tracker_publish_revision(revision, || session.feature_snapshot(98));
    }

    fn cyclopedia_tracker_publish_revision(
        &self,
        revision: u64,
        snapshot: impl FnOnce() -> Option<Vec<u8>>,
    ) {
        {
            let mut mailbox = lock(&self.0);
            if mailbox.tracker_snapshot_revision == Some(revision) {
                return;
            }
            mailbox.tracker_snapshot_revision = Some(revision);
        }
        if let Some(payload) = snapshot() {
            self.cyclopedia_tracker_push(payload);
        }
    }
    pub(in crate::play) fn cyclopedia_tracker_push(&self, payload: Vec<u8>) {
        let mut mailbox = lock(&self.0);
        let old_bosses = mailbox.capture_boss_tracker.take();
        let panel = &mut mailbox.cyclopedia_tracker;
        let old_bestiary = panel.bestiary_snapshot.clone();
        if !oteryn_client_ui::cyclopedia_tracker::apply_snapshot(panel, &payload) {
            panel.widget_feedback = [panel.feedback; 2];
            mailbox.capture_boss_tracker = old_bosses;
            return;
        }
        let mut events = [false; 3];
        if let Some((old, new)) = old_bestiary.as_ref().zip(panel.bestiary_snapshot.as_ref()) {
            for entry in &new.entries {
                if let Some(before) = old
                    .entries
                    .iter()
                    .find(|e| e.creature_key == entry.creature_key)
                    && before.thresholds == entry.thresholds
                    && entry.kill_count > before.kill_count
                {
                    if entry.completed && !before.completed {
                        events[1] = true;
                    } else if entry
                        .thresholds
                        .iter()
                        .any(|&n| before.kill_count < n && entry.kill_count >= n)
                    {
                        events[0] = true;
                    }
                }
            }
        }
        if let Some((old, new)) = old_bosses.as_ref().zip(panel.bosstiary_snapshot.as_ref()) {
            events[2] = new.entries.iter().any(|entry| {
                old.entries.iter().any(|before| {
                    before.creature_key == entry.creature_key
                        && entry.kill_count > before.kill_count
                })
            });
        }
        let latest = panel.bosstiary_snapshot.clone();
        for (counter, event) in mailbox.capture_observations.tracker.iter_mut().zip(events) {
            *counter = counter.wrapping_add(u64::from(event));
        }
        mailbox.capture_boss_tracker = latest;
    }
}

#[cfg(all(test, bevy_shell))]
impl Outbox {
    /// Admits capability 197 for the Bevy tracker window tests.
    pub(crate) fn bevy_cyclopedia_tracker_initialize(&self) {
        self.cyclopedia_tracker_initialize(true);
    }
    /// Applies a tracker command reply through the session's reducer.
    pub(crate) fn bevy_cyclopedia_tracker_result(&self, result: &GatedCommandResult) {
        self.cyclopedia_tracker_result(result);
    }
    /// Applies a pushed domain-98 tracker snapshot through the session's reducer.
    pub(crate) fn bevy_cyclopedia_tracker_push(&self, payload: Vec<u8>) {
        self.cyclopedia_tracker_push(payload);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use oteryn_client_runtime::cyclopedia_tracker::{
        TrackerEntry, TrackerSnapshot, encode_domain_snapshot, encode_snapshot,
    };
    use oteryn_client_runtime::raw_feature::CommandStatus;

    #[test]
    fn cached_login_snapshot_cannot_undo_tracker_command() -> Result<(), &'static str> {
        let (link, _, outbox) = crate::play::play_channel();
        let bat = TrackerEntry {
            creature_key: "oteryn:creature.bat".into(),
            kill_count: 0,
            thresholds: [10, 100, 250],
            completed: false,
        };
        let rat = TrackerEntry {
            creature_key: "oteryn:creature.rat".into(),
            ..bat.clone()
        };
        let bestiary = |entries| TrackerSnapshot {
            boss: false,
            entries,
        };
        let bosses = TrackerSnapshot {
            boss: true,
            entries: Vec::new(),
        };
        outbox.cyclopedia_tracker_initialize(true);
        for (login, reply) in [
            (vec![], vec![bat.clone()]),
            (vec![], vec![bat.clone(), rat.clone()]),
            (vec![bat.clone(), rat], vec![bat]),
        ] {
            outbox.cyclopedia_tracker_initialize(true);
            let cached = encode_domain_snapshot(&bestiary(login), &bosses).ok_or("login")?;
            outbox.cyclopedia_tracker_publish_revision(1, || Some(cached.clone()));
            let expected = bestiary(reply);
            outbox.cyclopedia_tracker_result(&GatedCommandResult {
                command_id: 1,
                status: CommandStatus::Accepted,
                server_sequence: 2,
                payload: encode_snapshot(&expected).ok_or("reply")?,
            });
            outbox.cyclopedia_tracker_publish_revision(1, || Some(cached.clone()));
            assert_eq!(
                link.cyclopedia_tracker_panel().bestiary_snapshot,
                Some(expected)
            );
            outbox.cyclopedia_tracker_publish_revision(2, || Some(cached.clone()));
            assert_eq!(
                link.cyclopedia_tracker_panel().bestiary_snapshot,
                oteryn_client_runtime::cyclopedia_tracker::decode_domain_snapshot(&cached)
                    .map(|(best, _)| best)
            );
        }
        Ok(())
    }
}
