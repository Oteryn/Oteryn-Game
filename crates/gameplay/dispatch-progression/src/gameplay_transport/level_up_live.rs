//! LEVELUP-LIVE-1: install a committed level increase into the live actor.
//!
//! The kill settlement marks each Character whose XP award crossed a level boundary. The
//! actor's own vitals cadence then reads the committed cast facts, raises the live maxima and
//! base speed and fills health and mana (Crystal `Player::addExperience`). Without it the actor keeps
//! the admission maxima until it is admitted again.

use crate::domain::CharacterId;
use crate::durability::character_progression::ExperienceCommitOutcome;
use crate::spell::Vocation;
use crate::spell::cast::CharacterCastFacts;

/// The Character of an award that crossed a level boundary, replayed awards included.
pub fn leveled_character(outcome: &ExperienceCommitOutcome) -> Option<CharacterId> {
    let (ExperienceCommitOutcome::Committed(award)
    | ExperienceCommitOutcome::AlreadyCommitted(award)) = outcome;
    (award.level_after > award.level_before).then_some(award.character_id)
}

/// Crystal data-global/scripts/creaturescripts/others/rookgaard_advance.lua: said at level 8 to
/// a player that has no vocation yet.
pub fn island_advice(facts: &CharacterCastFacts) -> Option<&'static str> {
    (facts.level == 8 && facts.vocation == Vocation::None).then_some(
        "Congratulations! You are ready to leave this island and choose a vocation now. \
         Go see the Oracle over the academy in Rookgaard before you advance to level 10!",
    )
}
