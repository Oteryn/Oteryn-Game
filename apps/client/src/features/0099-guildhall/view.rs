use crate::play::{PlayLink, feature_0115_mail::view::form::Form, mailbox::lock};
use oteryn_client_ui::guildhall::{leadership_guild, panel_text, successors};

impl PlayLink {
    pub fn guildhall_panel(&self) -> oteryn_client_ui::guildhall::Panel {
        lock(&self.mailbox).properties.guildhall.clone()
    }
}

pub(in crate::play) fn form(_link: &PlayLink) -> Form {
    Form {
        title: "Guildhall leadership",
        labels: &[],
        buttons: &["Next successor", "Transfer", "Refresh guild"],
        snapshot: |mailbox| {
            let panel = &mailbox.properties.guildhall;
            let guild = &mailbox.guild;
            let pending = panel.pending || (panel.selected && guild.pending);
            let mut text = panel_text(panel);
            if panel.selected && guild.pending && !panel.pending {
                text.push_str("\r\n");
                text.push_str("Refreshing the guild roster");
            } else if panel.selected && !pending {
                let candidates = if leadership_guild(guild).is_some() {
                    let names: Vec<_> = successors(guild)
                        .map(|member| member.name.as_str())
                        .collect();
                    if names.is_empty() {
                        "No vice leaders are available".into()
                    } else {
                        format!(
                            "Eligible successors: {}\r\nSuccessor: {}",
                            names.join(", "),
                            panel
                                .selected_successor(guild)
                                .map_or("Choose a vice leader", |member| &member.name)
                        )
                    }
                } else if guild.own.as_ref().is_some_and(|own| own.own_rank != 1) {
                    "Only the guild leader can transfer leadership".into()
                } else {
                    "Refresh the guild to load the successor roster".into()
                };
                text.push_str("\r\n");
                text.push_str(&candidates);
            }
            (panel.open, pending, vec![], text)
        },
        set_open: |mailbox, value| mailbox.properties.guildhall.open = value,
        submit: |mailbox, commands, action, _| super::input::submit_form(mailbox, commands, action),
    }
}
