use crate::play::{PlayLink, PlayView};

impl PlayView {
    /// Cancel buffered world input and enter the shared logout gate at activation.
    pub fn logout(&mut self, link: &PlayLink) {
        self.inputs.clear();
        self.steps.wanted = None;
        self.steps.long_walk = None;
        self.cancel_touch_controls();
        link.request_logout();
    }
}
