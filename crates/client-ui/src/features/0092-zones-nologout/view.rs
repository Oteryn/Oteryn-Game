use oteryn_client_runtime::ServerMessage;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MessageArea {
    Status,
    Warning,
    Advance,
}

/// Domain 57 screen placement for legacy messages and raid messages.
pub fn legacy_screen_message(message: &ServerMessage) -> Option<(MessageArea, &str)> {
    match message {
        ServerMessage::StatusText(text) => Some((MessageArea::Status, text)),
        ServerMessage::Warning(text) => Some((MessageArea::Warning, text)),
        ServerMessage::Advance(text) => Some((MessageArea::Advance, text)),
        ServerMessage::BossDefeated(_) => None,
    }
}

#[test]
fn legacy_server_message_areas() {
    for (message, expected) in [
        (
            ServerMessage::StatusText("status".into()),
            Some((MessageArea::Status, "status")),
        ),
        (
            ServerMessage::Warning("warning".into()),
            Some((MessageArea::Warning, "warning")),
        ),
        (
            ServerMessage::Advance("advance".into()),
            Some((MessageArea::Advance, "advance")),
        ),
        (ServerMessage::BossDefeated("boss".into()), None),
    ] {
        assert_eq!(legacy_screen_message(&message), expected);
    }
}
