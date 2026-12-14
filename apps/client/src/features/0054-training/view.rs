use oteryn_client_ui::training::{self, Intent, Panel};
use oteryn_session::property_services::loop_training::OfflineTrainingSkill;

use crate::play::{PlayLink, mailbox::lock};
impl PlayLink {
    pub fn training_panel(&self) -> oteryn_client_ui::training::Panel {
        lock(&self.mailbox).properties.training.clone()
    }
}

pub(in crate::play) fn form(link: &PlayLink) -> crate::play::feature_0115_mail::view::form::Form {
    use crate::play::feature_0115_mail::view::form::Form;
    Form {
        title: "Training",
        labels: &[
            "Offline statue handle",
            "Exercise weapon handle",
            "Exercise dummy handle",
        ],
        buttons: {
            let mailbox = lock(&link.mailbox);
            let panel = &mailbox.properties.training;
            training_buttons(panel)
        },
        snapshot: |mailbox| {
            let panel = &mailbox.properties.training;
            (
                panel.open,
                panel.pending,
                panel.fields.to_vec(),
                oteryn_client_ui::training::panel_text(panel),
            )
        },
        set_open: |mailbox, value| mailbox.properties.training.open = value,
        submit: |mailbox, commands, action, values| {
            let panel = &mut mailbox.properties.training;
            if panel.pending {
                return;
            }
            for (index, value) in values.into_iter().enumerate() {
                super::input::edit(panel, index, value);
            }
            // With Stop hidden, the optional offline choices start one slot sooner.
            let action = action + usize::from(!can_stop(panel) && action >= 3);
            let intent = match action {
                0 => Intent::Offline,
                1 => Intent::Start,
                2 => Intent::Status,
                3 => Intent::Stop,
                4 => Intent::CompareSkills,
                5..=10 => Intent::ChooseSkill(OfflineTrainingSkill::ALL[action - 5]),
                _ => return,
            };
            super::input::submit(mailbox, commands, intent);
        },
    }
}

fn can_stop(panel: &Panel) -> bool {
    panel.charges != Some(0)
}

fn training_buttons(panel: &Panel) -> &'static [&'static str] {
    match (
        can_stop(panel),
        panel.choice_selected,
        panel.skills.is_some(),
    ) {
        (true, false, _) => &["Offline", "Start", "Status", "Stop"],
        (true, true, ready) => training::choice_buttons(ready),
        (false, false, _) => &["Offline", "Start", "Status"],
        (false, true, false) => &["Offline", "Start", "Status", "Compare skills"],
        (false, true, true) => &[
            "Offline",
            "Start",
            "Status",
            "Compare skills",
            "Train Magic",
            "Train Fist",
            "Train Club",
            "Train Sword",
            "Train Axe",
            "Train Distance",
        ],
    }
}
