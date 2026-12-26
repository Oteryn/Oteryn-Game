//! Shared GameNode effect for publishing to the current Channel's recipients.

use crate::foundation::ChannelRuntimeV1;
use crate::gameplay_transport::{ChannelBroadcastRefusal, ChannelMessages, ChannelNotice};

/// Publish an authorized Channel stage using the live notification owner.
///
/// The caller holds the current durable assignment and stage authorization
/// fences through this call. The publication ID must be stable within the
/// Channel for the whole stage recovery window. Success is local enqueue
/// evidence, with replay suppression in this live owner. The caller owns the
/// durable outcome, including reconciliation if the live owner is lost.
pub fn publish_channel_broadcast(
    owner: &ChannelMessages,
    runtime: &tokio::sync::Mutex<ChannelRuntimeV1>,
    notice: &ChannelNotice<'_>,
    recipients: u32,
) -> Result<(), ChannelBroadcastRefusal> {
    owner.publish(runtime, notice, recipients)
}
