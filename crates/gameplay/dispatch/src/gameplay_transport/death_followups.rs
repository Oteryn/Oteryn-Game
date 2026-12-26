//! What some creatures leave behind when they die: a line, and creatures that stand up on their
//! tile. Crystal `data/scripts/creaturescripts/monster/` `horse_death.lua`,
//! `white_deer_death.lua` and `white_deer_scouts.lua`.
use crate::content::{ProjectV2SpeechMode, ProjectV2Voice};
use crate::foundation::{ChannelRuntimeV1, ExactActorRef, MovementLocalPosition};
use oteryn_simulation_determinism::{
    DecisionOccurrenceId, GameplayDecisionRoot, deterministic_decision_u64,
};

/// What the players around the place of a death still have to see and hear.
#[derive(Debug)]
pub(super) struct DeathFollowup {
    pub(super) dead: ExactActorRef,
    pub(super) name: String,
    pub(super) at: MovementLocalPosition,
    pub(super) line: ProjectV2Voice,
    pub(super) born: Vec<ExactActorRef>,
}

type Outcome = (&'static str, &'static [&'static str]);

/// The line and the new creatures of a death, from a roll of 1 to 100.
fn outcome(creature: &str, name: &str, roll: u64) -> Option<Outcome> {
    match creature {
        "oteryn:creature.white_deer" if roll <= 30 => Some((
            "The white deer summons all his strength and turns to fight!",
            &["oteryn:creature.enraged_white_deer"],
        )),
        "oteryn:creature.white_deer" => Some((
            "The white deer desperately tries to escape!",
            &["oteryn:creature.desperate_white_deer"],
        )),
        "oteryn:creature.enraged_white_deer" if roll <= 10 => Some((
            "The elves came too late to save the deer, however they might avenge it.",
            &["oteryn:creature.elf_scout", "oteryn:creature.elf_scout"],
        )),
        // The donor compares names; several horses share these two.
        _ if matches!(name, "Horse" | "Wild Horse") => {
            Some(("With its last strength the horse runs to safety.", &[]))
        }
        _ => None,
    }
}

/// Puts what follows the first recorded death of the wild `dead` into the Channel.
pub(super) fn after_death(
    runtime: &mut ChannelRuntimeV1,
    dead: ExactActorRef,
    creature: &str,
) -> Option<DeathFollowup> {
    // Almost every death ends here, without a copy of the creature.
    let policy = runtime.companion_policy(creature).ok()?;
    outcome(creature, &policy.display_name, 1)?;
    let name = policy.display_name.clone();
    let draw = deterministic_decision_u64(
        &GameplayDecisionRoot::from_bytes(runtime.content_pin().server_artifact_digest()),
        DecisionOccurrenceId::from_bytes(dead.placement_identity()),
        "creature.death.followup",
        0,
    )
    .ok()?;
    let (line, creatures) = outcome(creature, &name, draw % 100 + 1)?;
    let at = runtime.read_actor_position(dead).ok()?.position();
    let born = creatures
        .iter()
        .filter_map(|creature| {
            runtime
                .admit_native_creature_in_place_of(dead, creature)
                .ok()
        })
        .collect::<Vec<_>>();
    // Crystal says the line of a white deer only when the next one is there.
    if born.is_empty() && creature == "oteryn:creature.white_deer" {
        return None;
    }
    Some(DeathFollowup {
        dead,
        name,
        at,
        line: ProjectV2Voice {
            text: line.to_owned(),
            mode: ProjectV2SpeechMode::Say,
        },
        born,
    })
}

#[cfg(test)]
mod tests {
    use super::outcome;

    #[test]
    fn a_white_deer_is_followed_by_an_enraged_or_a_desperate_one() {
        let next = |roll| {
            outcome("oteryn:creature.white_deer", "White Deer", roll).map(|(_, born)| born[0])
        };
        assert_eq!(next(1), Some("oteryn:creature.enraged_white_deer"));
        assert_eq!(next(30), Some("oteryn:creature.enraged_white_deer"));
        assert_eq!(next(31), Some("oteryn:creature.desperate_white_deer"));
        assert_eq!(next(100), Some("oteryn:creature.desperate_white_deer"));
        let elves = |roll| {
            outcome(
                "oteryn:creature.enraged_white_deer",
                "Enraged White Deer",
                roll,
            )
            .map_or(0, |(_, born)| born.len())
        };
        assert_eq!((elves(10), elves(11)), (2, 0));
        assert!(
            outcome(
                "oteryn:creature.desperate_white_deer",
                "Desperate White Deer",
                1
            )
            .is_none()
        );
    }

    #[test]
    fn a_horse_says_its_last_words_and_a_rat_none() {
        for name in ["Horse", "Wild Horse"] {
            let (line, born) = outcome("oteryn:creature.brown_horse", name, 50).unwrap_or_default();
            assert!(line.contains("the horse runs to safety") && born.is_empty());
        }
        assert!(outcome("oteryn:creature.rat", "Rat", 1).is_none());
    }
}
