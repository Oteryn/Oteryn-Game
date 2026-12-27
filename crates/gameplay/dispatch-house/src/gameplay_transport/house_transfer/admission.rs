//! Q16: fresh authentication restores a saved House through the original native
//! handoff. The resulting acknowledgement is a new immutable admission result;
//! its separate current-position projection continues through native movement.

pub mod source;
pub mod unpublished;

use crate::durability::character_last_position::{LastPositionCell, LastPositionRecord};
use crate::durability::fresh_admission::FreshAdmissionStore;
use crate::foundation::{ExactActorRef, GameSessionState, LocalPosition, RuntimeScopeRefV1};
use crate::gameplay_transport::house_query::host::{HouseHost, HouseOwner};
use oteryn_gameplay_dispatch_core::gameplay_transport::connection::{
    AdmissionRefusal, AdmittedSession, ConnectionIdentifiers, ControllerBinding, FirstEntryOutcome,
    FreshAdmissionAttempt, SessionContinuity,
};

#[cfg(any(test, feature = "test-support"))]
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum SavedHouseJoinPause {
    BeforeIssue,
    AfterCommit,
    AfterPlacement,
    BeforeViews,
}

#[cfg(any(test, feature = "test-support"))]
pub struct SavedHouseJoinBarrier {
    pub stage: SavedHouseJoinPause,
    pub reached: tokio::sync::Notify,
    pub release: tokio::sync::Notify,
}

#[cfg(any(test, feature = "test-support"))]
tokio::task_local! {
    pub static SAVED_HOUSE_JOIN_BARRIER:
        std::sync::Arc<SavedHouseJoinBarrier>;
}

#[cfg(any(test, feature = "test-support"))]
pub async fn pause_saved_house_join(stage: SavedHouseJoinPause) {
    if let Ok(barrier) = SAVED_HOUSE_JOIN_BARRIER.try_with(Clone::clone)
        && barrier.stage == stage
    {
        barrier.reached.notify_one();
        barrier.release.notified().await;
    }
}

/// The rolled-back transactions one login spends on choosing its tile. The first one answers
/// for every tile from memory and the second reserves the free one it named; the rest cover a
/// tile that was reserved or taken in between.
pub const SAVED_HOUSE_PROBES: usize = 4;

pub const fn local(cell: LastPositionCell) -> LocalPosition {
    LocalPosition {
        x: cell.x,
        y: cell.y,
        floor: cell.floor,
    }
}

impl<H: HouseHost> HouseOwner<'_, '_, '_, '_, H> {
    /// HOUSE-RUNTIME-0 §6.3: the saved tile, then the tiles of the same House around it in the
    /// order of the first-entry fallback, each under the current content pin.
    pub fn saved_house_tiles(
        &self,
        runtime: &crate::foundation::ChannelRuntimeV1,
        house: &str,
        saved: &LastPositionRecord,
    ) -> Vec<LastPositionRecord> {
        let cell = saved.cell;
        crate::foundation::ChannelRuntimeV1::placement_fallback_cells(
            crate::foundation::MovementLocalPosition {
                x: cell.x,
                y: cell.y,
                floor: cell.floor,
            },
        )
        .filter_map(|at| {
            let cell = LastPositionCell {
                x: at.x,
                y: at.y,
                floor: at.floor,
            };
            let record = self.repinned_house_record(runtime, house, local(cell), *saved)?;
            Some(LastPositionRecord { cell, ..record })
        })
        .collect()
    }
}

impl<H: HouseHost> HouseOwner<'_, '_, '_, '_, H> {
    /// An independently current read under the original admission relation locks
    /// serializes behind a possible handoff COMMIT. Only an untouched ACTIVE
    /// source is a known rollback: terminal/changed/unknown sources remain on
    /// the existing immutable destination-receipt recovery path.
    pub async fn refused_fresh_house_source(
        &self,
        attempt: FreshAdmissionAttempt<'_>,
        actor: ExactActorRef,
        account: [u8; 16],
    ) -> Option<AdmittedSession> {
        let store = FreshAdmissionStore::from_root(self.root.clone());
        let retry =
            oteryn_gameplay_dispatch_core::gameplay_transport::AdmissionRetryBudget::for_root(
                &attempt.game_session_id,
                self.root,
            );
        let (current, _) = retry
            .retry_unavailable(async || {
                self.root
                    .await_ready()
                    .await
                    .map_err(|_| AdmissionRefusal::Unavailable)?;
                store
                    .current_session_at(attempt.game_session_id)
                    .await
                    .map_err(|_| AdmissionRefusal::Unavailable)
            })
            .await
            .ok()?;
        let fence = oteryn_gameplay_dispatch_core::gameplay_transport::item_fence_of(current)?;
        if current.session_state() != GameSessionState::Active
            || current.current_transport() != Some(attempt.transport)
            || current.current_control_loss_epoch().is_some()
            || fence.game_session_id != attempt.game_session_id
            || fence.connection_generation.get() != 1
            || fence.character_id.as_bytes() != attempt.character_id.as_bytes()
            || fence.runtime_scope != RuntimeScopeRefV1::channel(self.world_id, self.channel_id)
            || current.commit().game_session_id() != attempt.game_session_id
            || current.commit().character_lease_generation() != fence.character_lease_generation
        {
            return None;
        }
        self.reserve_precondition().await.ok()?;
        let _lane = self.host.optional_spell_lane_permit().await?;
        // This also proves the exact committed slot/session. It adds only the
        // authenticated source lease, never a fallback position or House grant.
        self.runtime
            .lock()
            .await
            .bind_attacker_lease(
                actor,
                attempt.game_session_id,
                current.current_character_lease(),
            )
            .ok()?;
        Some(AdmittedSession {
            game_session_id: attempt.game_session_id,
            world_id: self.world_id,
            channel_id: self.channel_id,
            runtime_actor: Some(actor),
            first_entry: FirstEntryOutcome::RefusedUnavailable,
            controller: Some(ControllerBinding {
                transport: attempt.transport,
                account_id: account,
            }),
            continuity: SessionContinuity::FRESH,
            item_fence: Some(fence),
        })
    }
}
