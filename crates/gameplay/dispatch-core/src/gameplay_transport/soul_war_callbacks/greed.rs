//! Core part of `gameplay_transport::soul_war_callbacks::greed`, moved unchanged from `oteryn-gameplay-dispatch`.

#[cfg(any(test, feature = "test-support"))]
pub mod retention_test;

use super::*;
use crate::foundation::GameSessionId;
use crate::foundation::RuntimeScopeRefV1;
use crate::foundation::RuntimeWorkStamp;
use crate::foundation::ScopeOwnershipGeneration;
use crate::gameplay_transport::monster_profile_cycle::retained::PendingProfilePass;
use std::collections::VecDeque;
use std::sync::Arc;

pub type Binding = (
    RuntimeScopeRefV1,
    ScopeOwnershipGeneration,
    [u8; 32],
    [u8; 32],
    [u8; 32],
    [u8; 32],
    u64,
);

fn binding(runtime: &ChannelRuntimeV1) -> Binding {
    let pin = runtime.content_pin();
    (
        runtime.binding().runtime_scope(),
        runtime.binding().scope_generation(),
        pin.server_artifact_digest(),
        pin.client_artifact_digest(),
        pin.frame_binding_digest(),
        runtime.map_revision_digest(),
        pin.activation_sequence(),
    )
}

#[derive(Debug)]
pub enum Origin {
    Timer,
    Think {
        pass: Arc<PendingProfilePass>,
        occurrence: ThinkOccurrence,
    },
}

#[derive(Debug, Clone, Copy)]
pub struct SphereRead {
    pub instance: u64,
    pub position: RoomPosition,
    pub west: MovementLocalPosition,
}

#[derive(Debug)]
pub struct Pending {
    pub origin: Origin,
    pub original_due: u64,
    pub sampled_at: u64,
    pub boss: ExactActorRef,
    pub players: Vec<(ExactActorRef, GameSessionId)>,
    pub effects: VecDeque<GreedEffect>,
    pub sphere: Option<SphereRead>,
    /// Statements committed so far; only tests read it.
    #[cfg(any(test, feature = "test-support"))]
    pub committed: usize,
}

#[derive(Debug, Default)]
pub struct Retention {
    context: Option<(Binding, RuntimeWorkStamp)>,
    pub pending: Option<Pending>,
    #[cfg(any(test, feature = "test-support"))]
    pub pause_after_spawn: Option<(&'static str, Arc<tokio::sync::Notify>)>,
    #[cfg(any(test, feature = "test-support"))]
    pub pause_before_think: Option<(ExactActorRef, Arc<tokio::sync::Notify>)>,
    #[cfg(any(test, feature = "test-support"))]
    pub pause_after_health: Option<Arc<tokio::sync::Notify>>,
}

impl Retention {
    pub fn capture(runtime: &mut ChannelRuntimeV1) -> Result<Self, ()> {
        Ok(Self {
            context: Some((
                binding(runtime),
                runtime.issue_owner_work().map_err(|_| ())?,
            )),
            ..Self::default()
        })
    }
    pub fn current(&self, runtime: &ChannelRuntimeV1) -> bool {
        self.context.is_some_and(|(pin, stamp)| {
            binding(runtime) == pin
                && runtime
                    .owner_fence()
                    .is_ok_and(|fence| fence.accepts_stamp(stamp))
        })
    }
    pub fn next_due_us(&self, clock: &greed_model::GoshnarsGreedRoom) -> Option<u64> {
        self.pending
            .as_ref()
            .map(|pending| pending.original_due)
            .into_iter()
            .chain(clock.next_due_ms().and_then(|ms| ms.checked_mul(1_000)))
            .min()
    }
}
