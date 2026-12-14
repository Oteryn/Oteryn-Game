//! Shared GameNode effect for publishing to the current Channel's recipients.

use crate::foundation::{RuntimeScopeRefV1, ScopeOwnershipGeneration};
use crate::gameplay_transport::{ChannelBroadcastRefusal, ComposedFreshAdmission};

/// Publish an authorized Channel stage using the live notification owner.
///
/// The caller holds the current durable assignment and stage authorization
/// fences through this call. The publication ID must be stable within the
/// Channel for the whole stage recovery window. Success is local enqueue
/// evidence, with replay suppression in this live owner. The caller owns the
/// durable outcome, including reconciliation if the live owner is lost.
pub fn publish_channel_broadcast(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    scope: RuntimeScopeRefV1,
    generation: ScopeOwnershipGeneration,
    publication_id: [u8; 16],
    text: &str,
) -> Result<(), ChannelBroadcastRefusal> {
    owner.enqueue_channel_broadcast(scope, generation, publication_id, text)
}
