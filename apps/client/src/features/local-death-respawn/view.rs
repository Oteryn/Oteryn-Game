use super::protocol::ReplyFailure;
use crate::play::PlayView;
use oteryn_client_ui::{
    cyclopedia_character::ItemSummary, localization, skill_progress::SKILL_LABELS,
};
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
        let protection_refusal = self
            .death
            .protection_refused
            .then(|| localization::tr("The server refused the death protection query."));
        let mut notice = if self.death.awaiting_acknowledgement() {
            let legacy = self.death.legacy_protection_selected();
            let progress = if self.death.respawned() && self.death.waiting_for_details() {
                tr!("Waiting for the server")
            } else if self.death.respawned() {
                tr!("You have returned to your temple. Press Enter to acknowledge and continue.")
            } else if legacy {
                tr!("Waiting for the server to return you to your temple.")
            } else {
                tr!("You are dead. Waiting for automatic respawn at your temple.")
            };
            let protection = protection_refusal.map(str::to_owned).or_else(|| {
                self.death
                    .current_protection()
                    .map(|receipt| self.death.receipt_notice(receipt))
            });
            if legacy {
                let protection = protection
                    .unwrap_or_else(|| tr!("Protection details are unavailable for this death.").into());
                Some(lfmt!(
                    "You are dead.\n{}\n{}\nExact experience, skill and item losses are unavailable.",
                    progress,
                    protection
                ))
            } else {
                Some(match protection {
                    Some(protection) => match self.death.loss_notice() {
                        Some(losses) => format!("{progress}\n{protection}\n{losses}"),
                        None => format!("{progress}\n{protection}"),
                    },
                    None => progress.into(),
                })
            }
        } else if let Some(refusal) = protection_refusal {
            Some(refusal.into())
        } else {
            self.death
                .protection
                .as_ref()
                .map(|receipt| self.death.receipt_notice(receipt))
        };
        let occurrence_feedback = self.death.occurrence_failure.map(|failure| match failure {
            ReplyFailure::Refused => {
                localization::tr("The server refused the death occurrence query.")
            }
            ReplyFailure::Invalid => {
                localization::tr("The server sent an invalid death occurrence reply.")
            }
            ReplyFailure::Expired => localization::tr("The death occurrence reply has expired."),
        });
        let report_feedback = self.death.report_failure.map(|failure| match failure {
            ReplyFailure::Refused => {
                localization::tr("The server refused the death report query.")
            }
            ReplyFailure::Invalid => {
                localization::tr("The server sent an invalid death report reply.")
            }
            ReplyFailure::Expired => localization::tr("The death report reply has expired."),
        });
        for feedback in [report_feedback, occurrence_feedback].into_iter().flatten() {
            if let Some(notice) = &mut notice {
                notice.push('\n');
                notice.push_str(feedback);
            } else {
                notice = Some(feedback.into());
            }
        }
        notice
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
            lfmt!("{} × {} (equipped backpack)", item.count, name)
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
            localization::tr(SKILL_LABELS[usize::from(skill.family)]),
            skill.levels_lost,
            progress
        ));
    }
    text
}

#[cfg(test)]
mod tests {
    #[test]
    fn death_outcome_localizes_all_skill_families() {
        use oteryn_client_ui::localization::{Language, with_language};
        use oteryn_session::death_protection::{DeathOutcome, DeathSkillLoss};

        let outcome = DeathOutcome {
            skills: (0..8)
                .map(|family| DeathSkillLoss {
                    family,
                    levels_lost: 1,
                    progress_bps_lost: Some(100),
                })
                .collect(),
            ..Default::default()
        };
        let notice = with_language(Language::De, || {
            super::loss_notice(&outcome, &Default::default())
        });
        let labels: Vec<_> = notice
            .lines()
            .filter_map(|line| line.split_once(" · "))
            .map(|(label, _)| label)
            .collect();
        assert_eq!(
            labels,
            [
                "Magie",
                "Faust",
                "Keule",
                "Schwert",
                "Axt",
                "Distanz",
                "Schildabwehr",
                "Angeln"
            ]
        );
    }
}
