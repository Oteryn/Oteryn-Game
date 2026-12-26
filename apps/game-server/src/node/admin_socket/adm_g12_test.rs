use super::{
    DurabilityRoot, NodeAdminRequest, NodeRegistrationFact, Reply, Scope, execute, uuid_text,
};
use crate::foundation::{ChannelId, WorldId};

pub(crate) async fn execute_adm_g12_case(
    root: &DurabilityRoot,
    world: WorldId,
    channel: ChannelId,
    registration: NodeRegistrationFact,
    request: NodeAdminRequest,
) -> Reply {
    execute(
        root,
        &Scope {
            spawn: None,
            raid: None,
            world: uuid_text(world.as_bytes()),
            channel: uuid_text(channel.as_bytes()),
            registration,
            generation: 1,
            staff_rename_recovery: None,
            value_changes: None,
            messages: None,
            saves: None,
        },
        request,
    )
    .await
}
