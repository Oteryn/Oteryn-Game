//! Q16: fresh authenticated admission restores the existing LastPosition through
//! the native House handoff, with explicit admission provenance (no client command).
use super::super::character_last_position::{
    LastPositionCell, StoredLastPosition, load_scoped_last_position,
};
use super::super::house_interior::{
    HouseDoorAccess, HouseInteriorSnapshot, load_house_interior_in_transaction,
    read_house_door_access,
};
use super::*;

/// CHAR-POSITION-0 §3.3: the placement fallback stays within this distance of the saved tile.
const SAVED_HOUSE_TILE_DISTANCE: u32 = 3;

#[derive(Debug)]
pub struct HouseAdmissionRead {
    pub door_access: HouseDoorAccess,
    pub interior: HouseInteriorSnapshot,
    pub hirelings: Vec<super::super::house_hireling::HirelingSnapshot>,
    pub released_solids: Vec<u64>,
}

impl DurabilityRoot {
    /// The callback proves current content and collision while the native House
    /// item/ACL locks and the caller's runtime owner remain held. False rolls
    /// back the handoff; uncertain COMMIT keeps recovery on the existing receipt.
    /// The requested tile is the saved one or one within the placement fallback's
    /// distance of it. `Refused` is the House's own answer for that tile.
    #[allow(
        clippy::too_many_arguments,
        reason = "the existing transfer plus exact saved predecessor and borrowed placement owner"
    )]
    pub async fn commit_saved_house_admission<C, F>(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        node: &NodeIncarnationProof,
        mut request: HouseTransferRequest,
        mut saved: ScopedLastPosition,
        bundle: Option<[u8; 32]>,
        capabilities: CurrentCapabilityCheck,
        owner: &mut C,
        validate: F,
    ) -> Result<HouseTransferOutcome, DurabilityError>
    where
        C: Send,
        F: FnOnce(HouseAdmissionRead, &mut C) -> bool + Send + 'static,
    {
        let Some(house) = &saved.house else {
            return Err(DurabilityError::Unavailable);
        };
        let stood = saved.position.record.cell;
        let placed = LastPositionCell {
            x: request.ack.position[0],
            y: request.ack.position[1],
            floor: i16::try_from(request.ack.position[2])
                .map_err(|_| DurabilityError::Unavailable)?,
        };
        if request.command != 0
            || request.ack.house.as_deref() != Some(house.house.house_key())
            || request.house != house.house
            || request.origin != house.origin_channel
            || request.last_position.cell != house.origin
            || request.last_position.world_id != saved.position.record.world_id
            || placed.floor != stood.floor
            || placed.x.abs_diff(stood.x) > SAVED_HOUSE_TILE_DISTANCE
            || placed.y.abs_diff(stood.y) > SAVED_HOUSE_TILE_DISTANCE
        {
            return Err(DurabilityError::Unavailable);
        }
        let recovery = authority
            .record_for(self)
            .map_err(|_| DurabilityError::Unavailable)?;
        let node = node.clone();
        let root = self.clone();
        let join_deadline = super::super::db::holder_deadline();
        let pass = self
            .issue_semantic_pass_in_turn()
            .await?
            .extended_to_join(join_deadline);
        pass.run_with_context(owner, move |holder, deadline, owner| {
            Box::pin(async move {
                let mut tx = begin_semantic_transaction(holder, deadline).await?;
                assert_recovery_fence(&mut tx, &recovery).await?;
                lock_admission_relations(&mut tx).await?;
                if !prove_current_incarnation(&mut tx, &node).await? { return Err(DurabilityError::Unavailable); }
                // Native Content -> Character -> Guild -> House -> Items order.
                sqlx::query("SELECT pg_advisory_xact_lock_shared(hashtextextended('oteryn:content-activation:'||encode($1,'hex')::uuid::text||':'||encode($2,'hex')::uuid::text,0))")
                    .bind(request.house.world_id().as_bytes().as_slice()).bind(request.origin.as_bytes().as_slice())
                    .execute(&mut *tx).await?;
                if load_scoped_last_position(&mut tx, request.fence.character_id).await? != Some(saved.clone()) {
                    return Err(DurabilityError::Unavailable);
                }
                if let Some(refusal) = prepare(&mut tx, &node, &mut request).await? {
                    return Ok(HouseTransferOutcome::Refused(refusal));
                }
                if placed != stood {
                    let key = saved.position.key;
                    // 0722 accepts a row of this admission's own lease only as bed
                    // regeneration wrote it, so that row cannot name another tile.
                    if key.character_lease_generation >= request.fence.character_lease_generation {
                        return Err(DurabilityError::Unavailable);
                    }
                    // The receipt restores the saved row, so the row moves with it: the next
                    // write of its own order key, in this same transaction.
                    saved.position = StoredLastPosition {
                        record: LastPositionRecord { cell: placed, ..request.last_position },
                        key: LastPositionKey {
                            write_sequence: key.write_sequence.checked_add(1)
                                .ok_or(DurabilityError::InvalidStoredState)?,
                            ..key
                        },
                    };
                    if upsert_scoped_last_position(
                        &mut tx, request.fence.character_id.as_bytes(), saved.position.key,
                        &saved.position.record, saved.house.as_ref(),
                    ).await? != LastPositionWrite::Written {
                        return Err(DurabilityError::Unavailable);
                    }
                }
                let payload = encode_house_transfer_ack(&request.ack).map_err(|_| DurabilityError::Unavailable)?;
                // 0703 verifies the committed fresh receipt and exact old LastPosition key
                // in addition to every original 0215 source/assignment/admission guard.
                apply(&mut tx, &root, &node, &request, &payload, &capabilities, Some(&saved)).await?;
                let fence = CurrentCharacterItemFence {
                    game_session_id: GameSessionId::decode(&request.ack.session).map_err(|_| DurabilityError::InvalidStoredState)?,
                    connection_generation: crate::foundation::ConnectionGeneration::new(1).map_err(|_| DurabilityError::InvalidStoredState)?,
                    character_lease_generation: request.ack.lease_generation,
                    runtime_scope: request.house.runtime_scope()?,
                    scope_ownership_generation: crate::foundation::ScopeOwnershipGeneration::new(request.ack.scope_generation).map_err(|_| DurabilityError::InvalidStoredState)?,
                    character_id: request.fence.character_id,
                };
                if !super::super::house_hireling::fence::assert_house_inventory_fence(
                    &mut tx, &node, &fence, *request.origin.as_bytes(),
                ).await? { return Err(DurabilityError::Unavailable); }
                sqlx::query("SELECT pg_advisory_xact_lock(hashtextextended('oteryn:house-items:'||encode($1,'hex')::uuid::text||':'||$2,0))")
                    .bind(request.house.world_id().as_bytes().as_slice()).bind(request.house.house_key()).execute(&mut *tx).await?;
                // The original equipment read independently proves the active content pin.
                super::super::character_equipment::read_house_equipment_in_transaction(
                    &mut tx, &node, &fence, *request.origin.as_bytes(), request.last_position.server_artifact_digest,
                ).await.map_err(|_| DurabilityError::Unavailable)?;
                let interior = load_house_interior_in_transaction(&mut tx, &request.house,
                    request.ack.scope_generation, &node).await.map_err(|_| DurabilityError::Unavailable)?;
                let hirelings = super::super::house_hireling::read_house_hirelings_in_transaction(&mut tx, &fence).await?;
                let released_solids = super::super::house_base_decorations::read_house_released_solids(
                    &mut tx, &node, fence, &request.house, bundle, true,
                ).await?.ok_or(DurabilityError::Unavailable)?;
                let door_access = read_house_door_access(&mut tx, &request.house, &fence).await?;
                if !validate(HouseAdmissionRead { door_access, interior, hirelings, released_solids }, owner) {
                    return Err(DurabilityError::Unavailable);
                }
                commit_semantic_transaction(tx, deadline).await?;
                Ok(HouseTransferOutcome::Committed(request.ack, payload))
            })
        }).await
    }
}
