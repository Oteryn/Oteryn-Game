use super::*;
use crate::quest::{loader, reward_callbacks};

#[test]
fn guardian_reward_needs_all_orbs_and_cannot_be_claimed_twice() -> Result<(), String> {
    let state = loader::load_embedded_quest_state("content-1").map_err(|e| format!("{e:?}"))?;
    let catalogue = state.catalogue();
    let reward = reward_callbacks::resolved_callbacks(catalogue)?
        .iter()
        .find(|r| r.quest == QUEST)
        .ok_or("missing Guardian reward")?;
    assert_eq!(
        reward.achievement.as_deref(),
        Some("oteryn:achievement/snake_charmer")
    );
    assert_eq!(reward.give.as_ref().ok_or("reward")?.additional.len(), 3);
    assert!(
        !reward_callbacks::offered_rows(catalogue)?
            .iter()
            .any(|r| r.key == reward.key)
    );
    let transition = catalogue
        .transition(&reward.key)
        .ok_or("reward transition")?;
    let mut stored = std::collections::BTreeMap::new();
    for orb in callbacks() {
        assert!(catalogue.evaluate(transition, &stored, 0).is_err());
        if orb.key.ends_with("-darkness") {
            assert_eq!(orb.achievements, ["oteryn:achievement/mind_the_step"]);
        }
        let changes = catalogue
            .evaluate(catalogue.transition(&orb.key).ok_or("orb")?, &stored, 0)
            .map_err(|e| format!("{e:?}"))?;
        stored.insert(changes[0].track.clone(), changes[0].after);
    }
    let changes = catalogue
        .evaluate(transition, &stored, 0)
        .map_err(|e| format!("{e:?}"))?;
    assert!(completed(&changes));
    stored.insert(PERSONAL_COMPLETION.into(), CHARGED);
    assert!(catalogue.evaluate(transition, &stored, 0).is_err());
    // A later awake event can still consume fresh energies for world credit.
    let repeat = catalogue.transition(COMPLETE).ok_or("repeat report")?;
    crate::quest::admission_binding::validate(repeat, false)?;
    let mut renamed = repeat.clone();
    renamed.key.push_str("-alias");
    assert!(crate::quest::admission_binding::validate(&renamed, false).is_err());
    let mut stripped = repeat.clone();
    stripped.effects.pop();
    assert!(crate::quest::admission_binding::validate(&stripped, false).is_err());
    let credit = catalogue
        .evaluate(repeat, &stored, 0)
        .map_err(|e| format!("{e:?}"))?;
    assert!(completed(&credit));
    assert!(
        !reward_callbacks::resolved_callbacks(catalogue)?
            .iter()
            .any(|row| row.key == COMPLETE)
    );
    Ok(())
}
