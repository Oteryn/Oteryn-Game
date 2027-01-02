use crate::play::{PlayLink, mailbox::lock};
impl PlayLink {
    pub fn exiva_panel(&self) -> oteryn_client_ui::exiva_settings::ExivaPanel {
        lock(&self.mailbox).exiva.clone()
    }
}

/// Exiva permissions for the shared frontend; a mode button toggles that one permission.
/// Until the list is read only Refresh is offered; it keeps the first place, so a press
/// made before the list arrived never lands on another button.
pub(in crate::play) fn form(link: &PlayLink) -> crate::play::feature_0115_mail::view::form::Form {
    use crate::combat_input::PlayCommand;
    use oteryn_client_ui::exiva_settings::{panel_text, request};
    const MODES: [&str; 5] = [
        "Allow everyone",
        "Allow player list",
        "Allow own guild",
        "Allow own party",
        "Allow VIP list",
    ];
    let guilds = lock(&link.mailbox).exiva.guilds;
    crate::play::feature_0115_mail::view::form::Form {
        title: tr!("Exiva permissions"),
        labels: if guilds {
            &["Guild name", "Guild row to remove (from 1)"]
        } else {
            &["Player name to add", "Player row to remove (from 1)"]
        },
        buttons: if lock(&link.mailbox).exiva.list.is_none() {
            &["Refresh"]
        } else if guilds {
            &[
                "Refresh",
                "Add name",
                "Remove selected",
                "Allow guild list",
                "Players",
            ]
        } else {
            &[
                "Refresh",
                "Add name",
                "Remove selected",
                "Allow everyone",
                "Allow player list",
                "Allow own guild",
                "Allow own party",
                "Allow VIP list",
                "Guild",
            ]
        },
        snapshot: |mailbox| {
            let panel = &mailbox.exiva;
            let mut text = String::new();
            if let Some(list) = &panel.list {
                for (index, (_, name)) in list.players.iter().enumerate() {
                    text.push_str(&format!("{}. {name}\n", index + 1));
                }
                let modes: &[&str] = if panel.guilds {
                    &["Allow guild list"]
                } else {
                    &MODES
                };
                for (bit, mode) in modes.iter().enumerate() {
                    let mark = if list.modes & (1 << bit) != 0 {
                        "[x]"
                    } else {
                        "[ ]"
                    };
                    text.push_str(&format!("{mark} {mode}\n"));
                }
            }
            text.push_str(&panel_text(panel));
            (
                panel.open && !mailbox.quest_shutdown,
                // Refresh stays usable after a refused read; the other buttons need the list.
                panel.pending || !panel.selected,
                vec![String::new(); 2],
                text,
            )
        },
        set_open: |mailbox, value| mailbox.exiva.open = value,
        submit: |mailbox, commands, action, values| {
            use crate::play::feature_0115_mail::view::form::field;
            if action != 0 && mailbox.exiva.list.is_none() {
                mailbox.exiva.error = Some(tr!("Exiva request refused; refresh the list"));
                return;
            }
            let payload = match action {
                0 => Some(vec![if mailbox.exiva.guilds { 7 } else { 5 }]),
                3 if mailbox.exiva.guilds => mailbox
                    .exiva
                    .list
                    .as_ref()
                    .map(|list| vec![9, list.modes ^ 1]),
                4 if mailbox.exiva.guilds => Some(vec![5]),
                8 if !mailbox.exiva.guilds => Some(vec![7]),
                1 => {
                    let mut payload = vec![if mailbox.exiva.guilds { 8 } else { 6 }];
                    let name = field(&values, 0);
                    payload.extend(name.as_bytes());
                    Some(payload)
                }
                2 => {
                    let payload = field(&values, 1)
                        .parse::<usize>()
                        .ok()
                        .and_then(|row| row.checked_sub(1))
                        .and_then(|row| mailbox.exiva.list.as_ref()?.players.get(row))
                        .map(|(id, _)| {
                            let mut bytes = vec![if mailbox.exiva.guilds { 4 } else { 2 }];
                            bytes.extend(id);
                            bytes
                        });
                    if payload.is_none() {
                        mailbox.exiva.error = Some(tr!("Enter a player row from the list"));
                    }
                    payload
                }
                3..=7 if !mailbox.exiva.guilds => mailbox
                    .exiva
                    .list
                    .as_ref()
                    .map(|list| vec![0, list.modes ^ (1 << (action - 3))]),
                _ => None,
            };
            if let Some(payload) = payload
                && let Some(payload) = request(&mut mailbox.exiva, payload)
                && commands.send(PlayCommand::Exiva(payload)).is_err()
            {
                mailbox.exiva.pending = false;
                mailbox.exiva.error = Some(tr!("Session ended"));
            }
        },
    }
}
