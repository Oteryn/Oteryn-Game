//! Keep W08's PostgreSQL cases together in one dispatch shard.
use super::{
    Dependencies, TestResult, activity_runtime_fixtures, cyclopedia_fixtures,
    death_ml_loss_composed_fixtures, fixture, guild_wire_fixtures, house_transfer_fixtures,
    item_look_fixtures, kill_reward_e2e_fixtures, prepare_current_session,
    questpc7_native_deaths_fixtures, soulpit_shared_entry_fixtures, srx3_activity_source_fixture,
    srx3_native_source_cast_fixtures,
};

mod f_w08_kill_xp;
mod f_w08_owner_completion;
mod f_w08_query_refusals;
