use oteryn_gameplay_dispatch_core::{
    GameSessionId,
    connection::{AdmittedSession, LivenessPolicy},
};
use oteryn_protocol_oteryn::FoundationProtocolError;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LivenessEnd {
    /// `missed_limit` consecutive probes went unanswered.
    ControlLost,
    /// Probe IDs never wrap; exhaustion ends this transport generation (FND-02 §17).
    ProbesExhausted,
}

/// Server-authoritative probe/ack state: only the receipt of the current probe's ack at this
/// server counts; a late ack of an older probe restores nothing.
#[derive(Debug)]
pub struct Liveness {
    missed_limit: u32,
    last_sent: u64,
    awaiting: Option<u64>,
    missed: u32,
}

impl Liveness {
    pub const fn new(policy: LivenessPolicy) -> Self {
        Self {
            missed_limit: policy.missed_limit,
            last_sent: 0,
            awaiting: None,
            missed: 0,
        }
    }

    /// One cadence tick: an unanswered previous probe is missed. Returns the next probe ID.
    pub fn tick(&mut self) -> Result<u64, LivenessEnd> {
        if self.awaiting.is_some() {
            self.missed = self.missed.saturating_add(1);
            if self.missed >= self.missed_limit {
                return Err(LivenessEnd::ControlLost);
            }
        }
        let next = self
            .last_sent
            .checked_add(1)
            .ok_or(LivenessEnd::ProbesExhausted)?;
        self.last_sent = next;
        self.awaiting = Some(next);
        Ok(next)
    }

    pub fn ack_applied(
        &mut self,
        admitted: &AdmittedSession,
        ack: oteryn_protocol_oteryn::LivenessAckView,
        acknowledge: impl FnOnce(GameSessionId, u64),
    ) -> Result<(), FoundationProtocolError> {
        self.ack(ack.probe_id)?;
        if let Some(applied) = ack.last_applied_server_sequence
            && applied <= admitted.continuity.server_sequence
        {
            acknowledge(admitted.game_session_id, applied);
        }
        Ok(())
    }

    /// An ack of a probe never sent is a protocol violation.
    pub fn ack(&mut self, probe_id: u64) -> Result<(), FoundationProtocolError> {
        if probe_id == 0 || probe_id > self.last_sent {
            return Err(FoundationProtocolError::InvalidWireIdentifier);
        }
        if self.awaiting == Some(probe_id) {
            self.awaiting = None;
            self.missed = 0;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FAST: LivenessPolicy = LivenessPolicy {
        interval: std::time::Duration::from_millis(20),
        missed_limit: 3,
    };

    #[test]
    fn liveness_counts_only_the_current_probe_and_refuses_unsent_ids() {
        let mut liveness = Liveness::new(FAST);
        assert_eq!(
            liveness.ack(1),
            Err(FoundationProtocolError::InvalidWireIdentifier)
        );
        assert_eq!(liveness.tick(), Ok(1));
        assert_eq!(liveness.tick(), Ok(2));
        // A late ack of probe 1 restores nothing; probe 2 is still missed.
        assert_eq!(liveness.ack(1), Ok(()));
        assert_eq!(liveness.tick(), Ok(3));
        assert_eq!(liveness.ack(3), Ok(()));
        assert_eq!(liveness.ack(3), Ok(()));
        assert_eq!(
            liveness.ack(0),
            Err(FoundationProtocolError::InvalidWireIdentifier)
        );
        // After an answered probe the count restarts: three more misses are needed.
        assert_eq!(liveness.tick(), Ok(4));
        assert_eq!(liveness.tick(), Ok(5));
        assert_eq!(liveness.tick(), Ok(6));
        assert_eq!(liveness.tick(), Err(LivenessEnd::ControlLost));
        let mut exhausted = Liveness::new(FAST);
        exhausted.last_sent = u64::MAX;
        assert_eq!(exhausted.tick(), Err(LivenessEnd::ProbesExhausted));
    }
}
