use crate::play::{PlayLink, mailbox::lock};
impl PlayLink {
    pub fn exiva_panel(&self) -> oteryn_client_ui::exiva_settings::ExivaPanel {
        lock(&self.mailbox).exiva.clone()
    }
}

/// Exiva permissions for the shared frontend. The marked permissions wait for Apply, which also
/// adds the typed names; the other buttons ask at once.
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
    crate::play::feature_0115_mail::view::form::Form {
        title: tr!("Exiva permissions"),
        labels: &[
            "Player name to add",
            "Player row to remove (from 1)",
            "Marked permissions",
            "Guild name",
            "Guild list",
        ],
        buttons: if lock(&link.mailbox).exiva.list.is_some() {
            &[
                "Refresh",
                "Add name",
                "Remove selected",
                "Apply",
                "Allow guild",
                "Remove guild",
            ]
        } else {
            &["Refresh"]
        },
        snapshot: |mailbox| {
            let panel = &mailbox.exiva;
            let mut text = String::new();
            if let Some(list) = &panel.list {
                for (index, (_, name)) in list.players.iter().enumerate() {
                    text.push_str(&format!("{}. {name}\n", index + 1));
                }
                for (bit, mode) in MODES.iter().enumerate() {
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
                vec![
                    String::new(),
                    String::new(),
                    panel
                        .unapplied()
                        .map_or_else(String::new, |modes| modes.to_string()),
                    String::new(),
                    (panel.unapplied_guilds()).map_or_else(String::new, |modes| modes.to_string()),
                ],
                text,
            )
        },
        set_open: |mailbox, value| {
            mailbox.exiva.open = value;
            mailbox.exiva.draft = None;
            mailbox.exiva.guild_draft = None;
            mailbox.exiva.added.clear();
        },
        submit: |mailbox, commands, action, values| {
            use crate::play::feature_0115_mail::view::form::field;
            if action != 0 && mailbox.exiva.list.is_none() {
                mailbox.exiva.error = Some(tr!("Exiva request refused; refresh the list"));
                return;
            }
            // Refresh shows the server's permissions again; the other buttons keep the marks.
            mailbox.exiva.draft = if action == 0 {
                None
            } else {
                field(&values, 2).parse().ok()
            };
            mailbox.exiva.guild_draft = (field(&values, 4).parse().ok()).filter(|_| action != 0);
            // A pasted list has a name in each line, or commas between them.
            let mut names: Vec<String> = Vec::new();
            for name in field(&values, 0).split(['\n', '\r', ',', ';']) {
                let name = name.trim();
                if !name.is_empty() && !holds(&names, name) {
                    names.push(name.to_owned());
                }
            }
            // A name that left the field may be typed again.
            mailbox.exiva.added.retain(|name| holds(&names, name));
            if action == 3 {
                apply(mailbox, commands, names);
                return;
            }
            if action == 1 && names.len() > 1 {
                add_names(mailbox, commands, names);
                return;
            }
            let payload = match action {
                0 => Some(vec![5]),
                1 => {
                    let mut payload = vec![6];
                    payload.extend(names.concat().as_bytes());
                    Some(payload)
                }
                2 => {
                    let payload = field(&values, 1)
                        .parse::<usize>()
                        .ok()
                        .and_then(|row| row.checked_sub(1))
                        .and_then(|row| mailbox.exiva.list.as_ref()?.players.get(row))
                        .map(|(id, _)| {
                            let mut bytes = vec![2];
                            bytes.extend(id);
                            bytes
                        });
                    if payload.is_none() {
                        mailbox.exiva.error = Some(tr!("Enter a player row from the list"));
                    }
                    payload
                }
                4 | 5 => guild_change(&mut mailbox.exiva, field(&values, 3).trim(), action == 4),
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

/// Puts a guild on the list by its name, or takes it from the list again.
fn guild_change(
    panel: &mut oteryn_client_ui::exiva_settings::ExivaPanel,
    name: &str,
    add: bool,
) -> Option<Vec<u8>> {
    if add && !name.is_empty() {
        return Some([&[8][..], name.as_bytes()].concat());
    }
    let listed = panel.guild_list.as_ref().and_then(|list| {
        let mut guilds = list.players.iter();
        guilds.find(|(_, guild)| guild.eq_ignore_ascii_case(name))
    });
    let payload = listed.map(|(guild, _)| [&[4][..], guild].concat());
    if payload.is_none() {
        panel.error = Some(tr!("Choose a guild from the list first"));
    }
    payload
}

fn holds(names: &[String], name: &str) -> bool {
    names.iter().any(|known| known.eq_ignore_ascii_case(name))
}

/// The server takes one name at a time, so each goes out in its own command.
fn add_names(
    mailbox: &mut crate::play::mailbox::Mailbox,
    commands: &tokio::sync::mpsc::UnboundedSender<crate::combat_input::PlayCommand>,
    names: Vec<String>,
) {
    let changes = names
        .into_iter()
        .map(|name| ([&[6][..], name.as_bytes()].concat(), name))
        .collect();
    change(mailbox, commands, changes);
}

/// Sends the marked permissions and then the typed names.
fn apply(
    mailbox: &mut crate::play::mailbox::Mailbox,
    commands: &tokio::sync::mpsc::UnboundedSender<crate::combat_input::PlayCommand>,
    names: Vec<String>,
) {
    let mut changes = Vec::new();
    if let Some(modes) = mailbox.exiva.unapplied() {
        changes.push((vec![0, modes], tr!("the permissions").to_owned()));
    }
    if let Some(modes) = mailbox.exiva.unapplied_guilds() {
        changes.push((vec![9, modes], tr!("the permissions").to_owned()));
    }
    // The field keeps its words after "Add": a name that is in the list needs nothing more, also
    // when the player removes it from the list afterwards.
    let panel = &mut mailbox.exiva;
    for name in names {
        let listed = panel.list.as_ref().is_some_and(|list| {
            (list.players.iter()).any(|(_, player)| player.eq_ignore_ascii_case(&name))
        });
        if holds(&panel.added, &name) {
            continue;
        }
        if listed {
            panel.added.push(name);
        } else {
            changes.push(([&[6][..], name.as_bytes()].concat(), name));
        }
    }
    if changes.is_empty() {
        mailbox.exiva.error = Some(tr!("There is nothing to apply"));
        return;
    }
    change(mailbox, commands, changes);
}

/// Sends these payloads in order; a refusal is told with the name that stands beside it.
fn change(
    mailbox: &mut crate::play::mailbox::Mailbox,
    commands: &tokio::sync::mpsc::UnboundedSender<crate::combat_input::PlayCommand>,
    changes: Vec<(Vec<u8>, String)>,
) {
    use crate::combat_input::PlayCommand;
    use oteryn_client_ui::exiva_settings::{request, valid_name};
    let panel = &mut mailbox.exiva;
    let (payloads, names): (Vec<Vec<u8>>, Vec<String>) = changes.into_iter().unzip();
    let valid = payloads
        .iter()
        .zip(&names)
        .all(|(payload, name)| payload.first() != Some(&6) || valid_name(name));
    if !valid {
        panel.error = Some(tr!("Enter a valid character name"));
        return;
    }
    let mut payloads = payloads.into_iter();
    let Some(first) = payloads.next().and_then(|first| request(panel, first)) else {
        return;
    };
    // A single change needs no name in its answer.
    if names.len() > 1 {
        panel.adding = names;
    }
    for payload in std::iter::once(first).chain(payloads) {
        if commands.send(PlayCommand::Exiva(payload)).is_err() {
            panel.adding.clear();
            panel.pending = false;
            panel.error = Some(tr!("Session ended"));
            return;
        }
    }
}
