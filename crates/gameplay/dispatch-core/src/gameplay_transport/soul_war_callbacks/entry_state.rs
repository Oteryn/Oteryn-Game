//! Core part of `gameplay_transport::soul_war_callbacks::entry_state`, moved unchanged from `oteryn-gameplay-dispatch`.

use crate::content::bosses::activity_template::QualifiedAmbientXmlSpawns;
use crate::foundation::ChannelRuntimeV1;
use oteryn_gameplay_encounters::bosses::goshnars_greed::GoshnarsGreedRoom;

#[derive(Debug, Default)]
pub struct EntryState {
    entered: bool,
    ambient: Option<QualifiedAmbientXmlSpawns>,
}

impl EntryState {
    pub(super) fn prepare_ambient(&mut self, policy: QualifiedAmbientXmlSpawns) -> Result<(), ()> {
        if self.entered || self.ambient.as_ref().is_some_and(|old| old != &policy) {
            return Err(());
        }
        self.ambient = Some(policy);
        Ok(())
    }
    pub(super) fn has_ambient(&self) -> bool {
        self.ambient.is_some()
    }
    pub(super) fn claim_with_ambient(
        &mut self,
        runtime: &mut ChannelRuntimeV1,
        now_us: u64,
        elapsed_ms: u64,
    ) -> Result<bool, ()> {
        if self.entered {
            return Ok(false);
        }
        if let Some(policy) = &self.ambient {
            // The actual handoff clock, not prewarming or a later participant,
            // anchors the existing ten-second respawn schedule. A refused
            // current owner leaves this activation available for its retry.
            let activated = now_us
                .checked_sub(elapsed_ms.checked_mul(1_000).ok_or(())?)
                .ok_or(())?;
            runtime
                .register_empty_ambient_xml_spawns(policy, activated)
                .map_err(|_| ())?;
        }
        Ok(self.claim())
    }
    pub fn claim(&mut self) -> bool {
        !std::mem::replace(&mut self.entered, true)
    }
}

pub fn greed_at_birth() -> GoshnarsGreedRoom {
    GoshnarsGreedRoom::default()
}
