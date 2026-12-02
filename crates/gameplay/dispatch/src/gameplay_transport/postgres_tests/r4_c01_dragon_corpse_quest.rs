use super::TestResult;

const CLAIMS: &[(&str, usize)] = &[("oteryn:reward-claim.kv.dragoncorpse", 1)];

#[test]
fn r4_c01_dragon_corpse_quest_claims_use_refusal_and_replay() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::r4_c01_the_pits_of_inferno_quest::run_claims(CLAIMS)
}
