//! Core part of `gameplay_transport::connection::authority`, moved unchanged from `oteryn-gameplay-dispatch`.

use super::*;

/// One bounded read of the account's immutable achievement facts and its watermark.
/// Production supplies all keys, with names and points resolved by the active catalogue.
/// `None` facts retain the watermark-only contract for injected transport authorities.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AchievementNoticeObservation {
    pub watermark: AchievementWatermark,
    pub facts: Option<Vec<oteryn_protocol_oteryn::achievement_notices::AchievementEarned>>,
}

/// Native depot page data from one owner read. Item identities never enter the
/// ordinal-only depot wire reply. This observation grants neither reach nor custody.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DepotObservation {
    pub reply: oteryn_protocol_oteryn::depot::DepotReply,
    /// Exact instance identities, paired with the corresponding reply ordinals.
    pub items: Vec<(u64, [u8; 16])>,
}
