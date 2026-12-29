//! Core part of `gameplay_transport::online_record`, moved unchanged from `oteryn-gameplay-dispatch`.

use super::raid_notices::ServerMessageHub;
use super::*;

/// The donor looks at every login. The World has several Channels here, so each one asks.
const LOOK_EVERY: Duration = Duration::from_secs(10);

/// The record that the players of this Channel know. The first look tells nothing old.
#[derive(Default)]
pub struct KnownRecord {
    announced: Option<u32>,
    unsaved: u32,
}

impl AdmissionOwners<'_, '_, '_> {
    /// Ends once the shutdown is requested.
    pub async fn run_online_record(&self, shutdown: &CancellationToken) {
        let mut known = KnownRecord::default();
        while world_respawns::stopping_first(tokio::time::sleep(LOOK_EVERY), shutdown)
            .await
            .is_some()
        {
            if world_respawns::stopping_first(self.observe_online_record(&mut known), shutdown)
                .await
                .is_none()
            {
                return;
            }
        }
    }

    pub async fn observe_online_record(&self, known: &mut KnownRecord) {
        // A busy database is asked again at the next look; the record is raised then.
        let Ok(seen) = self.root.read_online_record(self.world_id).await else {
            return;
        };
        known.unsaved = known.unsaved.max(seen.online);
        if known.unsaved > seen.record
            && self
                .root
                .raise_online_record(self.world_id, known.unsaved)
                .await
                .is_err()
        {
            return;
        }
        known.tell(
            known.unsaved.max(seen.record),
            seen.record,
            &self.states.server_messages,
        );
        known.unsaved = 0;
    }
}

impl KnownRecord {
    pub fn tell(&mut self, now: u32, stored: u32, players: &ServerMessageHub) {
        let known = *self.announced.get_or_insert(stored);
        if now > known
            && players
                .tell_everyone(&format!("New record: {now} players are logged in."))
                .is_ok()
        {
            self.announced = Some(now);
        }
    }
}
