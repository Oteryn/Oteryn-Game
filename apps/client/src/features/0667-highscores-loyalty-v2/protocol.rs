use oteryn_client_ui::highscores::{HighscoresPanel, loyalty_v2};
use oteryn_session::{FoundationProtocolError, SessionError};

pub(super) fn snapshot_expired(panel: &mut HighscoresPanel, error: &SessionError) -> bool {
    if matches!(
        error,
        SessionError::Protocol(FoundationProtocolError::SnapshotExpired)
    ) {
        loyalty_v2::snapshot_expired(panel);
        true
    } else {
        false
    }
}
