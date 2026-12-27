//! "New record: N players are logged in." (Crystal globalevents/online_record.lua). One task of
//! each Channel compares the players of the whole World with the stored record. A login never
//! waits for it.
use super::raid_notices::ServerMessageHub;
use super::*;

/// The donor looks at every login. The World has several Channels here, so each one asks.
const LOOK_EVERY: Duration = Duration::from_secs(10);

/// The record that the players of this Channel know. The first look tells nothing old.
#[derive(Default)]
pub(super) struct KnownRecord(Option<u32>);

impl ComposedFreshAdmission<'_, '_, '_> {
    /// Ends once the shutdown is requested.
    pub(super) async fn run_online_record(&self, shutdown: &CancellationToken) {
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

    pub(super) async fn observe_online_record(&self, known: &mut KnownRecord) {
        // A busy database is asked again at the next look; the record is raised then.
        let Ok(seen) = self.root.read_online_record(self.world_id).await else {
            return;
        };
        if seen.online > seen.record
            && self
                .root
                .raise_online_record(self.world_id, seen.online)
                .await
                .is_err()
        {
            return;
        }
        known.tell(
            seen.online.max(seen.record),
            seen.record,
            &self.states.server_messages,
        );
    }
}

impl KnownRecord {
    fn tell(&mut self, now: u32, stored: u32, players: &ServerMessageHub) {
        let known = *self.0.get_or_insert(stored);
        if now > known
            && players
                .tell_everyone(&format!("New record: {now} players are logged in."))
                .is_ok()
        {
            self.0 = Some(now);
        }
    }
}

#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
mod tests {
    use super::*;
    use oteryn_protocol_oteryn::zones_nologout::ServerMessage;

    #[test]
    fn a_channel_tells_each_new_record_once() -> Result<(), Box<dyn std::error::Error>> {
        let hub = ServerMessageHub::default();
        let mut session = [7; 16];
        session[6] = 0x70;
        session[8] = 0x80;
        let session = crate::foundation::GameSessionId::decode(&session)
            .map_err(|error| format!("{error:?}"))?;
        assert!(hub.join(session, 1));
        let mut known = KnownRecord::default();
        // A Channel that starts later does not repeat an old record.
        known.tell(12, 12, &hub);
        assert!(hub.take(session, 1).is_none());
        for _ in 0..2 {
            known.tell(13, 12, &hub);
        }
        assert_eq!(
            hub.take(session, 1),
            Some(ServerMessage::StatusText(
                "New record: 13 players are logged in.".into()
            ))
        );
        assert!(hub.take(session, 1).is_none());
        Ok(())
    }
}
