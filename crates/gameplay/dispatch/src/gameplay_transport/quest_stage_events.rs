//! Common fenced/sequenced commit path for native quest observations.
use super::ComposedFreshAdmission;
use super::connection::UseCommand;
use crate::foundation::ExactActorRef;

pub(super) async fn commit_keys(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    actor: ExactActorRef,
    command: UseCommand,
    keys: Vec<String>,
    park_on_busy: bool,
) -> bool {
    oteryn_gameplay_dispatch_quests::gameplay_transport::quest_stage_events::commit_keys(
        &owner.quests(),
        actor,
        command,
        keys,
        park_on_busy,
    )
    .await
}
