use crate::play::{PlayLink, mailbox::lock};
pub(in crate::play) const TITLE: &str = "Raid schedule";

impl PlayLink {
    pub fn raid_schedule_panel(&self) -> oteryn_client_ui::raid_schedule::Panel {
        lock(&self.mailbox).properties.raid_schedule.clone()
    }
}

pub(in crate::play) fn form(link: &PlayLink) -> crate::play::feature_0115_mail::view::form::Form {
    use crate::play::feature_0115_mail::view::form::Form;
    Form {
        title: TITLE,
        labels: &[],
        buttons: match lock(&link.mailbox).properties.raid_schedule.announcements {
            Some(true) => &["Refresh", "Disable raid announcements"],
            Some(false) => &["Refresh", "Enable raid announcements"],
            None => &["Refresh"],
        },
        snapshot: |mailbox| {
            let panel = &mailbox.properties.raid_schedule;
            (
                panel.open,
                panel.pending,
                panel.fields.to_vec(),
                oteryn_client_ui::raid_schedule::panel_text(panel),
            )
        },
        set_open: |mailbox, value| mailbox.properties.raid_schedule.open = value,
        submit: |mailbox, commands, action, values| {
            let panel = &mut mailbox.properties.raid_schedule;
            if panel.pending {
                return;
            }
            for (index, value) in values.into_iter().enumerate() {
                super::input::edit(panel, index, value);
            }
            use oteryn_client_ui::raid_schedule::Intent;
            let intent = match (action, panel.announcements) {
                (0, _) => Intent::Query,
                (1, Some(enabled)) => Intent::SetAnnouncements(!enabled),
                _ => return,
            };
            super::input::submit(mailbox, commands, intent);
        },
    }
}
