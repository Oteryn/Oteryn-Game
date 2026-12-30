//! One-based answer indices. The verifying row owns the accepted words and their order.
use super::{
    NpcKeywordMode, NpcRule, NpcRuleCatalog, NpcRuleDocument, NpcRuleEffect, NpcRuleError,
    NpcRulePlan,
};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum Answer {
    Draw { verifier: String },
    Check { track: String },
}

impl Answer {
    pub(super) fn valid(&self, rule: &NpcRule, doc: &NpcRuleDocument) -> bool {
        if rule.continue_matching {
            return false;
        }
        match self {
            Self::Check { track } => {
                let words = &rule.keywords;
                rule.keyword_mode == NpcKeywordMode::Exact
                    && (2..=64).contains(&words.len())
                    && words
                        .iter()
                        .all(|word| !word.trim().is_empty() && word == &word.to_ascii_lowercase())
                    && words
                        .iter()
                        .collect::<std::collections::BTreeSet<_>>()
                        .len()
                        == words.len()
                    && doc.tracks.iter().any(|t| {
                        t.key == *track
                            && t.initial == 0
                            && t.min == 0
                            && usize::try_from(t.max) == Ok(words.len())
                    })
            }
            Self::Draw { verifier } => {
                rule.reply.iter().any(|line| line.contains("$answer"))
                    && doc
                        .rules
                        .iter()
                        .any(|r| r.key == *verifier && matches!(r.answer, Some(Self::Check { .. })))
            }
        }
    }
}

impl NpcRuleCatalog {
    /// Use the same command-bound draw in preview and locked reevaluation.
    pub fn resolve_answer(
        &self,
        plan: &mut NpcRulePlan,
        draw: impl FnOnce(u64) -> Option<u64>,
    ) -> Result<(), NpcRuleError> {
        let Some(program) = self
            .programs()
            .iter()
            .find(|p| p.digest == plan.program_digest)
        else {
            return Ok(());
        };
        let rules = &program.document.rules;
        let Some(Answer::Draw { verifier }) = rules
            .iter()
            .find(|r| {
                plan.selected_rule_keys.contains(&r.key)
                    && matches!(r.answer, Some(Answer::Draw { .. }))
            })
            .and_then(|r| r.answer.as_ref())
        else {
            return Ok(());
        };
        let invalid = || NpcRuleError::MissingNativeResolution(verifier.clone());
        let check = rules
            .iter()
            .find(|r| r.key == *verifier)
            .ok_or_else(invalid)?;
        let Some(Answer::Check { track }) = &check.answer else {
            return Err(invalid());
        };
        let index = draw(u64::try_from(check.keywords.len()).map_err(|_| invalid())?)
            .and_then(|v| usize::try_from(v).ok())
            .ok_or_else(invalid)?;
        let word = check.keywords.get(index).ok_or_else(invalid)?;
        let value = i64::try_from(index + 1).map_err(|_| invalid())?;
        if plan.observed_tracks.get(track) != Some(&0)
            || plan.track_changes.iter().any(|c| c.key == *track)
            || plan.track_changes.len() >= super::MAX_NPC_TRACK_CHANGES
            || plan.effects.len() >= super::MAX_NPC_EFFECTS
        {
            return Err(invalid());
        }
        plan.track_changes.push(super::NpcTrackChange {
            key: track.clone(),
            before: 0,
            after: value,
        });
        plan.track_changes.sort_by(|a, b| a.key.cmp(&b.key));
        plan.effects.push(NpcRuleEffect::Set {
            track: track.clone(),
            value,
        });
        for line in &mut plan.reply {
            *line = line.replace("$answer", word);
        }
        Ok(())
    }
}
