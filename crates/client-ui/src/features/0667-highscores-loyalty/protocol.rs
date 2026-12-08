use crate::highscores::{self, HighscoresPanel};
use oteryn_client_runtime::server_mechanic::ServerMechanicResponse;

pub fn is_active(panel: &HighscoresPanel) -> bool {
    panel.loyalty_v2_selected && panel.category == crate::highscores_loyalty::LOYALTY_CATEGORY
}

pub fn apply_result(panel: &mut HighscoresPanel, response: &ServerMechanicResponse) {
    highscores::apply_result(panel, response);
}

/// Own-account ranks are available only for the admitted World.
pub fn missing_own_rank_text(panel: &HighscoresPanel) -> Option<&'static str> {
    if !is_active(panel) {
        return Some("Your character is not ranked in this list");
    }
    (panel.world.is_none() || panel.world == panel.admitted_world)
        .then_some("Your account is not ranked in this list")
}

/// Queue one fresh page for a token that expired on a V2 Loyalty request.
pub fn snapshot_expired(panel: &mut HighscoresPanel) -> bool {
    if !panel.pending || !is_active(panel) {
        return false;
    }
    let Some(query) = panel.query.as_mut().filter(|query| query.snapshot_id != 0) else {
        return false;
    };
    query.page = 1;
    query.snapshot_id = 0;
    panel.reply = None;
    panel.refresh_expired_snapshot = true;
    panel.feedback =
        Some(tr!("The highscores snapshot expired. The list restarts at page 1.").into());
    true
}

#[cfg(test)]
#[path = "tests.rs"]
mod tests;
