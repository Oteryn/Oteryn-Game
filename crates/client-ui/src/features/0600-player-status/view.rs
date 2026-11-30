use oteryn_client_runtime::raw_feature::live_status::{PlayerPresence, PlayerStatus};

pub fn caption(status: PlayerStatus) -> &'static str {
    match (status.presence, status.no_logout) {
        (PlayerPresence::Online, false) => tr!("Online"),
        (PlayerPresence::Online, true) => tr!("Online · No logout"),
        (PlayerPresence::Away, false) => tr!("Away"),
        (PlayerPresence::Away, true) => tr!("Away · No logout"),
    }
}
