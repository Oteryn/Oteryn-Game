use oteryn_client_runtime::tutorial_vocation as wire;
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct VocationPanel {
    pub selected: bool,
    pub pending: bool,
    pub submitting: bool,
    pub background_poll_refused: bool,
    pub background_poll_retried: bool,
    pub observation: Option<wire::Observation>,
    pub feedback: Option<&'static str>,
}

impl VocationPanel {
    pub fn needs_background_poll(&self) -> bool {
        self.observation.is_none()
            && (!self.background_poll_refused || !self.background_poll_retried)
    }
}
