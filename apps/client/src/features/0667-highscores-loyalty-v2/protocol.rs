use oteryn_client_ui::highscores::{HighscoresPanel, loyalty_v2};
use oteryn_session::FoundationProtocolError;

pub(super) fn snapshot_expired(panel: &mut HighscoresPanel, code: u32) -> bool {
    code == FoundationProtocolError::SnapshotExpired.code() && loyalty_v2::snapshot_expired(panel)
}
