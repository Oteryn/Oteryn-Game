use crate::play::PlayLink;
use oteryn_input_actions::NormalizedInputEvent;
impl PlayLink {
    pub fn notices_input(&self, events: &[NormalizedInputEvent]) -> bool {
        if !oteryn_client_ui::tutorial_notices::open_key(events) {
            return false;
        }
        self.notices_set_open(true);
        true
    }
}
