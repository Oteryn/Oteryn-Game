//! Core part of `gameplay_transport::attack`, moved unchanged from `oteryn-gameplay-dispatch`.

use crate::foundation::encode_state_delta;
use oteryn_protocol_oteryn::attack::ActorCombatState;
use oteryn_protocol_oteryn::attack::DELTA_TYPE_ACTOR_COMBAT_STATE_V1;
use oteryn_protocol_oteryn::attack::STATE_DOMAIN_ACTOR_COMBAT_STATE;
use oteryn_protocol_oteryn::attack::encode_actor_combat_state;
use tokio::time::Duration;
use tokio::time::Instant;

/// `ATTACK0-RL-01` and `ATTACK0-RL-02`: intents per [`ATTACK_INTENT_WINDOW`].
pub const MAX_INTENTS_PER_WINDOW: usize = 25;

pub const ATTACK_INTENT_WINDOW: Duration = Duration::from_secs(1);

/// The sliding window of one intent limit: the instants of the last intents. `Copy` so it
/// travels with the session continuity.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct IntentWindow(pub [Option<Instant>; MAX_INTENTS_PER_WINDOW]);

impl IntentWindow {
    pub const EMPTY: Self = Self([None; MAX_INTENTS_PER_WINDOW]);

    /// Whether one more intent fits the window ending at `now`; if so it is recorded.
    pub fn admit(&mut self, now: Instant) -> bool {
        let free = self.0.iter_mut().find(|slot| {
            !matches!(slot, Some(at) if now.saturating_duration_since(*at) < ATTACK_INTENT_WINDOW)
        });
        let Some(slot) = free else {
            return false;
        };
        *slot = Some(now);
        true
    }
}

/// What one GameSession keeps of domain 10 across connections: the revision (monotonic per
/// GameSession), the last state sent and the two intent windows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CombatContinuity {
    pub revision: u64,
    pub sent: Option<ActorCombatState>,
    pub target_intents: IntentWindow,
    pub mode_intents: IntentWindow,
    pub expert_revision: u64,
    pub expert_sent: Option<oteryn_protocol_oteryn::pvp_expert::ExpertFightModes>,
    /// When the stored facts behind the sent expert modes are read again without a change here.
    expert_recheck: Option<Instant>,
}

/// How long the shown modes may miss a new black skull, which only restricts Red Fist.
pub const BLACK_SKULL_RECHECK: Duration = Duration::from_secs(5);

/// How long the shown modes may miss a new World PvP type.
pub const WORLD_TYPE_RECHECK: Duration = Duration::from_secs(60);

impl CombatContinuity {
    pub const FRESH: Self = Self {
        revision: 0,
        sent: None,
        target_intents: IntentWindow::EMPTY,
        mode_intents: IntentWindow::EMPTY,
        expert_revision: 0,
        expert_sent: None,
        expert_recheck: None,
    };

    /// Whether the expert modes need a new read of the World PvP type and the skull. `held` is
    /// the tuple this process keeps: a change of it that was not sent has not been checked yet.
    pub fn expert_read_due(
        &self,
        held: Option<oteryn_protocol_oteryn::pvp_expert::ExpertFightModes>,
        now: Instant,
    ) -> bool {
        held.is_none()
            || held != self.expert_sent
            || self.expert_recheck.is_none_or(|due| now >= due)
    }

    /// `modes` were checked against the stored facts at `now`.
    pub fn expert_read(
        &mut self,
        modes: oteryn_protocol_oteryn::pvp_expert::ExpertFightModes,
        now: Instant,
    ) {
        use oteryn_protocol_oteryn::pvp_expert::ExpertMode;
        self.expert_recheck = Some(
            now + if modes.expert == ExpertMode::RedFist {
                BLACK_SKULL_RECHECK
            } else {
                WORLD_TYPE_RECHECK
            },
        );
    }

    /// The domain 10 snapshot above every revision this session has seen; recorded only by
    /// [`Self::snapshot_sent`] once transmitted.
    pub fn snapshot(&self, state: &ActorCombatState) -> Option<(u64, Vec<u8>)> {
        let revision = self.revision.checked_add(1)?;
        Some((revision, encode_actor_combat_state(state).ok()?))
    }

    pub fn snapshot_sent(&mut self, revision: u64, state: ActorCombatState) {
        self.revision = revision;
        self.sent = Some(state);
    }

    /// The domain 10 delta frame to `state` at the sequence after `sequence` when it differs
    /// from the last state sent; `Some(None)` when unchanged, `None` on a fault. The revision
    /// advances before the write, so a revision that may have reached the client is never
    /// reused.
    pub fn delta(
        &mut self,
        generation: u64,
        sequence: u64,
        state: ActorCombatState,
    ) -> Option<Option<(u64, Vec<u8>)>> {
        if self.sent == Some(state) {
            return Some(None);
        }
        let from = self.revision;
        let to = from.checked_add(1)?;
        let delta_sequence = sequence.checked_add(1)?;
        let payload = encode_actor_combat_state(&state).ok()?;
        let frame = encode_state_delta(
            generation,
            delta_sequence,
            STATE_DOMAIN_ACTOR_COMBAT_STATE,
            from,
            to,
            DELTA_TYPE_ACTOR_COMBAT_STATE_V1,
            &payload,
        )
        .ok()?;
        self.revision = to;
        self.sent = Some(state);
        Some(Some((delta_sequence, frame)))
    }
}
