//! Test hook that moves the clock of the analysers on a live `PlayLink`.

impl crate::play::PlayLink {
    pub(crate) fn set_analyser_start_for_test(&self, start: std::time::Instant) {
        crate::play::mailbox::lock(&self.mailbox).analyser.clock = start.into();
    }
}
