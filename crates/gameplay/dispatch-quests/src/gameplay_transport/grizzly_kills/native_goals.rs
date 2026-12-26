//! Personal native goals share the retained lethal queue and exact principal fence.

use crate::durability::character_progression::CharacterProgressionError;
use crate::foundation::GameSessionId;
use oteryn_gameplay_dispatch_core::gameplay_transport::kill_reward::PendingKillSettlement;

pub fn requests(
    entry: &PendingKillSettlement,
) -> Result<
    Vec<(
        &str,
        &crate::durability::quest_state::kill_objectives::NativeObjectiveDeath,
    )>,
    CharacterProgressionError,
> {
    let Some(recipient) = entry.grizzly.as_ref().and_then(|f| f.native_goals.as_ref()) else {
        return Ok(Vec::new());
    };
    let principal = entry.facts.principal;
    if principal.actor != recipient.actor
        || principal.session != recipient.session
        || principal.character.as_bytes() != &recipient.character
        || principal.lease_generation != recipient.lease_generation
    {
        return Err(CharacterProgressionError::AuthorityRejected);
    }
    Ok(recipient
        .goals
        .iter()
        .map(|goal| (goal.as_str(), &recipient.source))
        .collect())
}

pub fn session(entry: &PendingKillSettlement) -> Option<GameSessionId> {
    entry
        .grizzly
        .as_ref()?
        .native_goals
        .as_ref()
        .map(|r| r.session)
}
