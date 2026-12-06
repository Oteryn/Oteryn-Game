use crate::play::{PlayLink, mailbox::lock};
impl PlayLink {
    pub fn timed_item_panel(&self) -> oteryn_client_ui::timed_item::Panel {
        lock(&self.mailbox).properties.timed_item.clone()
    }
}

pub(in crate::play) fn form(link: &PlayLink) -> crate::play::feature_0115_mail::view::form::Form {
    use crate::play::feature_0115_mail::view::form::Form;
    let mailbox = lock(&link.mailbox);
    let buttons: &[_] = if mailbox.properties.timed_item.open
        && other_repair_target(&mailbox).is_some()
    {
        &["Inspect", "Use"]
    } else {
        &["Inspect", "Use", "Repair"]
    };
    Form {
        title: "Timed items",
        labels: &["Item handle", "Expected revision"],
        buttons,
        snapshot: |mailbox| {
            let panel = &mailbox.properties.timed_item;
            let mut text = oteryn_client_ui::timed_item::panel_text(panel);
            if panel.open && panel.selected && super::input::repair_npc(mailbox).is_some() {
                let offer = repair_selection_error(mailbox)
                    .unwrap_or_else(|| "Repair worn soft boots with Aldo for 10,000 gold.".into());
                text.push_str("\r\n");
                text.push_str(&offer);
            }
            (panel.open, panel.pending, panel.fields.to_vec(), text)
        },
        set_open: |mailbox, value| mailbox.properties.timed_item.open = value,
        submit: |mailbox, commands, action, values| {
            let panel = &mailbox.properties.timed_item;
            if panel.pending {
                return;
            }
            use oteryn_client_ui::timed_item::Intent;
            let intent = match action {
                0 => Intent::Inspect,
                1 => Intent::Use,
                2 => Intent::Repair,
                _ => return,
            };
            if intent == Intent::Repair {
                if values.as_slice() != panel.fields || panel.fields[0].is_empty() {
                    mailbox.properties.timed_item.feedback =
                        "Select the worn soft boots again from the item menu".into();
                    return;
                }
                if let Some(message) = repair_selection_error(mailbox) {
                    mailbox.properties.timed_item.feedback = message;
                    return;
                }
            } else {
                for (index, value) in values.into_iter().enumerate() {
                    super::input::edit(&mut mailbox.properties.timed_item, index, value);
                }
            }
            super::input::submit(mailbox, commands, intent);
        },
    }
}

fn other_repair_target(mailbox: &crate::play::mailbox::Mailbox) -> Option<oteryn_session::ItemHandle> {
    let target = &mailbox.properties.timed_item.fields[0];
    super::input::preferred_repair_target(mailbox, target)
        .filter(|&preferred| target.trim().parse() != Ok(preferred))
}

fn repair_selection_error(mailbox: &crate::play::mailbox::Mailbox) -> Option<String> {
    let target = &mailbox.properties.timed_item.fields[0];
    let preferred = super::input::preferred_repair_target(mailbox, target);
    match preferred {
        Some(preferred) if target.trim().parse() != Ok(preferred) => Some(format!(
            "Aldo repairs the first matching pair in your main backpack. Choose Timed item on item {preferred}."
        )),
        Some(_) => None,
        None => Some(
            "Choose Timed item from the worn soft boots' item menu in your main backpack.".into(),
        ),
    }
}

#[cfg(bevy_shell)]
impl PlayLink {
    pub(crate) fn inspect_slot_expiry(&self, target: oteryn_session::ItemHandle) -> bool {
        use oteryn_client_runtime::{raw_feature::FeatureCommand, timed_item as wire};
        let mut mailbox = lock(&self.mailbox);
        let properties = &mut mailbox.properties;
        if !properties.timed_item.selected
            || properties.timed_item.pending
            || properties.expiry_pending.is_some()
        {
            return false;
        }
        let intent = wire::TimedItemIntent {
            action: wire::TimedAction::Inspect,
            target,
            expected_revision: 0,
            npc: None,
        };
        let Ok(payload) = wire::encode_timed_item_intent(intent) else {
            return false;
        };
        let command = FeatureCommand {
            capability: wire::CAPABILITY_TIMED_ITEM_V1,
            kind: wire::COMMAND_TYPE_TIMED_ITEM_INTENT,
            payload,
        };
        if self
            .commands
            .send(crate::combat_input::PlayCommand::Feature(command))
            .is_err()
        {
            return false;
        }
        properties.expiry_pending = Some(target);
        true
    }

    pub(crate) fn take_slot_expiry(
        &self,
    ) -> Option<(
        oteryn_session::ItemHandle,
        Option<oteryn_client_runtime::timed_item::TimedItemResult>,
    )> {
        lock(&self.mailbox).properties.expiry_reply.take()
    }
}
