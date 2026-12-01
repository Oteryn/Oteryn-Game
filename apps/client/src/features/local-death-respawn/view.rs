use crate::play::PlayView;

impl PlayView {
    /// Server-confirmed death notice for shared native frontends.
    pub fn death_modal_notice(&self) -> Option<String> {
        self.death
            .awaiting_acknowledgement()
            .then(|| self.death_notice())
            .flatten()
    }

    pub(in crate::play) fn death_notice(&self) -> Option<String> {
        if self.death.awaiting_acknowledgement() {
            let progress = if self.death.respawned() {
                tr!("You have returned to your temple. Press Enter to acknowledge and continue.")
            } else {
                tr!("You are dead. Waiting for automatic respawn at your temple.")
            };
            Some(match self.death.current_protection() {
                Some(receipt) => format!("{progress}\n{}", self.death.receipt_notice(receipt)),
                None => progress.into(),
            })
        } else {
            self.death
                .protection
                .as_ref()
                .map(|receipt| self.death.receipt_notice(receipt))
        }
    }
}
