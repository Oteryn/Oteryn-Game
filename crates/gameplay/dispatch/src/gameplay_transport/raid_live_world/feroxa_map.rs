//! M52 map timers run independently of announcement delivery.
use super::*;

impl ComposedFreshAdmission<'_, '_, '_> {
    #[cfg(test)]
    pub(in crate::gameplay_transport) async fn apply_feroxa_map_clock(
        &self,
        firing: [u8; 16],
        now_ms: i64,
    ) -> Result<(), ()> {
        self.quests().apply_feroxa_map_clock(firing, now_ms).await
    }
}
