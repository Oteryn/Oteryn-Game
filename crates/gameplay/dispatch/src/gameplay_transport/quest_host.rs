//! Gives `oteryn-gameplay-dispatch-quests` what it needs from the composed admission.
use super::ComposedFreshAdmission;
use crate::durability::DurabilityError;
use crate::durability::spell_owner_commit::SpellLanePermit;
use crate::foundation::GameSessionId;
use crate::map::boot::BundleMap;
use oteryn_gameplay_dispatch_core::gameplay_transport::connection::UseCommand;
use oteryn_gameplay_dispatch_core::gameplay_transport::hosted::Hosted;
use oteryn_gameplay_dispatch_core::gameplay_transport::session_ingress::pending_use::UseReceipt;
use oteryn_gameplay_dispatch_quests::gameplay_transport::host::{QuestHost, QuestOwner};

impl<'a, 'f, 's> ComposedFreshAdmission<'a, 'f, 's> {
    pub(super) fn quests(&self) -> QuestOwner<'_, 'a, 'f, 's, Self> {
        QuestOwner(Hosted {
            owners: self,
            host: self,
        })
    }
}

// A method that calls one of the same name calls the inherent one.
impl QuestHost for ComposedFreshAdmission<'_, '_, '_> {
    fn bind_use_receipt_owner(&self, command: UseCommand, receipt: Option<UseReceipt>) -> bool {
        ComposedFreshAdmission::bind_use_receipt_owner(self, command, receipt)
    }

    fn bundle_map(&self) -> Option<&BundleMap> {
        ComposedFreshAdmission::bundle_map(self)
    }

    async fn refresh_quest_session(&self, session: GameSessionId, insert: bool) {
        ComposedFreshAdmission::refresh_quest_session(self, session, insert).await;
    }

    fn schedule_quest_refresh(&self, session: GameSessionId) {
        ComposedFreshAdmission::schedule_quest_refresh(self, session);
    }

    fn spell_lane_permit(
        &self,
    ) -> std::pin::Pin<
        Box<dyn std::future::Future<Output = Result<SpellLanePermit, DurabilityError>> + Send + '_>,
    > {
        ComposedFreshAdmission::spell_lane_permit(self)
    }
}
