#[test]
fn named_house_guild_acl_replays_after_control_loss() -> super::TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    use super::b1t_house_destroy_fixtures::{Case, run_case};
    run_case(Case::GuildAclLostAck)
}
