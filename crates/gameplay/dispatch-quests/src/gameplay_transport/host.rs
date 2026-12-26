//! What the quest features use from the rest of the transport.

use crate::durability::DurabilityError;
use crate::durability::spell_owner_commit::SpellLanePermit;
use crate::foundation::GameSessionId;
use crate::map::boot::BundleMap;
use oteryn_gameplay_dispatch_core::gameplay_transport::connection::UseCommand;
use oteryn_gameplay_dispatch_core::gameplay_transport::hosted::Hosted;
use oteryn_gameplay_dispatch_core::gameplay_transport::session_ingress::pending_use::UseReceipt;
use std::future::Future;

/// The owners of one admission as the quest features use them.
pub struct QuestOwner<'o, 'a, 'f, 's, H>(pub Hosted<'o, 'a, 'f, 's, H>);

impl<'o, 'a, 'f, 's, H> std::ops::Deref for QuestOwner<'o, 'a, 'f, 's, H> {
    type Target = Hosted<'o, 'a, 'f, 's, H>;

    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

/// What the quest features need from the composed admission. The dispatch implements it.
pub trait QuestHost: Sync {
    fn bind_use_receipt_owner(&self, command: UseCommand, receipt: Option<UseReceipt>) -> bool;

    fn bundle_map(&self) -> Option<&BundleMap>;

    fn refresh_quest_session(
        &self,
        session: GameSessionId,
        insert: bool,
    ) -> impl Future<Output = ()>;

    fn schedule_quest_refresh(&self, session: GameSessionId);

    fn spell_lane_permit(
        &self,
    ) -> std::pin::Pin<
        Box<dyn std::future::Future<Output = Result<SpellLanePermit, DurabilityError>> + Send + '_>,
    >;
}
