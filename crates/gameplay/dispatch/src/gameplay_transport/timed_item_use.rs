//! The existing USE path consumes charges through the same durable command owner.
//! Outer None delegates an ordinary item; inner None preserves an unknown timed commit.
use super::{ComposedFreshAdmission, connection::UseCommand, item_view::ItemKey};
use crate::foundation::ExactActorRef;
use oteryn_protocol_oteryn::timed_item::*;

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(super) async fn use_timed_item(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        item: ItemKey,
    ) -> Option<Option<super::connection::UseOutcome>> {
        self.items().use_timed_item(actor, command, item).await
    }
}
