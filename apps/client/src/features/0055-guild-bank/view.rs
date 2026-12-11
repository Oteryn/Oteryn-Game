use crate::play::{PlayLink, mailbox::lock};
impl PlayLink {
    pub fn guild_bank_panel(&self) -> oteryn_client_ui::guild_bank::Panel {
        lock(&self.mailbox).properties.guild_bank.clone()
    }
}

pub(in crate::play) fn form(_link: &PlayLink) -> crate::play::feature_0115_mail::view::form::Form {
    use crate::play::feature_0115_mail::view::form::Form;
    Form {
        title: "Guild bank",
        labels: &[
            "Guild UUID",
            "Amount",
            "Type the guild name to confirm disbanding",
        ],
        buttons: &[
            "Refresh",
            "Deposit",
            "Withdraw",
            "Claims",
            "Claim",
            "Older",
            "MoreClaims",
            "Disband",
        ],
        snapshot: |mailbox| {
            let panel = &mailbox.properties.guild_bank;
            (
                panel.open,
                panel.pending,
                [
                    panel.fields[0].clone(),
                    panel.fields[1].clone(),
                    String::new(),
                ]
                .to_vec(),
                oteryn_client_ui::guild_bank::panel_text(panel),
            )
        },
        set_open: |mailbox, value| mailbox.properties.guild_bank.open = value,
        submit: |mailbox, commands, action, values| {
            let panel = &mut mailbox.properties.guild_bank;
            if panel.pending {
                return;
            }
            let mut values = values.into_iter();
            for (index, value) in values.by_ref().take(panel.fields.len()).enumerate() {
                super::input::edit(panel, index, value);
            }
            if action == 7 {
                let confirmation = values.next().unwrap_or_default();
                super::input::submit(mailbox, commands, |panel| {
                    super::protocol::disband_command(panel, confirmation)
                });
                return;
            }
            let intent = match action {
                0 => oteryn_client_ui::guild_bank::Intent::Refresh,
                1 => oteryn_client_ui::guild_bank::Intent::Deposit,
                2 => oteryn_client_ui::guild_bank::Intent::Withdraw,
                3 => oteryn_client_ui::guild_bank::Intent::Claims,
                4 => oteryn_client_ui::guild_bank::Intent::Claim,
                5 => oteryn_client_ui::guild_bank::Intent::Older,
                6 => oteryn_client_ui::guild_bank::Intent::MoreClaims,
                _ => return,
            };
            super::input::submit(mailbox, commands, |panel| {
                super::protocol::command(panel, intent)
            });
        },
    }
}
