use super::*;
use crate::quest::reward_callbacks::{StateCondition, StateMutation, StateOperation};

#[test]
fn count_ranges_separate_dialogue_only_when_they_do_not_overlap() -> Result<(), String> {
    let mut bindings = fixture()?;
    talk(&mut bindings, TWIN, 0)?;
    let track = bindings.quests[0].tracks[1].key.clone();
    let mut rows = Arc::unwrap_or_clone(compose(&bindings)?);
    let condition = |minimum, maximum| StateOperation {
        track: track.clone(),
        from: StateCondition::Between { minimum, maximum },
        effect: StateMutation::Add { value: 1 },
    };
    rows.rewards
        .retain(|row| matches!(row.key.as_str(), START | TWIN));
    assert_eq!(rows.rewards.len(), 2);
    rows.rewards[0].state_ops.push(condition(0, 1));
    rows.rewards[1].state_ops.push(condition(1, 2));
    assert!(check(&rows, "").is_err());
    rows.rewards[1].state_ops[0] = condition(2, 2);
    check(&rows, "")
}
