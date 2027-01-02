use super::state::GuildRoomState;
use crate::chat::ChatPanel;
use oteryn_client_runtime::chat::ChatIntent;
#[must_use]
pub fn available(panel: &ChatPanel) -> bool {
    panel.selected && panel.guild_selected && matches!(panel.guild, GuildRoomState::Member { .. })
}
pub fn request(panel: &mut ChatPanel) -> Option<ChatIntent> {
    if !available(panel) || panel.pending {
        panel.feedback = Some(tr!("Guild chat unavailable or waiting for the server").into());
        return None;
    }
    if panel.text.trim().is_empty() || panel.text.len() > 1_020 || panel.text.contains('\0') {
        panel.feedback = Some(tr!("Enter a message of at most 1,020 bytes").into());
        return None;
    }
    panel.pending = true;
    panel.feedback = None;
    Some(ChatIntent::Guild {
        text: panel.text.clone(),
    })
}

/// Replace the chat snapshot projection; negotiated Guild Own responses in play
/// override this join-time membership after guild queries and actions.
pub fn replace_state(panel: &mut ChatPanel, selected: bool, guild: GuildRoomState) {
    let moved = matches!((&panel.guild, &guild), (
        GuildRoomState::Member { guild_id: old, .. },
        GuildRoomState::Member { guild_id: new, .. },
    ) if old != new);
    // The notice follows the message of the guild; without a message it goes.
    if let (
        Some(shown),
        GuildRoomState::Member { motd: old, .. },
        GuildRoomState::Member { motd, .. },
    ) = (&mut panel.guild_motd_notice, &panel.guild, &guild)
        && old != motd
    {
        shown.clone_from(motd);
    }
    if (panel.guild_motd_notice.as_ref()).is_some_and(String::is_empty) {
        panel.guild_motd_notice = None;
    }
    panel.guild_selected = selected;
    panel.guild = guild;
    if moved || !available(panel) {
        panel.guild_open = false;
        panel.guild_motd_notice = None;
        panel.console.end_channel(&crate::chat::ChannelTab::Guild);
        panel.discard_ended_draft();
    }
}
