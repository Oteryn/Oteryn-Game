//! The dialogue selector checks both the active stage and read-only prerequisites
//! against the same character snapshot. Only strict separation proves exclusion.
use super::RewardCallback;

pub(super) fn mutually_exclusive(left: &RewardCallback, right: &RewardCallback) -> bool {
    left.quest != right.quest
        && left.carried_item.is_none()
        && right.carried_item.is_none()
        && left.world_claim.is_none()
        && right.world_claim.is_none()
        && (excludes(left, right) || excludes(right, left))
}

fn excludes(reader: &RewardCallback, owner: &RewardCallback) -> bool {
    // Only a single stage prerequisite participates. Compound programmes
    // retain the published ownership and precedence checks.
    let [gate] = reader.requires.as_slice() else {
        return false;
    };
    owner.storage.iter().any(|stage| {
        gate.track == stage.track && (gate.maximum < stage.minimum || stage.maximum < gate.minimum)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_foreign_requirement_must_exclude_the_whole_stage() -> Result<(), String> {
        let callbacks = crate::quest::reward_callbacks::load()?;
        let find = |suffix: &str| {
            callbacks
                .iter()
                .find(|row| row.key.ends_with(suffix))
                .cloned()
                .ok_or_else(|| suffix.to_owned())
        };
        let mut reader = find("/l2-alliance-start")?;
        let mut owner = find("/l2-alliance-report-rebel")?;
        owner.requires.clear();
        owner.quest = "oteryn:quest.fixture".into();
        reader.requires[0].track.clone_from(&owner.storage[0].track);
        reader.requires[0].minimum = owner.storage[0].maximum + 1;
        assert!(mutually_exclusive(&reader, &owner));
        assert!(mutually_exclusive(&owner, &reader));
        reader.requires[0].minimum -= 1;
        assert!(!mutually_exclusive(&reader, &owner));
        Ok(())
    }
}
