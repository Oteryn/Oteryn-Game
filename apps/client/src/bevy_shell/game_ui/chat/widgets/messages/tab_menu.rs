//! The menu of a console tab: OTClient's `processChannelTabMenu`.
use super::*;
use oteryn_client_ui::chat::ChannelTab;

/// What the entry does to the clicked tab, which need not be the selected one.
#[derive(Clone, Copy)]
pub(in super::super) enum TabAction {
    /// Names a player for the own private channel.
    ChannelPlayer,
    Close,
    Mirror,
    CloseMirror,
    ServerMessages,
}

impl TabAction {
    pub(super) fn run(self, link: &crate::play::PlayLink, control: &MessageControl) {
        match self {
            // The private-channel window has the name field and both buttons.
            Self::ChannelPlayer => link.chat_private_open(),
            Self::Close => {
                if let Some(channel) = &control.channel {
                    link.chat_close_channel(channel);
                }
            }
            Self::Mirror => link.chat_console_mirror_tab(control.tab, control.channel.clone()),
            Self::CloseMirror => link.chat_console_mirror_close(),
            Self::ServerMessages => {
                let _ = link.utility_action(crate::play::UtilityAction::ToggleServerMessages);
            }
        }
    }
}

pub(in crate::bevy_shell::game_ui::chat) fn tab_menu(
    event: On<PointerClick>,
    tabs: Query<&Control>,
    owner: NonSend<HostOwner>,
    guard: ModalGuard,
    (skins, scale): (Res<Skins>, Option<Res<UiScale>>),
    mut state: ResMut<ChatState>,
    mut commands: Commands,
) {
    if event.button != PointerButton::Secondary
        || owner.modal_active()
        || !guard.allows(event.entity)
    {
        return;
    }
    let (Ok(clicked), Some(play)) = (tabs.get(event.entity), &owner.play) else {
        return;
    };
    let Action::Tab(clicked_tab) = &clicked.action else {
        return;
    };
    if clicked.generation != owner.generation() {
        return;
    }
    let panel = play.link.chat_panel();
    let console = &panel.console;
    let (tab, channel) = match clicked_tab {
        commands::Tab::Fixed(tab) => (*tab, None),
        commands::Tab::Channel(channel) => (console.tab, Some(channel.clone())),
    };
    let own = play
        .link
        .chat_private_panel()
        .list
        .and_then(|list| list.own_channel);
    let mut rows: Vec<(Option<MessageAction>, String)> = Vec::new();
    if own.is_some_and(|id| channel == Some(ChannelTab::Private(id))) {
        rows.extend([
            (
                Some(MessageAction::Tab(TabAction::ChannelPlayer)),
                menu_text("Invite player", "Zaproś gracza").to_owned(),
            ),
            (
                Some(MessageAction::Tab(TabAction::ChannelPlayer)),
                menu_text("Exclude player", "Usuń gracza").into(),
            ),
            (None, String::new()),
        ]);
    }
    if channel
        .as_ref()
        .is_some_and(|channel| *channel != ChannelTab::ServerLog)
    {
        rows.extend([
            (
                Some(MessageAction::Tab(TabAction::Close)),
                menu_text("Close", "Zamknij").to_owned(),
            ),
            (
                Some(MessageAction::Tab(TabAction::ServerMessages)),
                if console.show_server_messages {
                    menu_text("Hide Server Messages", "Ukryj wiadomości serwera")
                } else {
                    menu_text("Show Server Messages", "Pokaż wiadomości serwera")
                }
                .into(),
            ),
            (None, String::new()),
        ]);
    }
    let mirrored = console.mirror_channel == channel
        && match &channel {
            Some(_) => console.mirror.is_some(),
            None => console.mirror == Some(tab),
        };
    rows.push(if mirrored {
        (
            Some(MessageAction::Tab(TabAction::CloseMirror)),
            menu_text("Close Mirrored Tab", "Zamknij kopię karty").into(),
        )
    } else {
        (
            Some(MessageAction::Tab(TabAction::Mirror)),
            menu_text("Mirror This Tab", "Powiel kartę").into(),
        )
    });
    // The log of a tab is at hand only while the tab is open.
    let current = console.current == channel && console.tab == tab;
    if current {
        rows.extend([
            (None, String::new()),
            (
                Some(MessageAction::Save),
                menu_text("Save Messages", "Zapisz wiadomości").to_owned(),
            ),
            (
                Some(MessageAction::SaveAs),
                menu_text("Save Messages As…", "Zapisz wiadomości jako…").into(),
            ),
            (
                Some(MessageAction::Clear),
                menu_text("Clear Messages", "Wyczyść wiadomości").into(),
            ),
        ]);
    }
    let position = event.pointer.location().position;
    let message = MessageRow {
        generation: owner.generation(),
        row: RenderedRow {
            text: String::new(),
            line: None,
            recipient: None,
            npc: None,
            notice: None,
            font_px: console.display.font_px,
        },
    };
    state.menu = Some(open_actions(
        &mut commands,
        &skins,
        (position, scale.as_deref()),
        rows,
        |action| MessageControl {
            message: message.clone(),
            scope: panel.scope,
            position,
            tab,
            channel: channel.clone(),
            action,
        },
    ));
}
