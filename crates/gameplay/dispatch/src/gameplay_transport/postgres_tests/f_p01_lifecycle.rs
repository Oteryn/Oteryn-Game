// Keep all composed P01 cases on the same PostgreSQL shard.
use super::*;

#[path = "f_p01_lifecycle/f_p01_catalogue_parity.rs"]
mod f_p01_catalogue_parity;
#[path = "f_p01_lifecycle/f_p01_fee_parity.rs"]
mod f_p01_fee_parity;
#[path = "f_p01_lifecycle/f_p01_journey.rs"]
mod f_p01_journey;
#[path = "f_p01_lifecycle/f_p01_parry_order.rs"]
mod f_p01_parry_order;
#[path = "f_p01_lifecycle/f_p01_refusals.rs"]
mod f_p01_refusals;
#[path = "f_p01_lifecycle/f_p01_reset.rs"]
mod f_p01_reset;
