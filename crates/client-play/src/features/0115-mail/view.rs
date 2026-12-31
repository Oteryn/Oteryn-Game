use crate::play::{PlayLink, mailbox::lock};
impl PlayLink {
    pub fn mail_panel(&self) -> oteryn_client_ui::mail::Panel {
        lock(&self.mailbox).properties.mail.clone()
    }
}

pub(in crate::play) fn form_window(_link: &PlayLink) -> crate::play::feature_0115_mail::view::form::Form {
    use crate::play::feature_0115_mail::view::form::Form;
    Form {
        title: "Writing and mail",
        labels: &[
            "Selected item",
            "Selected mailbox (for posting)",
            "Text (include recipient address for mail)",
        ],
        buttons: &["Write", "Post"],
        snapshot: |mailbox| {
            let properties = &mailbox.properties;
            let panel = &properties.mail;
            let mut text = oteryn_client_ui::mail::panel_text(panel);
            if !panel.pending
                && let Ok(handle) = super::protocol::handle(&panel.fields[0])
                && let Some(attribution) = oteryn_client_ui::item_inscription::attribution_text(
                    &properties.mail_inscription.known,
                    handle.get(),
                )
            {
                text.push_str("\r\n");
                text.push_str(&attribution);
            }
            (panel.open, panel.pending, panel.fields.to_vec(), text)
        },
        set_open: |mailbox, value| mailbox.properties.mail.open = value,
        submit: |mailbox, commands, action, values| {
            if values.iter().any(|value| !oteryn_client_ui::modal_dialogs::TextEditor::accepts(value, 7996)) {
                mailbox.properties.mail.feedback = "A form field exceeds its UTF-8 byte limit or contains invalid text".into();
                return;
            }
            let panel = &mut mailbox.properties.mail;
            if panel.pending {
                return;
            }
            for (index, value) in values.into_iter().enumerate() {
                super::input::edit(panel, index, value);
            }
            let intent = match action {
                0 => oteryn_client_ui::mail::Intent::Write,
                1 => oteryn_client_ui::mail::Intent::Post,
                _ => return,
            };
            super::input::submit(mailbox, commands, intent);
        },
    }
}

#[path = "form.rs"]
pub(in crate::play) mod form;


#[cfg(any(test, feature = "test-support"))]
#[path = "view/dialog_preferences.rs"]
pub(in crate::play) mod dialog_preferences;
