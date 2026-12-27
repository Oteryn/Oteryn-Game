//! Resolve an unpublished join using independently read receipts and live fences.

use crate::durability::fresh_admission::{FreshAdmissionStore, FreshReconciliation};
use crate::foundation::{CharacterLease, ExactActorRef, GameSessionId, GameSessionState};
use crate::gameplay_transport::house_query::host::{HouseHost, HouseOwner};
use oteryn_gameplay_dispatch_core::gameplay_transport::connection::join_recovery::{
    HouseJoinStage, JoinAction, PendingHouseJoin, UnpublishedJoin,
};
use oteryn_gameplay_dispatch_core::gameplay_transport::connection::{
    AdmittedSession, FirstEntryOutcome, SessionContinuity,
};
use oteryn_gameplay_entities::carrier::house_custody::HouseActorState;

pub struct SavedHousePlacement {
    pub source: GameSessionId,
    pub source_lease: CharacterLease,
    pub actor: ExactActorRef,
    pub house: HouseActorState,
    pub record: crate::durability::character_last_position::LastPositionRecord,
}

impl<H: HouseHost> HouseOwner<'_, '_, '_, '_, H> {
    #[allow(clippy::result_unit_err)]
    pub async fn reconcile_unpublished_join(
        &self,
        pending: &mut UnpublishedJoin,
        ended: AdmittedSession,
    ) -> Result<AdmittedSession, ()> {
        let store = FreshAdmissionStore::from_root(self.root.clone());
        self.root.await_ready().await.map_err(|_| ())?;
        let JoinAction::Fresh {
            request,
            reservation,
            channel_entry_started,
        } = &pending.action
        else {
            return self.host.reconcile_interrupted_resume(pending).await;
        };
        let original = match store.reconcile(request.operation()).await.map_err(|_| ())? {
            FreshReconciliation::Committed(original) => original,
            FreshReconciliation::Absent | FreshReconciliation::Conflict if !pending.committed => {
                self.rollback_runtime_player(*reservation)
                    .await
                    .map_err(|_| ())?;
                return Ok(ended);
            }
            _ => return Err(()),
        };
        pending.committed = true;
        let mut source = pending.source;
        let controller = source.controller.ok_or(())?;
        let current = original.current_session;
        if current.session_state() == GameSessionState::Active {
            if !oteryn_gameplay_dispatch_core::gameplay_transport::owns_fresh_session(
                current,
                source.game_session_id,
                controller.transport,
            ) {
                return Ok(ended);
            }
            let fence = oteryn_gameplay_dispatch_core::gameplay_transport::item_fence_of(current)
                .ok_or(())?;
            if source.item_fence.is_some_and(|expected| expected != fence) {
                return Err(());
            }
            let mut runtime = self.runtime.lock().await;
            let actor = match source.runtime_actor {
                Some(actor) => actor,
                None => runtime
                    .commit_fresh_session_at(*reservation, self.owner_now().get())
                    .map_err(|_| ())?,
            };
            source.runtime_actor = Some(actor);
            pending.source.runtime_actor = Some(actor);
            if fence.runtime_scope != actor.runtime_scope() {
                return Err(());
            }
            runtime
                .bind_attacker_lease(
                    actor,
                    source.game_session_id,
                    current.current_character_lease(),
                )
                .map_err(|_| ())?;
            drop(runtime);
            source.item_fence = Some(fence);
            pending.source.item_fence = Some(fence);
            if *channel_entry_started && source.first_entry == FirstEntryOutcome::RefusedUnavailable
            {
                let repaired = self
                    .host
                    .finish_channel_entry(source, request)
                    .await
                    .map_err(|_| ())?;
                pending.source = repaired;
                return Ok(repaired);
            }
            return Ok(AdmittedSession {
                continuity: if ended.game_session_id == source.game_session_id {
                    ended.continuity
                } else {
                    source.continuity
                },
                ..source
            });
        }
        match (&mut pending.house, current.session_state()) {
            (Some(house), GameSessionState::Terminal)
                if !matches!(house.stage, HouseJoinStage::Prepared) =>
            {
                self.reconcile_unpublished_house(
                    source,
                    house,
                    ended,
                    current.current_character_lease(),
                )
                .await
            }
            _ => Ok(ended),
        }
    }

