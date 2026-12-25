use super::{TestResult, fixture::debug};
use oteryn_gameplay_quests::quest::{loader::load_embedded_quest_state, reward_callbacks};
use std::collections::BTreeMap;

#[test]
fn q171_final_makeshift_addon_completes_the_apprenticeship() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    let loaded = load_embedded_quest_state("content-1").map_err(debug)?;
    let catalogue = loaded.catalogue();
    let transition = catalogue
        .transition(reward_callbacks::MAKESHIFT_FINAL_USE)
        .ok_or("final addon transition")?;
    let changes = catalogue
        .evaluate(
            transition,
            &BTreeMap::from([(reward_callbacks::MAKESHIFT_QUALIFICATION.into(), 2)]),
            0,
        )
        .map_err(debug)?;
    assert!(catalogue.completes_after(transition, &changes));
    assert_eq!((changes[0].before, changes[0].after), (2, 3));
    super::qengine_rewards_fixtures::scenario_on_large_stack("qengine-rewards-l11-makeshift-story")
}
