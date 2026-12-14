use super::{
    TestResult,
    quest_catalogue_chests_fixtures::{cases, execute_committed},
};

#[test]
fn wrath_of_the_emperor_equipment_chests_mint_once_from_pinned_world() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }

    let equipment = cases()?
        .into_iter()
        .filter(|chest| {
            chest.claim == "oteryn:reward-claim.quest.u8_6.wrath_of_the_emperor.chest_items"
                && chest.servable
        })
        .collect::<Vec<_>>();
    assert_eq!(equipment.len(), 4, "Global lists four equipment choices");
    execute_committed(equipment)
}
