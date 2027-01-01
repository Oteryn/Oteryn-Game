//! A bounded current House floor read retained through the native movement turn.
//! The same Character -> Guild -> House -> house-items locks as native placement
//! protect missing-row collision checks. A published step may release its
//! original native entry reservation through the existing handoff owner.
use super::super::character_equipment::EquipmentSnapshot;
use super::*;
use crate::durability::db::pass_locks::PassKeys;

#[derive(Debug, Clone)]
pub struct HouseStepReadRequest {
    pub fence: CurrentCharacterItemFence,
    pub origin_channel: [u8; 16],
    pub house: HouseId,
    pub content_digest: [u8; 32],
    pub bundle: Option<[u8; 32]>,
}

/// Access to doors of the exact House whose property is locked for this turn.
#[derive(Debug)]
pub struct HouseDoorAccess {
    all_doors: bool,
    lists: Vec<String>,
}

impl HouseDoorAccess {
    pub fn permits(&self, x: u16, y: u16, floor: i8) -> bool {
        use oteryn_gameplay_housing::house_management::HouseManagementList;
        self.all_doors
            || (HouseManagementList::Door { x, y, floor })
                .key()
                .is_some_and(|key| self.lists.iter().any(|list| list == &key))
    }
}

pub(in crate::durability) async fn read_house_door_access(
    tx: &mut Transaction<'_, Postgres>,
    house: &HouseId,
    fence: &CurrentCharacterItemFence,
) -> DbResult<HouseDoorAccess> {
    let (all_doors, lists) = sqlx::query_as(
        "SELECT all_doors,lists FROM game_house_door_access(encode($1,'hex')::uuid,$2,encode($3,'hex')::uuid)",
    )
    .bind(house.world_id().as_bytes().as_slice())
    .bind(house.house_key())
    .bind(fence.character_id.as_bytes().as_slice())
    .fetch_one(&mut **tx)
    .await?;
    Ok(HouseDoorAccess { all_doors, lists })
}

#[derive(Debug)]
pub struct HouseStepSnapshot {
    pub door_access: HouseDoorAccess,
    pub interior: HouseInteriorSnapshot,
    pub equipment: EquipmentSnapshot,
    pub imbuements: Vec<super::super::imbuement::EquippedImbuement>,
    pub hirelings: Vec<super::super::house_hireling::HirelingSnapshot>,
    pub released_solids: Vec<u64>,
}

impl DurabilityRoot {
    /// Publish a hireling projection while the current House access and
    /// placement locks still protect the read. The callback must never wait.
    pub async fn with_house_hireling_read<T, F>(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        node: &NodeIncarnationProof,
        fence: CurrentCharacterItemFence,
        origin_channel: [u8; 16],
        publish: F,
    ) -> DbResult<T>
    where
        T: Send,
        F: FnOnce(Vec<super::super::house_hireling::HirelingSnapshot>) -> DbResult<T> + Send,
    {
        let recovery = authority
            .record_for(self)
            .map_err(|_| DurabilityError::InvalidStoredState)?;
        let node = node.clone();
        let mut context = (Some(publish), None);
        let read = self
            .issue_owned_pass_in_turn(PassKeys::of_character(fence.character_id))
            .await?
            .run_with_context(&mut context, move |holder, deadline, (publish, result)| {
                Box::pin(async move {
                    let mut tx = begin_semantic_transaction(holder, deadline).await?;
                    assert_recovery_fence(&mut tx, &recovery).await?;
                    lock_admission_relations(&mut tx).await?;
                    if !super::super::house_hireling::fence::assert_house_inventory_fence(
                        &mut tx,
                        &node,
                        &fence,
                        origin_channel,
                    )
                    .await?
                    {
                        return Err(DurabilityError::CommitRejected);
                    }
                    let snapshots =
                        super::super::house_hireling::read_house_hirelings_in_transaction(
                            &mut tx, &fence,
                        )
                        .await?;
                    *result = Some(publish.take().ok_or(DurabilityError::Unavailable)?(
                        snapshots,
                    )?);
                    super::super::db::commit_semantic_read(tx, deadline).await
                })
            })
            .await;
        // The cleanup has no durable writes and cannot undo native publication.
        context
            .1
            .map_or_else(|| read.and(Err(DurabilityError::Unavailable)), Ok)
    }

