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
            let legacy = self.death.legacy_protection_selected();
            let progress = if self.death.respawned() {
                tr!("You have returned to your temple. Press Enter to acknowledge and continue.")
            } else if legacy {
                tr!("Waiting for the server to return you to your temple.")
            } else {
                tr!("You are dead. Waiting for automatic respawn at your temple.")
            };
            let protection = self
                .death
                .current_protection()
                .map(|receipt| self.death.receipt_notice(receipt));
            if legacy {
                let protection = protection
                    .unwrap_or_else(|| tr!("Protection details are unavailable for this death.").into());
                return Some(lfmt!(
                    "You are dead.\n{}\n{}\nExact experience, skill and item losses are unavailable.",
                    progress,
                    protection
                ));
            }
            Some(match protection {
                Some(protection) => format!("{progress}\n{protection}"),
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
