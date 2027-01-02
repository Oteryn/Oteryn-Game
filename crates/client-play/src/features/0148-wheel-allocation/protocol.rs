use crate::play::{Outbox, mailbox::lock};
use oteryn_client_runtime::wheel_allocation::WheelResponse;

impl Outbox {
    pub(in crate::play) fn wheel_initialize(
        &self,
        selected: bool,
        atelier_v2: bool,
        reshape_choice: bool,
    ) {
        let mut m = lock(&self.0);
        m.wheel.selected = selected;
        m.wheel.atelier_v2 = selected && atelier_v2;
        m.wheel.reshape_choice_selected = m.wheel.atelier_v2 && reshape_choice;
        if !m.wheel.reshape_choice_selected {
            m.wheel.reshape_offer = None;
            m.wheel.reshape_offer_grades = None;
        }
    }

    pub(in crate::play) fn wheel_result(&self, response: &WheelResponse) {
        let mut m = lock(&self.0);
        if oteryn_client_ui::wheel_allocation::apply_result(&mut m.wheel, response) {
            m.wheel.diagram.reset_requested = false;
        }
    }
}

#[cfg(all(any(test, feature = "test-support"), bevy_shell))]
impl Outbox {
    pub fn bevy_wheel_result(&self, response: &WheelResponse) {
        self.wheel_result(response);
    }
}