    #[allow(clippy::result_unit_err)]
    pub async fn reconcile_unpublished_house(
        &self,
        source: AdmittedSession,
        pending: &mut PendingHouseJoin,
        ended: AdmittedSession,
        source_lease: CharacterLease,
    ) -> Result<AdmittedSession, ()> {
        let request = &pending.request;
        let destination = GameSessionId::decode(&request.ack.session).map_err(|_| ())?;
        let inactive = AdmittedSession {
            runtime_actor: None,
            ..ended
        };
        let actor = source.runtime_actor.ok_or(())?;
        let controller = source.controller.ok_or(())?;
        let store = FreshAdmissionStore::from_root(self.root.clone());
        if let HouseJoinStage::PlacementRefused(fence) = pending.stage {
            return self
                .host
                .release_refused_house_placement(source, inactive, actor, fence)
                .await;
        }
        let current = store.current_session(destination).await.map_err(|_| ())?;
        if current.current_transport() != Some(request.transport)
            || current.session_state() != GameSessionState::Active
        {
            // An independently advanced controller owns any further recovery.
            self.release_premium(controller.account_id, source.game_session_id);
            return Ok(inactive);
        }
        let receipt = self
            .root
            .house_transfer_recovery(destination)
            .await
            .map_err(|_| ())?
            .ok_or(())?;
        let mut expected = request.ack.clone();
        // The House transaction resolves its actual scope generation under lock.
        expected.scope_generation = receipt.ack.scope_generation;
        let fence =
            oteryn_gameplay_dispatch_core::gameplay_transport::item_fence_of(current).ok_or(())?;
        if receipt.ack != expected
            || receipt.source != source.game_session_id
            || receipt.command != request.command
            || !receipt.admission_restore
            || receipt.started
            || controller.account_id != receipt.account
            || fence.game_session_id != destination
            || fence.character_id != request.fence.character_id
            || fence.character_lease_generation != expected.lease_generation
            || fence.connection_generation.get() != expected.connection_generation
            || fence.scope_ownership_generation.get() != expected.scope_generation
            || fence.runtime_scope != pending.placement.scope
        {
            return Err(());
        }
        self.reserve_precondition().await.map_err(|_| ())?;
        let mut placement = pending.placement.clone();
        placement.generation = fence.scope_ownership_generation;
        let mut record = request.last_position;
        record.cell = crate::durability::character_last_position::LastPositionCell {
            x: placement.position.x,
            y: placement.position.y,
            floor: placement.position.floor,
        };
        let placement = SavedHousePlacement {
            source: source.game_session_id,
            source_lease,
            actor,
            house: placement,
            record,
        };
        if !self
            .host
            .place_saved_house(fence, &request.house, &placement)
            .await
            .map_err(|_| ())?
        {
            pending.stage = HouseJoinStage::PlacementRefused(fence);
            // The next pass uses the same exact fence even if terminal release loses its ACK.
            return self
                .host
                .release_refused_house_placement(source, inactive, actor, fence)
                .await;
        }
        let admitted = AdmittedSession {
            game_session_id: destination,
            first_entry: FirstEntryOutcome::Positioned,
            item_fence: Some(fence),
            continuity: SessionContinuity {
                house_input_pending: Some(true),
                ..source.continuity
            },
            ..source
        };
        Ok(if ended.game_session_id == destination {
            ended
        } else {
            match &pending.stage {
                HouseJoinStage::Committed(known) => **known,
                _ => admitted,
            }
        })
    }
}
