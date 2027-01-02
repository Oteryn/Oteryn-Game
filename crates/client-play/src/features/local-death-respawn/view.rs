use super::protocol::{ObservedDeath, ReplyFailure};
use crate::play::PlayView;
use oteryn_client_ui::{
    cyclopedia_character::ItemSummary, localization, skill_progress::SKILL_LABELS,
};
use oteryn_session::death_protection::DeathOutcome;

impl PlayView {
    /// The words of the reference death window (playerdeath.lua, `deathTexts.regular`). The other
    /// two texts name a reduced penalty, which the server does not send.
    #[cfg(bevy_shell)]
    pub fn death_window_text(&self) -> Option<&'static str> {
        (self.death.awaiting_acknowledgement() && !self.death.accepted()).then_some(tr!(
            "Alas! Brave adventurer, you have met a sad fate.\nBut do not despair, for the gods will bring you back\ninto this world in exchange for a small sacrifice\n\nSimply click on Ok to resume your journeys!"
        ))
    }

    /// Server-confirmed death notice for shared native frontends.
    pub fn death_modal_notice(&self) -> Option<String> {
        self.death
            .awaiting_acknowledgement()
            .then(|| self.death_notice())
            .flatten()
    }

    pub(in crate::play) fn death_notice(&self) -> Option<String> {
        let mut lines = self.death_details();
        lines.extend(self.death_feedback().map(str::to_owned));
        (!lines.is_empty()).then(|| lines.join("\n"))
    }

    /// The production HUD keeps the report and query feedback available after Continue. A death
    /// of an earlier session stays with the history windows.
    #[cfg(bevy_shell)]
    pub fn death_hud_notice(&self) -> Option<(String, String)> {
        if self.death.awaiting_acknowledgement() || self.death_sequence() == 0 {
            return None;
        }
        let report = self.death_details().join("\n");
        let feedback = self.death_feedback().collect::<Vec<_>>().join("\n");
        (!report.is_empty() || !feedback.is_empty()).then_some((report, feedback))
    }

    fn death_details(&self) -> Vec<String> {
        let receipt = self.death.current_protection();
        let protection = receipt.map(|receipt| self.death.receipt_notice(receipt));
        let drome = matches!(self.death.observed, ObservedDeath::Tibiadrome);
        let legacy = self.death.legacy_protection_selected() && !drome;
        let mut lines = Vec::new();
        if drome {
            lines.push(tr!("You were defeated in the Tibiadrome.").into());
        }
        if self.death.awaiting_acknowledgement() {
            let progress = if self.death.respawned() && self.death.waiting_for_details() {
                tr!("Waiting for the server")
            } else if self.death.respawned() {
                tr!("You have respawned. Press Enter to acknowledge and continue.")
            } else if drome || legacy {
                tr!("Waiting for the server")
            } else {
                tr!("You are dead. Waiting for the server to respawn you.")
            };
            if legacy {
                let protection = protection.unwrap_or_else(|| {
                    tr!("Protection details are unavailable for this death.").into()
                });
                lines.push(lfmt!(
                    "You are dead.\n{}\n{}\nExact experience, skill and item losses are unavailable.",
                    progress,
                    protection
                ));
            } else {
                lines.push(progress.into());
                lines.extend(protection);
            }
        } else {
            lines.extend(protection);
        }
        if receipt.is_some()
            && let Some((blessed, reduction)) = self.death.mitigation
        {
            let pl = localization::current() == localization::Language::Pl;
            lines.push(
                match (pl, blessed) {
                    (true, true) => "Postać miała błogosławieństwa w chwili śmierci.",
                    (true, false) => "Brak błogosławieństw w chwili śmierci.",
                    (false, true) => "Blessings held at death.",
                    (false, false) => "No blessings held at death.",
                }
                .into(),
            );
            if let Some(percent) = reduction {
                lines.push(if pl {
                    format!("Redukcja strat za nierówną walkę: {percent}%")
                } else {
                    format!("Unfair fight reduction: {percent}%")
                });
            }
        }
        if receipt.is_some()
            && let Some((outcome, items)) = self.death.losses.as_deref()
        {
            lines.push(loss_notice(outcome, items));
        }
        lines
    }

    fn death_feedback(&self) -> impl Iterator<Item = &'static str> {
        let occurrence_feedback = self.death.occurrence_failure.map(|failure| match failure {
            ReplyFailure::Refused => tr!("The server refused the death occurrence query."),
            ReplyFailure::Invalid => tr!("The server sent an invalid death occurrence reply."),
            ReplyFailure::Expired => tr!("The death occurrence reply has expired."),
            ReplyFailure::Unanswered => {
                tr!("The server did not answer the death occurrence query.")
            }
        });
        let report_feedback = self.death.report_failure.map(|failure| match failure {
            ReplyFailure::Refused => tr!("The server refused the death report query."),
            ReplyFailure::Invalid => tr!("The server sent an invalid death report reply."),
            ReplyFailure::Expired => tr!("The death report reply has expired."),
            ReplyFailure::Unanswered => tr!("The server did not answer the death report query."),
        });
        let protection_feedback = self
            .death
            .protection_refused
            .then(|| tr!("The server refused the death protection query."));
        [
            report_feedback.or_else(|| {
                self.death
                    .report_unavailable
                    .then(|| tr!("No death report is available."))
            }),
            occurrence_feedback.or_else(|| {
                self.death
                    .occurrence_unavailable
                    .then(|| tr!("No death occurrence is available."))
            }),
            protection_feedback,
        ]
        .into_iter()
        .flatten()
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

#[cfg(any(test, feature = "test-support"))]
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
