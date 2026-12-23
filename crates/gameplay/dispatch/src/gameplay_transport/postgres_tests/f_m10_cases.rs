//! Mount the M10 cases together so focused PostgreSQL builds can use one shard.
use super::{
    Dependencies, TestResult, autowalk_fixtures, creature_push_fixtures,
    death_ml_loss_composed_fixtures, e2e_mkt_rows, first_step_statics, fixture,
    house_transfer_fixtures, item_look_fixtures, prepare_current_session,
    quest_world_callbacks_fixtures, reset,
};

#[path = "f_m10_cases/f_m10_drowning.rs"]
mod f_m10_drowning;
#[path = "f_m10_cases/f_m10_fields.rs"]
mod f_m10_fields;
#[path = "f_m10_cases/f_m10_traps.rs"]
mod f_m10_traps;
