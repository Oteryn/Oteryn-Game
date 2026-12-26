//! What the quest features use from the rest of the transport.

use crate::content::NativeEntryMovementCells;
use crate::durability::DurabilityError;
use crate::durability::spell_owner_commit::SpellLanePermit;
use crate::foundation::{ChannelRuntimeV1, GameSessionId, MovementLocalPosition};
use crate::gameplay_transport::boss_activity::BossActivityResult;
use crate::map::boot::BundleMap;
use oteryn_gameplay_dispatch_core::gameplay_transport::connection::{AdmittedSession, UseCommand};
use oteryn_gameplay_dispatch_core::gameplay_transport::hosted::Hosted;
use oteryn_gameplay_dispatch_core::gameplay_transport::seam_rooms::SeamRooms;
use oteryn_gameplay_dispatch_core::gameplay_transport::session_ingress::pending_use::UseReceipt;
use oteryn_simulation_determinism::SemanticTimeMicros;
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

    fn boss_activity_start(
        &self,
        admitted: AdmittedSession,
        id: u64,
        payload: &[u8],
    ) -> impl Future<Output = BossActivityResult>;

    fn bundle_map(&self) -> Option<&BundleMap>;

    fn effective_rooms(&self) -> &SeamRooms<'_>;

    fn movement_cells(&self) -> &NativeEntryMovementCells;

    fn owner_now(&self) -> SemanticTimeMicros;

    fn refresh_quest_session(
        &self,
        session: GameSessionId,
        insert: bool,
    ) -> impl Future<Output = ()>;

    fn schedule_quest_refresh(&self, session: GameSessionId);

    fn sparkle(
        &self,
        runtime: &mut ChannelRuntimeV1,
        position: MovementLocalPosition,
        now_ms: u64,
    ) -> bool;

    fn spawn(
        &self,
        runtime: &mut ChannelRuntimeV1,
        position: MovementLocalPosition,
        now_ms: u64,
    ) -> bool;

    fn spell_lane_permit(
        &self,
    ) -> std::pin::Pin<
        Box<dyn std::future::Future<Output = Result<SpellLanePermit, DurabilityError>> + Send + '_>,
    >;

    fn tick(&self, runtime: &mut ChannelRuntimeV1, now_ms: u64);

    fn use_selected_phosphorus_lever(
        &self,
        admitted: AdmittedSession,
        command_id: u64,
        context: [u8; 16],
        difficulty: u16,
    ) -> impl Future<Output = Option<bool>>;

    fn walkable(&self, runtime: &ChannelRuntimeV1, at: MovementLocalPosition) -> bool;
}
