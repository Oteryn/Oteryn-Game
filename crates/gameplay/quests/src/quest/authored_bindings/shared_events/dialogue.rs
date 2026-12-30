//! The dialogue selector checks both the active stage and read-only prerequisites
//! against the same character snapshot. Only strict separation proves exclusion.
use super::RewardCallback;

pub(super) fn mutually_exclusive(left: &RewardCallback, right: &RewardCallback) -> bool {
    left.carried_item.is_none()
        && right.carried_item.is_none()
        && left.world_claim.is_none()
        && right.world_claim.is_none()
        && if left.quest == right.quest {
            one_quest_excludes(left, right)
        } else {
            excludes(left, right) || excludes(right, left)
        }
}

/// One Quest reads its stages and prerequisites in one snapshot, and all of them must hold.
/// A stage against a stage proves nothing here: only rows of one record are excused by that.
fn one_quest_excludes(left: &RewardCallback, right: &RewardCallback) -> bool {
    let gates = |row: &RewardCallback| -> Vec<(bool, String, i64, i64)> {
        let stages = row
            .storage
            .iter()
            .filter(|s| !s.at_least)
            .map(|s| (false, s.track.clone(), s.minimum, s.maximum));
        let reads = row
            .requires
            .iter()
            .map(|r| (true, r.track.clone(), r.minimum, r.maximum));
        stages.chain(reads).collect()
    };
    let right = gates(right);
    gates(left).iter().any(|(read, track, minimum, maximum)| {
        right.iter().any(|(other_read, other, low, high)| {
            (*read || *other_read) && track == other && (maximum < low || high < minimum)
        })
    })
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

    #[test]
    fn one_quest_reads_a_prerequisite_beside_a_stage() -> Result<(), String> {
        let bindings = crate::quest::reward_callbacks::load()?;
        let shared = bindings
            .iter()
            .find(|row| row.key.ends_with("/angus/butterfly-purple-report"))
            .ok_or("shared report")?;
        let mut bound = shared.clone();
        bound.requires.clear();
        assert!(!mutually_exclusive(shared, &bound));
        let gate = &shared.requires[0];
        bound.storage[0].track.clone_from(&gate.track);
        bound.storage[0].minimum = gate.maximum + 1;
        bound.storage[0].maximum = gate.maximum + 1;
        bound.storage[0].at_least = false;
        assert!(mutually_exclusive(shared, &bound));
        assert!(mutually_exclusive(&bound, shared));
        bound.storage[0].minimum = gate.maximum;
        assert!(!mutually_exclusive(shared, &bound));
        Ok(())
    }
}
