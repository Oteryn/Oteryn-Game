//! Core part of `gameplay_transport::team_finder_leader`, moved unchanged from `oteryn-gameplay-dispatch-social`.

use crate::durability::team_finder;

/// Computed in the original transaction, before a COMMIT reply can be lost.
#[derive(Clone)]
pub struct TeamFinderNotice {
    pub actor_text: &'static str,
    pub peer_text: &'static str,
    pub peers: Vec<team_finder::Target>,
    pub legacy: Option<(crate::foundation::GameSessionId, &'static str)>,
}
