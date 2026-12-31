//! A dialogue may finish a collection on whichever hand-in reaches the target.
//! Both dispatch and the fenced writer test the same inclusive counter bounds.
use crate::quest::reward_callbacks::{RewardCallback, StateCondition};

pub(super) fn counts(left: &RewardCallback, right: &RewardCallback) -> bool {
    left.state_ops.iter().any(|a| {
        let StateCondition::Between { minimum, maximum } = a.from else {
            return false;
        };
        right.state_ops.iter().any(|b| {
            a.track == b.track
                && matches!(b.from, StateCondition::Between { minimum: lo, maximum: hi }
                    if hi < minimum || maximum < lo)
        })
    })
}
