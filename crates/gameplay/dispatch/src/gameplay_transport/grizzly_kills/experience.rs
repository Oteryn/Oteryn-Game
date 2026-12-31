//! Use the ordinary shared-XP calculation. Freeze its decision before any
//! quest write, including a refusal, so a retry cannot choose a second winner.
use super::{ComposedFreshAdmission, DurabilityError, PendingKillSettlement};
use oteryn_gameplay_quests::quest::source_deaths;

pub(super) async fn freeze(
    admission: &ComposedFreshAdmission<'_, '_, '_>,
    entry: &PendingKillSettlement,
) -> Result<(), DurabilityError> {
    let Some(frozen) = &entry.grizzly else {
        return Ok(());
    };
    if frozen.highest_experience.get().is_some()
        || !frozen.native.iter().any(|candidate| {
            source_deaths::rule(&candidate.death.transition)
                .is_some_and(|rule| rule.highest_experience_only)
        })
    {
        return Ok(());
    }
    let permit = admission.spell_lane_permit().await?;
    let plan = admission
        .social()
        .discover_party_xp_plan(&permit, entry)
        .await
        .map_err(super::super::kill_reward::progression_failure)?;
    let winner = plan.ok().and_then(|plan| {
        highest(
            *entry.facts.principal.character.as_bytes(),
            plan.members
                .iter()
                .map(|member| (*member.character.as_bytes(), member.share)),
        )
    });
    let _ = frozen.highest_experience.set(winner);
    Ok(())
}

fn highest(principal: [u8; 16], shares: impl Iterator<Item = ([u8; 16], i64)>) -> Option<[u8; 16]> {
    // Equal shared awards retain the lethal owner's principal when possible.
    shares
        .filter(|(_, xp)| *xp > 0)
        .max_by_key(|(id, xp)| (*xp, *id == principal, *id))
        .map(|(id, _)| id)
}

#[cfg(test)]
#[test]
fn xp_share_beats_damage_and_ties_credit_one_player() {
    let a = [1; 16];
    let b = [2; 16];
    for shares in [[(a, 25), (b, 50)], [(b, 50), (a, 25)]] {
        assert_eq!(highest(a, shares.into_iter()), Some(b));
    }
    assert_eq!(highest(a, [(a, 40), (b, 40)].into_iter()), Some(a));
    assert_eq!(highest(a, [(a, 0), (b, 0)].into_iter()), None);
}
