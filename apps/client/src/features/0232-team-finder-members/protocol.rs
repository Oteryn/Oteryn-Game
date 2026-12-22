use oteryn_client_ui::team_finder::Panel;
use oteryn_session::{ServerMessageCategory, SessionEvent};

/// A categorized Team Finder notice names no listing, so the shown list is read again.
pub(in crate::play) fn notices(panel: &mut Panel, events: &[SessionEvent]) {
    panel.refresh_due |= events.iter().any(|event| {
        matches!(event, SessionEvent::ServerMessageCategory(delta)
            if delta.value == ServerMessageCategory::TeamFinder)
    });
}
