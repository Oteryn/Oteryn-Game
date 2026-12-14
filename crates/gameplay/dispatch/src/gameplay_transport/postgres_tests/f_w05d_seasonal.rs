//! Keep the seasonal cases in one dispatch PostgreSQL shard.
use super::*;

#[path = "f_w05d_cases/f_w05d_baker_refusals.rs"]
mod f_w05d_baker_refusals;
#[path = "f_w05d_cases/f_w05d_brutus_wire.rs"]
mod f_w05d_brutus_wire;
#[path = "f_w05d_cases/f_w05d_cake_windows.rs"]
mod f_w05d_cake_windows;
#[path = "f_w05d_cases/f_w05d_calendar.rs"]
mod f_w05d_calendar;
#[path = "f_w05d_cases/f_w05d_hare.rs"]
mod f_w05d_hare;
#[path = "f_w05d_cases/f_w05d_santa.rs"]
mod f_w05d_santa;
