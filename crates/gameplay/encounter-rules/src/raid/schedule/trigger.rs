use super::{
    CHECK_INTERVAL_MS, Firing, FiringState, RaidDefinition, RaidError, RaidPolicy, RaidSchedule,
    WorldId,
};

impl RaidSchedule {
    pub(super) fn trigger(
        &mut self,
        definition: &RaidDefinition,
        now_ms: i64,
        firing_id: [u8; 16],
        bundle_digest: [u8; 32],
    ) -> Result<(), RaidError> {
        let RaidPolicy::Random { min_gap_s, .. } = definition.policy else {
            return Err(RaidError::InvalidDefinition);
        };
        if now_ms < 0 || self.last_fired_at_ms.is_some_and(|last| now_ms < last) {
            return Err(RaidError::InvalidTime);
        }
        if self.retired
            || self.latest_firing.as_ref().is_some_and(|firing| {
                firing.state == FiringState::Running
                    || (definition.despawn_after_ms.is_none()
                        && firing.reset_epoch == self.reset_epoch)
            })
            || self
                .last_fired_at_ms
                .is_some_and(|last| now_ms - last < i64::from(min_gap_s) * 1_000)
        {
            return Ok(());
        }
        WorldId::decode(&firing_id).map_err(|_| RaidError::InvalidState)?;
        let ordinal = self.next_firing_ordinal;
        self.next_firing_ordinal = ordinal.checked_add(1).ok_or(RaidError::Exhausted)?;
        self.next_check_at_ms = self.next_check_at_ms.max(
            now_ms
                .checked_add(CHECK_INTERVAL_MS)
                .ok_or(RaidError::Exhausted)?,
        );
        self.last_fired_at_ms = Some(now_ms);
        self.latest_firing = Some(Firing {
            ordinal,
            firing_id,
            reset_epoch: self.reset_epoch,
            fired_at_ms: now_ms,
            deadline_ms: definition.deadline(now_ms)?,
            bundle_digest,
            state: FiringState::Running,
        });
        Ok(())
    }
}
