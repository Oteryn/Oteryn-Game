//! The PostgreSQL coverage for P22d shares a compile shard.
use super::{
    Dependencies, TestResult, bosstiary_fixtures, character_title_sources_fixtures,
    death_ml_loss_composed_fixtures, fixture, house_transfer_fixtures, kill_reward_e2e_fixtures,
    prepare_current_session,
};

#[path = "f_p22d_cases/f_p22d_completion.rs"]
mod f_p22d_completion;
#[path = "f_p22d_cases/f_p22d_reconnect.rs"]
mod f_p22d_reconnect;
#[path = "f_p22d_cases/f_p22d_refresh_retry.rs"]
mod f_p22d_refresh_retry;
