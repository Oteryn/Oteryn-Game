//! Independently scheduled: event observations cannot delay readiness reports.
use super::super::{serve, uuid_text};
use crate::durability::{DurabilityRoot, runtime_scope_assignment::NodeIncarnationProof};
use crate::foundation::{RuntimeScopeRefV1, ScopeOwnershipGeneration};
use crate::native_admission_source::{
    TransientCapacity, event_instances,
    runtime_status::{HEARTBEAT, RuntimeStatusDescriptor},
};
use oteryn_foundation::CancellationToken;
use std::sync::Arc;

pub(super) struct Worker {
    pub descriptor: Arc<RuntimeStatusDescriptor>,
    pub assignment_epoch: u64,
    pub root: DurabilityRoot,
    pub scope: RuntimeScopeRefV1,
    pub proof: NodeIncarnationProof,
    pub generation: ScopeOwnershipGeneration,
    pub stop: CancellationToken,
}

impl Worker {
    pub(super) async fn run(self) {
        let mut ticks = tokio::time::interval(HEARTBEAT);
        ticks.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        let capacity = TransientCapacity::new();
        loop {
            tokio::select! {
                biased;
                () = self.stop.cancelled() => return,
                _ = ticks.tick() => {}
            }
            tokio::select! {
                biased;
                () = self.stop.cancelled() => return,
                () = self.report(&capacity) => {}
            }
        }
    }

    async fn report(&self, capacity: &TransientCapacity) {
        let snapshot = match self
            .root
            .observe_event_instances(self.scope, &self.proof, self.generation)
            .await
        {
            Ok(Some(snapshot)) => snapshot,
            Ok(None) => return,
            Err(_) => {
                serve::event("event=event_instances state=read_failed");
                return;
            }
        };
        let Some(channel_id) = self.scope.channel_id() else {
            return;
        };
        let world_id = uuid_text(self.scope.world_id().as_bytes());
        let channel_id = uuid_text(channel_id.as_bytes());
        let node_id = uuid_text(self.proof.fact().node_id().as_bytes());
        let scope = event_instances::Scope {
            world_id: &world_id,
            channel_id: &channel_id,
            node_id: &node_id,
            assignment_epoch: self.assignment_epoch,
            generation: self.generation.get(),
        };
        if let Err(error) =
            event_instances::deliver(&self.descriptor, capacity, scope, &snapshot).await
        {
            serve::event(&format!("event=event_instances state={}", error.class()));
        }
    }
}
