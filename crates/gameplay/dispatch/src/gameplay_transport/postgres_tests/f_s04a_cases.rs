// Keep the S04a lifecycle and capacity cases on the same PostgreSQL shard.
use super::{
    Dependencies, TestResult, chat_world_fixture, fixture, fresh_fixture, house_transfer_fixtures,
    party_membership_fixtures, prepare_current_session, reset,
};

#[path = "f_s04a_cases/f_s04a_consent_recovery.rs"]
mod f_s04a_consent_recovery;
#[path = "f_s04a_cases/f_s04a_free_limits.rs"]
mod f_s04a_free_limits;
#[path = "f_s04a_cases/f_s04a_presence.rs"]
mod f_s04a_presence;
