//! Keep the S08 cases in one dispatch PostgreSQL shard.
use super::{
    Dependencies, TestResult, appearance_change_postgres_fixtures, death_ml_loss_composed_fixtures,
    fixture, house_transfer_fixtures, item_look_fixtures, prepare_current_session, reset,
};

mod f_s08_frag_parity;
mod f_s08_mode_refusals;
mod f_s08_reconnect;
mod f_s08_target_matrix;
