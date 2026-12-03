use super::{
    TestResult,
    quest_catalogue_chests_fixtures::{cases, execute_with_regions},
};

#[test]
fn r4_c03_medusa_shield_quest_claim_use_refusal_and_replay() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }

    let claims = ["oteryn:reward-claim.quest.u7_3.the_medusa_quest"];
    let selected: Vec<_> = cases()?
        .into_iter()
        .filter(|case| claims.contains(&case.claim.as_str()))
        .collect();
    for claim in claims {
        assert_eq!(
            selected
                .iter()
                .filter(|case| case.claim == claim && case.servable)
                .count(),
            1,
            "expected one native placement for {claim}"
        );
    }
    assert_eq!(selected.len(), claims.len());
    execute_with_regions(selected, true)
}
