use crate::server_messages::{MessageArea, legacy_screen_message};
use oteryn_client_runtime::{ServerMessageCategory, ServerNotification};

/// Broadcasts and system highlights use the warning surface, and Team Finder
/// uses status text. Raid announcements retain their individual severity.
pub fn screen_message(notice: &ServerNotification) -> Option<(MessageArea, &str)> {
    let (legacy_area, text) = legacy_screen_message(&notice.message)?;
    let area = match notice.category {
        ServerMessageCategory::Default | ServerMessageCategory::Raid => legacy_area,
        ServerMessageCategory::Global | ServerMessageCategory::System => MessageArea::Warning,
        ServerMessageCategory::TeamFinder => MessageArea::Status,
    };
    Some((area, text))
}

#[test]
fn gap_0575_server_message_categories_select_the_screen_area() {
    use ServerMessageCategory::{Default, Global, Raid, System, TeamFinder};
    use oteryn_client_runtime::ServerMessage;
    for (category, expected) in [
        (Default, MessageArea::Advance),
        (Global, MessageArea::Warning),
        (Raid, MessageArea::Advance),
        (System, MessageArea::Warning),
        (TeamFinder, MessageArea::Status),
    ] {
        let notice = ServerNotification {
            message: ServerMessage::Advance("announcement".into()),
            category,
        };
        assert_eq!(screen_message(&notice), Some((expected, "announcement")));
    }
    let boss = ServerNotification {
        message: ServerMessage::BossDefeated("boss".into()),
        category: Raid,
    };
    assert_eq!(screen_message(&boss), None);
}
