use super::{
    TestResult,
    quest_catalogue_chests_fixtures::{cases, execute},
};

#[test]
fn r4_c03_dark_trails_quest_claim_use_refusal_and_replay() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }

    let claims = [
        "oteryn:reward-claim.quest.u10_50.dark_trails.reward05_gloth_and_belongings",
        "oteryn:reward-claim.quest.u10_50.dark_trails.reward10_gloth_and_belongings",
    ];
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
    execute(selected)
}
