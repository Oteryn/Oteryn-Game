use crate::play::{PlayLink, mailbox::lock};
impl PlayLink {
    pub fn guild_war_panel(&self) -> oteryn_client_ui::guild_war::Panel {
        lock(&self.mailbox).properties.guild_war.clone()
    }
}

pub(in crate::play) fn form(link: &PlayLink) -> crate::play::feature_0115_mail::view::form::Form {
    use crate::play::feature_0115_mail::view::form::Form;
    let stakes_selected = lock(&link.mailbox).properties.guild_war.stakes_selected;
    Form {
        title: "Guild wars",
        labels: if stakes_selected {
            &[
                "Opponent guild UUID (declare) or war UUID",
                "Frag limit (declare)",
                "Duration in days (declare)",
                "Declaring guild stake (gold, optional, plus a 1,000-gold fee)",
                "Opposing guild stake (gold, blank to match, 0 for no stake, plus a 1,000-gold fee)",
            ]
        } else {
            &[
                "Opponent guild UUID (declare) or war UUID",
                "Frag limit (declare)",
                "Duration in days (declare)",
                "Stake per guild (gold, optional, plus a 1,000-gold fee)",
            ]
        },
        buttons: &["Declare", "Accept", "Refuse", "Cancel"],
        snapshot: |mailbox| {
            let panel = &mailbox.properties.guild_war;
            (
                panel.open,
                panel.pending,
                panel.fields[..if panel.stakes_selected { 5 } else { 4 }].to_vec(),
                oteryn_client_ui::guild_war::panel_text(panel),
            )
        },
        set_open: |mailbox, value| mailbox.properties.guild_war.open = value,
        submit: |mailbox, commands, action, values| {
            let panel = &mut mailbox.properties.guild_war;
            if panel.pending {
                return;
            }
            for (index, value) in values.into_iter().enumerate() {
                super::input::edit(panel, index, value);
            }
            let intent = match action {
                0 => oteryn_client_ui::guild_war::Intent::Declare,
                1 => oteryn_client_ui::guild_war::Intent::Accept,
                2 => oteryn_client_ui::guild_war::Intent::Refuse,
                3 => oteryn_client_ui::guild_war::Intent::Cancel,
                _ => return,
            };
            super::input::submit(mailbox, commands, intent);
        },
    }
}
