//! Materialize only a sealed, pinned donor capture through the existing bundle codec.
//! No rectangle is filled: absent donor tiles stay absent. Native Item references
//! are resolved anew against the same active generation as the qualified source room.

use crate::content::bosses::activity_template::PinnedActivitySourceRoom;
use crate::content::{ActiveGeneration, QualifiedNativeEntryRoom};
use crate::foundation::{ChannelId, RuntimeScopeRefV1, WorldId};
use oteryn_gameplay_dispatch_core::gameplay_transport::activity_runtime::source_bundle::qualify_for_scope;

#[allow(clippy::result_unit_err)]
pub fn qualify(
    room: &QualifiedNativeEntryRoom,
    source: PinnedActivitySourceRoom,
    active: &ActiveGeneration,
    world: WorldId,
    channel: ChannelId,
) -> Result<QualifiedNativeEntryRoom, ()> {
    qualify_for_scope(
        room,
        source,
        active,
        RuntimeScopeRefV1::channel(world, channel),
    )
}
