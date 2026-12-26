//! Gives `oteryn-gameplay-dispatch-quests` what it needs from the composed admission.
use super::ComposedFreshAdmission;
use crate::content::NativeEntryMovementCells;
use crate::durability::DurabilityError;
use crate::durability::spell_owner_commit::SpellLanePermit;
use crate::foundation::{ChannelRuntimeV1, GameSessionId, MovementLocalPosition};
use crate::map::boot::BundleMap;
use oteryn_gameplay_dispatch_core::gameplay_transport::connection::{AdmittedSession, UseCommand};
use oteryn_gameplay_dispatch_core::gameplay_transport::hosted::Hosted;
use oteryn_gameplay_dispatch_core::gameplay_transport::seam_rooms::SeamRooms;
use oteryn_gameplay_dispatch_core::gameplay_transport::session_ingress::pending_use::UseReceipt;
use oteryn_gameplay_dispatch_quests::gameplay_transport::boss_activity::BossActivityResult;
use oteryn_gameplay_dispatch_quests::gameplay_transport::host::{QuestHost, QuestOwner};
use oteryn_simulation_determinism::SemanticTimeMicros;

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

    async fn boss_activity_start(
        &self,
        admitted: AdmittedSession,
        id: u64,
        payload: &[u8],
    ) -> BossActivityResult {
        ComposedFreshAdmission::boss_activity_start(self, admitted, id, payload).await
    }

    fn bundle_map(&self) -> Option<&BundleMap> {
        ComposedFreshAdmission::bundle_map(self)
    }

    fn effective_rooms(&self) -> &SeamRooms<'_> {
        ComposedFreshAdmission::effective_rooms(self)
    }

    fn movement_cells(&self) -> &NativeEntryMovementCells {
        ComposedFreshAdmission::movement_cells(self)
    }

    fn owner_now(&self) -> SemanticTimeMicros {
        ComposedFreshAdmission::owner_now(self)
    }

    async fn refresh_quest_session(&self, session: GameSessionId, insert: bool) {
        ComposedFreshAdmission::refresh_quest_session(self, session, insert).await;
    }

    fn schedule_quest_refresh(&self, session: GameSessionId) {
        ComposedFreshAdmission::schedule_quest_refresh(self, session);
    }

    fn sparkle(
        &self,
        runtime: &mut ChannelRuntimeV1,
        position: MovementLocalPosition,
        now_ms: u64,
    ) -> bool {
        super::primal_pods::sparkle(self, runtime, position, now_ms)
    }

    fn spawn(
        &self,
        runtime: &mut ChannelRuntimeV1,
        position: MovementLocalPosition,
        now_ms: u64,
    ) -> bool {
        super::primal_pods::spawn(self, runtime, position, now_ms)
    }

    fn spell_lane_permit(
        &self,
    ) -> std::pin::Pin<
        Box<dyn std::future::Future<Output = Result<SpellLanePermit, DurabilityError>> + Send + '_>,
    > {
        ComposedFreshAdmission::spell_lane_permit(self)
    }

    fn tick(&self, runtime: &mut ChannelRuntimeV1, now_ms: u64) {
        super::primal_pods::tick(self, runtime, now_ms);
    }

    async fn use_selected_phosphorus_lever(
        &self,
        admitted: AdmittedSession,
        command_id: u64,
        context: [u8; 16],
        difficulty: u16,
    ) -> Option<bool> {
        ComposedFreshAdmission::use_selected_phosphorus_lever(
            self, admitted, command_id, context, difficulty,
        )
        .await
    }

    fn walkable(&self, runtime: &ChannelRuntimeV1, at: MovementLocalPosition) -> bool {
        super::arena_match::walkable(self, runtime, at)
    }
}
