//! A source-owned selector for the current Character's name, never an authored literal name.
use super::*;

pub(super) fn is_false(value: &bool) -> bool {
    !*value
}

pub(super) fn matches(
    message: &str,
    player_name: Option<&str>,
    mode: NpcKeywordMode,
) -> Result<bool, NpcRuleError> {
    match player_name.filter(|name| !name.is_empty()) {
        Some(name) => keyword::matches(message, name, mode),
        None => Ok(false),
    }
}

impl NpcRuleCatalog {
    /// A phase-specific name answer takes precedence over greeting heuristics.
    /// For example, a current name containing the word "Hi" is still an answer.
    pub fn matches_player_name_message(
        &self,
        npc: &str,
        message: &str,
        topic: i32,
        player_name: Option<&str>,
    ) -> Result<bool, NpcRuleError> {
        for rule in self
            .programs
            .iter()
            .flat_map(|p| &p.document.rules)
            .filter(|rule| {
                rule.npc == npc
                    && rule.trigger == NpcRuleTrigger::Say
                    && rule.match_player_name
                    && rule
                        .topics
                        .as_ref()
                        .is_some_and(|topics| topics.contains(&topic))
            })
        {
            let mut excluded = false;
            for word in &rule.exclude_keywords {
                excluded |= keyword::matches(message, word, NpcKeywordMode::MsgContains)?;
            }
            if !excluded && matches(message, player_name, rule.keyword_mode)? {
                return Ok(true);
            }
        }
        Ok(false)
    }
}
#[cfg(test)]
#[path = "player_name_tests.rs"]
mod tests;
