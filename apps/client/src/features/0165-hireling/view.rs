use crate::play::{PlayLink, mailbox::lock};
use oteryn_client_ui::hireling::HirelingPanel;

impl PlayLink {
    #[must_use]
    pub fn hireling_panel(&self) -> HirelingPanel {
        lock(&self.mailbox).hireling.clone()
    }
}

/// Banker hireling controls for the shared frontend.
pub(in crate::play) fn form(link: &PlayLink) -> crate::play::feature_0115_mail::view::form::Form {
    use crate::play::feature_0250_hireling_management::input as management;
    use oteryn_client_ui::hireling::{Intent, panel_text};
    use oteryn_client_ui::hireling_management::Intent as ManagementIntent;
    let mailbox = lock(&link.mailbox);
    let buttons: &'static [&'static str] = if mailbox.hireling.managed_identity.is_some() {
        &["Dismiss", "Refresh"]
    } else if mailbox.hireling_management.selected && !mailbox.hireling.selected {
        &["Refresh"]
    } else {
        &["Summon banker", "Dismiss", "Refresh", "Map location"]
    };
    crate::play::feature_0115_mail::view::form::Form {
        title: tr!("Banker Hireling"),
        labels: &[],
        buttons,
        snapshot: |mailbox| {
            let panel = &mailbox.hireling;
            // The crosshair pick hides the window so the map takes the next click; the pick,
            // Escape or a secondary click shows it again.
            let open = panel.open && !mailbox.hireling_shutdown && !mailbox.hireling_picking;
            if let Some(identity) = panel.managed_identity {
                let management = &mailbox.hireling_management;
                let mut text = management
                    .entries
                    .iter()
                    .find(|entry| entry.hireling == identity)
                    .map_or_else(
                        || tr!("Select an owned hireling").to_owned(),
                        |entry| {
                            // The Banker service requires skill 1001 (bit zero).
                            let status = match (entry.position.is_some(), entry.skills & 1 != 0) {
                                (true, true) => tr!("Banker hireling: summoned"),
                                (true, false) => tr!("Active"),
                                (false, _) => tr!("In lamp"),
                            };
                            format!("{}\r\n{status}", entry.name)
                        },
                    );
                if let Some(feedback) = management.feedback {
                    text.push_str("\r\n");
                    text.push_str(feedback);
                }
                (open, management.pending.is_some(), Vec::new(), text)
            } else {
                (open, panel.pending.is_some(), Vec::new(), panel_text(panel))
            }
        },
        set_open: |mailbox, value| {
            mailbox.hireling.open = value;
            mailbox.hireling_picking &= value;
        },
        submit: |mailbox, commands, action, _| {
            if let Some(hireling) = mailbox.hireling.managed_identity {
                let intent = match action {
                    0 => ManagementIntent::ReturnToLamp { hireling },
                    1 => ManagementIntent::List,
                    _ => return,
                };
                management::submit(&mut mailbox.hireling_management, commands, intent);
                return;
            }
            if mailbox.hireling_management.selected && !mailbox.hireling.selected {
                if action == 0 {
                    super::input::submit(&mut mailbox.hireling, commands, Intent::Refresh);
                }
                return;
            }
            if action == 3 {
                // Tibia Global's crosshair pick: the next map click next to the player.
                mailbox.hireling_picking = true;
                mailbox.hireling.feedback = Some(tr!("Select an adjacent summon location"));
                return;
            }
            let intent = match action {
                0 => Intent::Summon,
                1 => Intent::Dismiss,
                2 => Intent::Refresh,
                _ => return,
            };
            super::input::submit(&mut mailbox.hireling, commands, intent);
        },
    }
}
