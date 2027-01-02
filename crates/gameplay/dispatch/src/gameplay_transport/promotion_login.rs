//! Premium session registrations and the promotion display snapshot captured at login.
#[cfg(test)]
use super::*;

pub use oteryn_gameplay_dispatch_core::gameplay_transport::promotion_login::PremiumSessions;
#[cfg(test)]
#[allow(unused_imports)]
pub(super) use oteryn_gameplay_dispatch_core::gameplay_transport::promotion_login::PromotionSnapshot;

#[path = "promotion_login/house_transfer.rs"]
mod house_transfer;
