use crate::play::{PlayLink, mailbox::lock};
impl PlayLink {
    pub fn house_furniture_panel(&self) -> oteryn_client_ui::house_furniture_wrap::Panel {
        use crate::play::activity_scope::PanelRead;
        let mailbox = lock(&self.mailbox);
        let mut panel = mailbox.properties.house_furniture_wrap.clone();
        panel.pending |= mailbox.panel_read_pending(PanelRead::HouseFurniture);
        panel
    }
}

pub(in crate::play) fn form(link: &PlayLink) -> crate::play::feature_0115_mail::view::form::Form {
    use oteryn_client_ui::house_furniture_wrap::Intent;
    use crate::play::feature_0115_mail::view::form::Form;
    Form {
        title: "House furniture",
        labels: if link.house_furniture_panel().clicked.is_some() {
            &[]
        } else {
            &["Furniture number from the list"]
        },
        buttons: &["Refresh", "Previous", "Next", "Wrap / place"],
        snapshot: |mailbox| {
            let panel = &mailbox.properties.house_furniture_wrap;
            (
                panel.open,
                panel.pending || mailbox.panel_read_pending(crate::play::activity_scope::PanelRead::HouseFurniture),
                if panel.clicked.is_some() {
                    Vec::new()
                } else {
                    vec![panel.choice.clone()]
                },
                oteryn_client_ui::house_furniture_wrap::panel_text(panel),
            )
        },
        set_open: |mailbox, value| mailbox.properties.house_furniture_wrap.open = value,
        submit: |mailbox, commands, action, values| {
            let panel = &mut mailbox.properties.house_furniture_wrap;
            if panel.pending {
                return;
            }
            if let Some(value) = values
                .first()
                .filter(|value| value.len() <= 3 && value.chars().all(|ch| ch.is_ascii_digit()))
            {
                panel.choice = value.clone();
            } else if action == 3 && panel.clicked.is_none() {
                panel.feedback = tr!("Choose a furniture number from the list").into();
                return;
            }
            let intent = match action {
                0 => Intent::Refresh,
                1 => Intent::Previous,
                2 => Intent::Next,
                3 => Intent::Apply,
                _ => return,
            };
            super::input::submit(mailbox, commands, intent);
        },
    }
}
