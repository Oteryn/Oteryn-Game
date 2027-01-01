//! The chat buttons that belong to some tabs only.
use super::*;
use oteryn_client_ui::chat::ChannelTab;

/// Local Chat and the Server Log cannot be closed and take no server messages from elsewhere,
/// so they have neither button. The voice of local speech belongs to these two tabs only; on
/// the others the input keeps its place. The Exiva button stands only where the server of the
/// session answers it.
pub(in crate::bevy_shell::game_ui::chat) fn tools(
    owner: NonSend<HostOwner>,
    mut tools: Query<(&Control, &mut Node), Without<ModeButton>>,
    mut voices: Query<&mut Visibility, With<ModeButton>>,
) {
    let Some(play) = &owner.play else {
        return;
    };
    let current = play.link.chat_panel().console.current;
    let channel = current.is_some_and(|tab| tab != ChannelTab::ServerLog);
    let display = if channel {
        Display::Flex
    } else {
        Display::None
    };
    let exiva = if play.link.exiva_panel().selected {
        Display::Flex
    } else {
        Display::None
    };
    for (control, mut node) in &mut tools {
        let wanted = match control.action {
            Action::Close | Action::Link(ChatLink::ServerMessages) => display,
            Action::Link(ChatLink::Exiva) => exiva,
            _ => continue,
        };
        if node.display != wanted {
            node.display = wanted;
        }
    }
    let shown = if channel {
        Visibility::Hidden
    } else {
        Visibility::Inherited
    };
    for mut voice in &mut voices {
        if *voice != shown {
            *voice = shown;
        }
    }
}
