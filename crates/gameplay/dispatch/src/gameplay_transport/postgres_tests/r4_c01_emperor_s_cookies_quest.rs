use super::TestResult;

const CLAIMS: &[(&str, usize)] = &[
    ("oteryn:reward-claim.quest.key.id3800", 1),
    ("oteryn:reward-claim.quest.key.id3802", 1),
    (
        "oteryn:reward-claim.quest.u6_1.emperors_cookies.rewards.cookies",
        1,
    ),
];

#[test]
fn r4_c01_emperor_s_cookies_quest_claims_use_refusal_and_replay() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::r4_c01_the_pits_of_inferno_quest::run_claims(CLAIMS)
}
