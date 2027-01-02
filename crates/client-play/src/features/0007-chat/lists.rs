//! Ignore, whitelist and blacklist editing for the chat communication lists. The generic
//! form window presents it; a chat message's menu opens it with the speaker's name.
use crate::play::{PlayLink, feature_0115_mail::view::form, mailbox::lock};
use oteryn_client_ui::chat::CommunicationList;

impl PlayLink {
    /// Opens the communication-lists form, the name field set to `name` when one is given.
    pub fn chat_lists_open(&self, name: Option<&str>) {
        let mut mailbox = lock(&self.mailbox);
        mailbox.chat_lists.0 = true;
        if let Some(name) = name {
            name.clone_into(&mut mailbox.chat_lists.1);
        }
        super::console::show_lists(&mut mailbox);
    }
}

pub(in crate::play) fn form(_link: &PlayLink) -> form::Form {
    form::Form {
        title: "Communication lists",
        labels: &["Player name"],
        buttons: &[
            "Ignore",
            "Whitelist",
            "Blacklist",
            "Remove from lists",
            "Block private messages",
            "Block yells",
            "Suspend ignore list",
            "Suspend whitelist",
            "Allow VIP speakers",
            "Remove ignored player",
            "Remove allowed player",
        ],
        snapshot: |m| {
            (m.chat_lists.0, false, vec![m.chat_lists.1.clone()], {
                use oteryn_client_ui::localization::{Language, current};
                let pl = current() == Language::Pl;
                let prefs = &m.chat.console.communication;
                let flags = [
                    prefs.block_private,
                    prefs.block_yells,
                    prefs.ignore_suspended,
                    prefs.whitelist_suspended,
                    prefs.allow_vips,
                ];
                let names = if pl {
                    [
                        "Blokada wiadomości prywatnych",
                        "Blokada krzyków",
                        "Pauza ignorowania",
                        "Pauza białej listy",
                        "Wyjątki VIP",
                    ]
                } else {
                    [
                        "Block private messages",
                        "Block yells",
                        "Suspend ignore list",
                        "Suspend whitelist",
                        "Allow VIP speakers",
                    ]
                };
                let mut lines = vec![m.chat.feedback.clone().unwrap_or_default()];
                for (name, enabled) in names.into_iter().zip(flags) {
                    let status = match (pl, enabled) {
                        (true, true) => "tak",
                        (true, false) => "nie",
                        (false, true) => "yes",
                        (false, false) => "no",
                    };
                    lines.push(format!("{name}  ·  {status}"));
                }
                lines.join("\n")
            })
        },
        set_open: |m, open| m.chat_lists.0 = open,
        submit: |m, commands, action, values| {
            let prefs = &mut m.chat.console.communication;
            let toggle = match action {
                4 => Some(&mut prefs.block_private),
                5 => Some(&mut prefs.block_yells),
                6 => Some(&mut prefs.ignore_suspended),
                7 => Some(&mut prefs.whitelist_suspended),
                8 => Some(&mut prefs.allow_vips),
                _ => None,
            };
            if let Some(toggle) = toggle {
                *toggle = !*toggle;
                m.chat_private.communication = prefs.clone();
                m.chat_party_room.communication = prefs.clone();
                if action == 8
                    && prefs.allow_vips
                    && let Some(command) = oteryn_client_ui::vip::request(
                        &mut m.vip,
                        oteryn_client_ui::vip::Intent::Query(0),
                    )
                    && commands
                        .send(crate::combat_input::PlayCommand::Vip(command))
                        .is_err()
                {
                    m.vip.pending = false;
                }
                super::console::show_lists(m);
                return;
            }
            let list = match action {
                0 | 9 => Some(CommunicationList::Ignore),
                1 | 10 => Some(CommunicationList::Whitelist),
                2 => Some(CommunicationList::Blacklist),
                _ => None,
            };
            let name = form::field(&values, 0);
            if values.len() == 1 {
                name.clone_into(&mut m.chat_lists.1);
            }
            super::console::edit_lists(m, list, name, action <= 2);
        },
    }
}
