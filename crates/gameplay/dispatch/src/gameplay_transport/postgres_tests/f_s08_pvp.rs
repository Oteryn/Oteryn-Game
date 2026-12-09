//! Keep the S08 cases in one dispatch PostgreSQL shard.
use super::{
    Dependencies, TestResult, appearance_change_postgres_fixtures, death_ml_loss_composed_fixtures,
    fixture, house_transfer_fixtures, item_look_fixtures, prepare_current_session, reset,
};

#[path = "f_s08_pvp/f_s08_frag_parity.rs"]
mod f_s08_frag_parity;
#[path = "f_s08_pvp/f_s08_mode_refusals.rs"]
mod f_s08_mode_refusals;
#[path = "f_s08_pvp/f_s08_reconnect.rs"]
mod f_s08_reconnect;
#[path = "f_s08_pvp/f_s08_target_matrix.rs"]
mod f_s08_target_matrix;
