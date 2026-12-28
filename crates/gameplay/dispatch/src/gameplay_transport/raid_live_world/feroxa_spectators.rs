//! Crystal9f5 grimvale.lua:72-92 snapshots players at30/45m and returns them60s later.
use super::*;
#[cfg(test)]
pub(in crate::gameplay_transport) use oteryn_gameplay_dispatch_quests::gameplay_transport::raid_live_world::feroxa_spectators::FeroxaSpectators;

impl ComposedFreshAdmission<'_, '_, '_> {
    #[cfg(test)]
    pub(in crate::gameplay_transport) async fn apply_feroxa_spectators(
        &self,
        firing: [u8; 16],
        now_ms: i64,
        timers: &mut FeroxaSpectators,
    ) -> Result<(), ()> {
        self.quests()
            .apply_feroxa_spectators(firing, now_ms, timers)
            .await
    }
}