    /// `operation` is synchronous while all native current-read locks remain
    /// held. The borrowed owner keeps a published result independently of SQL
    /// cleanup: an unavailable COMMIT cannot undo a native actor step. A true
    /// result means a step was published; only then attempt its entry release.
    pub async fn with_house_step_read<C, F>(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        node: &NodeIncarnationProof,
        request: HouseStepReadRequest,
        owner: &mut C,
        operation: F,
    ) -> DbResult<()>
    where
        C: Send,
        F: FnOnce(HouseStepSnapshot, &mut C) -> bool + Send + 'static,
    {
        self.house_step_read(authority, node, request, owner, operation, true)
            .await
            .map(drop)
    }

    /// A live step yields the holder on House-item contention, before retrying.
    /// Otherwise the waiting transaction would keep the admission relations
    /// locked and block an unrelated Channel step that needs a session read.
    pub async fn try_house_step_read<C, F>(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        node: &NodeIncarnationProof,
        request: HouseStepReadRequest,
        owner: &mut C,
        operation: F,
    ) -> DbResult<bool>
    where
        C: Send,
        F: FnOnce(HouseStepSnapshot, &mut C) -> bool + Send + 'static,
    {
        self.house_step_read(authority, node, request, owner, operation, false)
            .await
    }

    async fn house_step_read<C, F>(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        node: &NodeIncarnationProof,
        request: HouseStepReadRequest,
        owner: &mut C,
        operation: F,
        wait_for_items: bool,
    ) -> DbResult<bool>
    where
        C: Send,
        F: FnOnce(HouseStepSnapshot, &mut C) -> bool + Send + 'static,
    {
        if request.house.runtime_scope()? != request.fence.runtime_scope {
            return Err(DurabilityError::Unavailable);
        }
        let recovery = authority
            .record_for(self)
            .map_err(|_| DurabilityError::Unavailable)?;
        let node = node.clone();
        self.issue_semantic_pass_in_turn().await?.run_with_context(owner, move |holder, deadline, owner| {
            Box::pin(async move {
                let mut tx = begin_semantic_transaction(holder, deadline).await?;
                assert_recovery_fence(&mut tx, &recovery).await?;
                lock_admission_relations(&mut tx).await?;
                let world = request.house.world_id();
                let house = request.house.house_key();
                // Current Content -> Character -> Guild -> House -> Items,
                // matching native placement even for a refused foreign item.
                sqlx::query("SELECT pg_advisory_xact_lock_shared(hashtextextended('oteryn:content-activation:' || encode($1::bytea,'hex')::uuid::text || ':' || encode($2::bytea,'hex')::uuid::text,0))")
                    .bind(world.as_bytes().as_slice()).bind(request.origin_channel.as_slice())
                    .execute(&mut *tx).await?;
                if !super::super::house_hireling::fence::assert_house_inventory_fence(
                    &mut tx, &node, &request.fence, request.origin_channel,
                ).await? { return Err(DurabilityError::CommitRejected); }
                // The shared named-House fence above holds the native Guild
                // and property/access locks. Compose only the existing item
                // placement lock; there is no second House ACL authority.
                if wait_for_items {
                    sqlx::query("SELECT pg_advisory_xact_lock(hashtextextended('oteryn:house-items:'||encode($1,'hex')::uuid::text||':'||$2,0))")
                        .bind(world.as_bytes().as_slice()).bind(house).execute(&mut *tx).await?;
                } else {
                    let locked: bool = sqlx::query_scalar("SELECT pg_try_advisory_xact_lock(hashtextextended('oteryn:house-items:'||encode($1,'hex')::uuid::text||':'||$2,0))")
                        .bind(world.as_bytes().as_slice()).bind(house).fetch_one(&mut *tx).await?;
                    if !locked {
                        super::super::db::commit_semantic_read(tx, deadline).await?;
                        return Ok(false);
                    }
                }
                let equipment = super::super::character_equipment::read_house_equipment_in_transaction(
                    &mut tx, &node, &request.fence, request.origin_channel, request.content_digest,
                ).await.map_err(|_| DurabilityError::Unavailable)?;
                let imbuements = super::super::imbuement::read_worn_in_transaction(
                    &mut tx, request.fence.character_id, world,
                ).await?;
                let interior = load_house_interior_in_transaction(&mut tx, &request.house,
                    request.fence.scope_ownership_generation.get(), &node).await
                    .map_err(|_| DurabilityError::Unavailable)?;
                let hirelings = super::super::house_hireling::read_house_hirelings_in_transaction(
                    &mut tx, &request.fence,
                ).await?;
                let Some(released_solids) = super::super::house_base_decorations::read_house_released_solids(
                    &mut tx, &node, request.fence, &request.house, request.bundle, wait_for_items,
                ).await? else {
                    super::super::db::commit_semantic_read(tx, deadline).await?;
                    return Ok(false);
                };
                let door_access = read_house_door_access(&mut tx, &request.house, &request.fence).await?;
                if operation(HouseStepSnapshot { door_access, interior, equipment, imbuements, hirelings, released_solids }, owner) {
                    release_placed_entry(&mut tx, &node, &request.fence).await?;
                }
                // A failed or unknown cleanup may retain the reservation for
                // retry; it cannot undo an already published native step.
                commit_semantic_transaction(tx, deadline).await?;
                Ok(true)
            })
        }).await
    }
}

