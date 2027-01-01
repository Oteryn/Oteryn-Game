use super::NoticePanel;
/// A tutorial sentence of this client in the player's language; the server's own words stay.
#[must_use]
pub fn hint_text(line: &str) -> String {
    let id = line
        .strip_prefix("Tutorial hint ")
        .and_then(|rest| rest.strip_suffix(": follow the tutorial path."));
    match id {
        Some(id) => lfmt!("Tutorial hint {}: follow the tutorial path.", id),
        None => crate::localization::feedback(line),
    }
}
#[must_use]
pub fn panel_text(panel: &NoticePanel) -> String {
    let mut text = String::from(tr!("Tutorial and server save (Ctrl+Shift+N)\r\n\r\n"));
    if !panel.tutorial_selected {
        text.push_str(tr!("Tutorial notices unavailable on this server.\r\n"));
    } else if panel.tutorial.is_empty() {
        text.push_str(tr!("No tutorial notices received.\r\n"));
    }
    for line in &panel.tutorial {
        text.push_str(&hint_text(line));
        text.push_str("\r\n");
    }
    text.push_str("\r\n");
    if !panel.save_selected {
        text.push_str(tr!("Server-save notices unavailable on this server."));
    } else if let Some(minutes) = panel.save_minutes {
        text.push_str(&lfmt!("Last server announcement: server save in {minutes} minute{}. Please find a safe place to log out.", if minutes == 1 { "" } else { "s" },minutes=minutes));
    } else {
        text.push_str(tr!("No server-save announcement received."));
    }
    text.push_str("\r\n");
    text.push_str(&panel.events.text());
    text
}
