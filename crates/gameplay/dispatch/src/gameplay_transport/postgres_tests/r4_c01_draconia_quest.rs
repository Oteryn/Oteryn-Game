use super::TestResult;

const CLAIMS: &[(&str, usize)] = &[
    ("oteryn:reward-claim.kv.draconia1", 1),
    ("oteryn:reward-claim.kv.draconia2", 1),
    ("oteryn:reward-claim.quest.key.id3002", 1),
    ("oteryn:reward-claim.quest.key.id3008", 1),
];

#[test]
fn r4_c01_draconia_quest_claims_use_refusal_and_replay() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::r4_c01_the_pits_of_inferno_quest::run_claims(CLAIMS)
}
