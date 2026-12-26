//! Core part of `gameplay_transport::monster_profile_cycle::native_callbacks::outburst_state`, moved unchanged from `oteryn-gameplay-dispatch`.

#[derive(Debug)]
pub struct OutburstState {
    pub stage: i64,
    health: i64,
    charging_killed: i64,
    sample: Option<oteryn_gameplay_entities::NativeNullHealthSample>,
}

impl Default for OutburstState {
    fn default() -> Self {
        Self {
            stage: -1,
            health: -1,
            charging_killed: -1,
            sample: None,
        }
    }
}

impl OutburstState {
    pub fn source_health(&self) -> u64 {
        u64::try_from(self.health).unwrap_or(0)
    }
    pub fn source_stage(&self) -> u8 {
        u8::try_from(self.stage).unwrap_or(0)
    }
    pub fn reset_entry(&mut self) {
        self.stage = 0;
        self.health = 290000;
        self.sample = None;
    }
    pub fn observe_health(&mut self, health: u64) -> Option<()> {
        let health = i64::try_from(health).ok()?;
        self.health = health;
        self.sample = None;
        Some(())
    }
    pub(super) fn source_health_sample(
        &self,
    ) -> Option<&oteryn_gameplay_entities::NativeNullHealthSample> {
        self.sample.as_ref()
    }
    pub(super) fn observe_health_sample(
        &mut self,
        sample: oteryn_gameplay_entities::NativeNullHealthSample,
    ) -> Option<()> {
        self.observe_health(u64::try_from(sample.health()).ok()?)?;
        self.sample = Some(sample);
        Some(())
    }
    pub(super) fn reset_entry_sample(
        &mut self,
        sample: oteryn_gameplay_entities::NativeNullHealthSample,
    ) -> Option<()> {
        if sample.health() != 290000 {
            return None;
        }
        self.reset_entry();
        self.sample = Some(sample);
        Some(())
    }
    pub fn advance_phase(&mut self, phase: u8) -> Option<()> {
        if phase > 4 || phase != self.source_stage().checked_add(1)? {
            return None;
        }
        self.stage = i64::from(phase);
        self.charging_killed = -1;
        Some(())
    }
    pub fn mark_exploded(&mut self) {
        self.charging_killed = 1;
    }
    pub fn charging_death_should_restore(&self) -> bool {
        self.charging_killed < 1
    }
}
