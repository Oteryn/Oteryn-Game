//! World PvP cleanup under the same current Channel scope as party expiry.
use super::ComposedFreshAdmission;
use crate::durability::pvp_state::PvpCleanup;

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(super) async fn drain_source_pvp_expiry(&self) -> Option<PvpCleanup> {
        self.combat().drain_source_pvp_expiry().await
    }
}
