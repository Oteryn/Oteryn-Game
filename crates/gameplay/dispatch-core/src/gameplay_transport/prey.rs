//! Core part of `gameplay_transport::prey`, moved unchanged from `oteryn-gameplay-dispatch`.

pub mod live;

pub use live::LivePrey;
pub use live::PreyActivity;
use oteryn_protocol_oteryn::prey as wire;

/// PREY-0 §7: the typed positive damage contribution rounds up.
pub fn damage(amount: i64, percent: u8) -> i64 {
    amount.saturating_add(amount.saturating_mul(i64::from(percent)).saturating_add(99) / 100)
}
