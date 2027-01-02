#[cfg(any(test, feature = "test-support", bevy_shell))]
#[path = "preview.rs"]
mod preview;
#[cfg(bevy_shell)]
#[path = "preview_assets.rs"]
pub mod preview_assets;
/// The podium form's title; the Bevy form window shows the artwork preview beside it.
pub const TITLE: &str = "House podium";
use crate::play::{PlayLink, mailbox::lock};
impl PlayLink {
    pub fn house_podium_panel(&self) -> oteryn_client_ui::house_podium::Panel {
        lock(&self.mailbox).properties.house_podium.clone()
    }
}

pub(in crate::play) fn form(link: &PlayLink) -> crate::play::feature_0115_mail::view::form::Form {
    use crate::play::feature_0115_mail::view::form::Form;
    const LABELS: &[&str] = &[
        "Podium item UUID",
        "Display: 1 outfit, 2 mount, 3 creature",
        "Direction: 0 north, 1 east, 2 south, 3 west",
        "Display content key",
        "Outfit sex: 1 female, 2 male",
        "Outfit addon bits: 0–3",
        "Illuminated: 0 off, 1 on",
        "Secondary mount content key",
    ];
    let panel = link.house_podium_panel();
    Form {
        title: TITLE,
        labels: if panel.full { LABELS } else { &LABELS[..4] },
        buttons: button_labels(&panel),
        snapshot: |mailbox| {
            let panel = &mailbox.properties.house_podium;
            (
                panel.open,
                panel.pending,
                panel
                    .fields
                    .iter()
                    .chain(panel.appearance.iter().filter(|_| panel.full))
                    .cloned()
                    .collect(),
                oteryn_client_ui::house_podium::panel_text(panel),
            )
        },
        set_open: |mailbox, value| mailbox.properties.house_podium.open = value,
        submit: |mailbox, commands, action, values| {
            let panel = &mut mailbox.properties.house_podium;
            if panel.pending {
                return;
            }
            for (index, value) in values.into_iter().enumerate() {
                super::input::edit(panel, index, value);
            }
            if (3..=5).contains(&action) {
                super::input::edit(panel, 1, (action - 2).to_string());
                return;
            }
            if action == 6 {
                let direction = panel.fields[2]
                    .parse::<u8>()
                    .ok()
                    .filter(|v| *v < 4)
                    .unwrap_or(0);
                super::input::edit(panel, 2, ((direction + 1) % 4).to_string());
                return;
            }
            if (8..=10).contains(&action) {
                use oteryn_client_ui::house_podium_flags::{Part, toggle};
                toggle(
                    panel,
                    [Part::Platform, Part::Outfit, Part::Mount][action - 8],
                );
                return;
            }
            let intent = match action {
                0 => oteryn_client_ui::house_podium::Intent::Refresh,
                1 => oteryn_client_ui::house_podium::Intent::Projection,
                2 => oteryn_client_ui::house_podium::Intent::Set,
                7 => {
                    panel.preview_requested = true;
                    oteryn_client_ui::house_podium::Intent::Preview
                }
                _ => return,
            };
            super::input::submit(mailbox, commands, intent);
        },
    }
}

fn button_labels(panel: &oteryn_client_ui::house_podium::Panel) -> &'static [&'static str] {
    const BUTTONS: &[&str] = &[
        "Refresh",
        "Projection",
        "Set",
        "Outfit",
        "Mount",
        "Creature",
        "Turn clockwise",
        "Preview artwork",
        "Toggle platform",
        "Toggle outfit",
        "Toggle mount",
    ];
    if panel.flagged {
        BUTTONS
    } else {
        &BUTTONS[..8]
    }
}

#[cfg(any(test, feature = "test-support"))]
mod capability_tests {
    use super::*;

    #[test]
    fn podium_toggle_controls_follow_capability_selection() {
        let (link, _, outbox) = crate::play::play_channel();
        for flagged in [false, true, false] {
            lock(&outbox.0).properties.house_podium.flagged = flagged;
            let panel = link.house_podium_panel();
            let labels = button_labels(&panel);
            assert_eq!(labels.len(), if flagged { 11 } else { 8 });
            assert_eq!(labels.contains(&"Toggle platform"), flagged);
            assert_eq!(labels.contains(&"Toggle outfit"), flagged);
            assert_eq!(labels.contains(&"Toggle mount"), flagged);
            assert!(labels.contains(&"Preview artwork"));
            use oteryn_client_ui::house_podium_flags::Part;
            for part in [Part::Platform, Part::Outfit, Part::Mount] {
                assert_eq!(link.house_podium_toggle(part), flagged);
            }
        }
    }
}
