//! Premium session registrations and the promotion display snapshot captured at login.
use super::*;

pub use oteryn_gameplay_dispatch_core::gameplay_transport::promotion_login::PremiumSessions;
pub(super) use oteryn_gameplay_dispatch_core::gameplay_transport::promotion_login::PromotionSnapshot;

#[path = "promotion_login/house_transfer.rs"]
mod house_transfer;
