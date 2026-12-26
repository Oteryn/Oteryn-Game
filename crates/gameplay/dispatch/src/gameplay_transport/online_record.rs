//! "New record: N players are logged in." (Crystal globalevents/online_record.lua). One task of
//! each Channel compares the players of the whole World with the stored record. A login never
//! waits for it.
#[cfg(test)]
#[allow(unused_imports)]
use super::raid_notices::ServerMessageHub;
use super::*;

#[cfg(test)]
#[allow(unused_imports)]
pub(super) use oteryn_gameplay_dispatch_core::gameplay_transport::online_record::KnownRecord;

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