async fn release_placed_entry(
    tx: &mut Transaction<'_, Postgres>,
    node: &NodeIncarnationProof,
    fence: &CurrentCharacterItemFence,
) -> DbResult<()> {
    use super::super::house_scope_handoff::{
        HouseReleaseOutcome, release_house_entry_tile_in_transaction,
    };
    // The full current House fence and native property locks are still held.
    // A released handoff needs no further writes on subsequent movement turns.
    let Some(row) = sqlx::query(
        "SELECT uuid_send(handoff_id) AS id, \
        floor(extract(epoch FROM clock_timestamp()))::bigint AS now \
        FROM game_house_scope_handoffs WHERE destination_game_session_id=encode($1,'hex')::uuid \
          AND character_id=encode($2,'hex')::uuid AND state=2",
    )
    .bind(fence.game_session_id.as_bytes().as_slice())
    .bind(fence.character_id.as_bytes().as_slice())
    .fetch_optional(&mut **tx)
    .await?
    else {
        return Ok(());
    };
    let id: [u8; 16] = row
        .try_get::<Vec<u8>, _>("id")?
        .try_into()
        .map_err(|_| DurabilityError::InvalidStoredState)?;
    match release_house_entry_tile_in_transaction(tx, node, id, row.try_get("now")?)
        .await
        .map_err(|_| DurabilityError::Unavailable)?
    {
        HouseReleaseOutcome::Released(_)
        | HouseReleaseOutcome::Replayed(_)
        | HouseReleaseOutcome::NotPlaced => Ok(()),
        _ => Err(DurabilityError::InvalidStoredState),
    }
}

#[test]
fn house_door_access_requires_the_exact_floor_and_coordinates() {
    let guest = HouseDoorAccess {
        all_doors: false,
        lists: vec!["door:32309:32804:-7".into()],
    };
    assert!(guest.permits(32309, 32804, -7));
    assert!(!guest.permits(32309, 32804, -8));
    assert!(!guest.permits(32310, 32804, -7));
    assert!(!guest.permits(32309, 32805, -7));
    let owner = HouseDoorAccess {
        all_doors: true,
        lists: Vec::new(),
    };
    assert!(owner.permits(32310, 32804, -7));
}
