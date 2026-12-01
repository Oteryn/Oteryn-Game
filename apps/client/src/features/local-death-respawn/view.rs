use crate::play::PlayView;
use oteryn_client_ui::{cyclopedia_character::ItemSummary, skill_progress::SKILL_LABELS};
use oteryn_session::death_protection::DeathOutcome;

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
                Some(protection) => match self.death.loss_notice() {
                    Some(losses) => format!("{progress}\n{protection}\n{losses}"),
                    None => format!("{progress}\n{protection}"),
                },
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

pub(super) fn loss_notice(outcome: &DeathOutcome, items: &ItemSummary) -> String {
    let mut text = if outcome.items.is_empty() {
        tr!("No items lost").to_string()
    } else {
        tr!("Items lost").to_string()
    };
    for item in &outcome.items {
        let name = items.definition_name(&item.item_type);
        let line = if item.backpack {
            lfmt!("{} × {} (from main backpack)", item.count, name)
        } else {
            lfmt!("{} × {}", item.count, name)
        };
        text.push('\n');
        text.push_str(&line);
    }
    if !outcome.skills.is_empty() {
        text.push('\n');
        text.push_str(tr!("Skills lost"));
    }
    for skill in &outcome.skills {
        let progress = skill.progress_bps_lost.map_or_else(
            || tr!("unknown").to_string(),
            |bps| format!("{:.2}%", f64::from(bps) / 100.0),
        );
        text.push('\n');
        text.push_str(&lfmt!(
            "{} · Levels lost {} · Progress lost {}",
            SKILL_LABELS[usize::from(skill.family)],
            skill.levels_lost,
            progress
        ));
    }
    text
}
