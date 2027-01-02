//! One item between an opened container on the Ground and the containers of the Character
//! (migration 5343), as `house` does it for the containers of a named House.
use super::*;

/// A Ground root and the containers between it and an item (0 for the root itself).
type GroundRoot = ([u8; 16], i32);

/// The locked Ground roots of one move, and the cell of the Character.
pub(super) struct GroundContainers<'a> {
    actor: &'a [u8],
    pub(super) source: Option<GroundRoot>,
    pub(super) destination: Option<GroundRoot>,
}

async fn root(
    tx: &mut Transaction<'_, Postgres>,
    item: [u8; 16],
) -> LoopResult<Option<GroundRoot>> {
    let row = sqlx::query(
        "SELECT root::text AS root, depth FROM game_ground_container_root(encode($1,'hex')::uuid)",
    )
    .bind(item.as_slice())
    .fetch_optional(&mut **tx)
    .await?;
    row.map(|row| Ok((uuid_text(row.try_get("root")?)?, row.try_get("depth")?)))
        .transpose()
}

/// Locks the root of each container on the Ground before the moved item, as a pickup of the root
/// does, then reads the containers again: a root that left the Ground is `Stale`. `at` is the cell
/// of the Character under the pins of its map view.
pub(super) async fn lock<'a>(
    tx: &mut Transaction<'_, Postgres>,
    fence: &CurrentCharacterItemFence,
    request: &LoopMoveRequest,
    at: &'a LoopGround,
) -> LoopResult<GroundContainers<'a>> {
    let parent = match request.destination {
        LoopDestination::Container(parent) => Some(parent),
        LoopDestination::MainBackpack => None,
        LoopDestination::Ground(_) => return refuse(LoopMoveRefusal::NotSupported),
    };
    let source = root(tx, request.item)
        .await?
        .filter(|(_, depth)| *depth > 0);
    let destination = match parent {
        Some(parent) => root(tx, parent).await?,
        None => None,
    };
    let roots: std::collections::BTreeSet<_> = source
        .iter()
        .chain(destination.iter())
        .map(|(root, _)| *root)
        .collect();
    if roots.is_empty() || request.pickup_cell.is_some() {
        return refuse(LoopMoveRefusal::Stale);
    }
    let world = *fence.runtime_scope.world_id().as_bytes();
    let (scope_kind, channel, instance) = ground_scope_columns(fence.runtime_scope);
    for root in roots {
        if lock_live_item(tx, root, world).await?.is_none() {
            return refuse(LoopMoveRefusal::Stale);
        }
        // The same pins under which the container view shows its contents.
        let current: bool = sqlx::query_scalar(
            "SELECT EXISTS(SELECT 1 FROM game_item_ground_locations g \
              WHERE g.item_instance_id=encode($1,'hex')::uuid AND g.world_id=encode($2,'hex')::uuid \
                AND g.scope_kind=$3 AND g.channel_id IS NOT DISTINCT FROM encode($4,'hex')::uuid \
                AND g.instance_id IS NOT DISTINCT FROM encode($5,'hex')::uuid \
                AND g.runtime_scope_ownership_generation=$6::text::numeric(20,0) \
                AND (g.map_revision,g.content_revision,g.native_room_placement_context)=($7,$8,$9))",
        )
        .bind(root.as_slice())
        .bind(world.as_slice())
        .bind(scope_kind)
        .bind(channel.map(|id| id.to_vec()))
        .bind(instance.map(|id| id.to_vec()))
        .bind(fence.scope_ownership_generation.get().to_string())
        .bind(&at.map_revision)
        .bind(&at.content_revision)
        .bind(&at.placement_context)
        .fetch_one(&mut **tx)
        .await?;
        if !current {
            return refuse(LoopMoveRefusal::Stale);
        }
    }
    let destination_now = match parent {
        Some(parent) => root(tx, parent).await?,
        None => None,
    };
    if root(tx, request.item)
        .await?
        .filter(|(_, depth)| *depth > 0)
        != source
        || destination_now != destination
    {
        return refuse(LoopMoveRefusal::Stale);
    }
    Ok(GroundContainers {
        actor: &at.spatial_position,
        source,
        destination,
    })
}

/// The proof of the receipt's Ground roots, which its lines need. It checks scope and reach.
pub(super) async fn prepare(
    tx: &mut Transaction<'_, Postgres>,
    containers: &GroundContainers<'_>,
    transaction: [u8; 16],
) -> LoopResult<()> {
    sqlx::query(
        "SELECT game_ground_container_loop_prepare(encode($1,'hex')::uuid,encode($2,'hex')::uuid,\
         encode($3,'hex')::uuid,$4)",
    )
    .bind(transaction.as_slice())
    .bind(containers.source.map(|(root, _)| root.to_vec()))
    .bind(containers.destination.map(|(root, _)| root.to_vec()))
    .bind(containers.actor)
    .execute(&mut **tx)
    .await?;
    Ok(())
}

impl DurabilityRoot {
    /// The Ground root over the item and over the destination container of a move. A hint: the
    /// writer locks and reads them again.
    pub async fn read_ground_container_roots(
        &self,
        recovery: &ReconciledCharacterAuthority<'_, '_>,
        item: [u8; 16],
        container: Option<[u8; 16]>,
    ) -> Result<[Option<[u8; 16]>; 2], DurabilityError> {
        let record = recovery
            .record_for(self)
            .map_err(|_| DurabilityError::Unavailable)?;
        self.run_look_in_turn(record, move |tx| {
            Box::pin(async move {
                let read: LoopResult<_> = async {
                    let source = root(tx, item).await?.filter(|(_, depth)| *depth > 0);
                    let destination = match container {
                        Some(container) => root(tx, container).await?,
                        None => None,
                    };
                    Ok([source, destination].map(|root| root.map(|(root, _)| root)))
                }
                .await;
                match read {
                    Ok(roots) => Ok(roots),
                    Err(LoopError::Durability(error)) => Err(error),
                    Err(LoopError::Database(error)) => Err(error.into()),
                    Err(LoopError::Refused(_)) => Ok([None, None]),
                }
            })
        })
        .await
    }

    /// [`Self::commit_item_loop_move`] of an item between a container on the Ground and a carried
    /// one, or between two on the Ground. `at` is the cell of the Character under the pins of its
    /// map view. The caller holds the Channel lane since it saw the container on the Ground.
    pub async fn commit_ground_container_item_loop_move<C: ItemLoopContent>(
        &self,
        permit: &SpellLanePermit,
        recovery: &ReconciledCharacterAuthority<'_, '_>,
        node: &NodeIncarnationProof,
        (fence, command): (&CurrentCharacterItemFence, CommandRef),
        content: &C,
        (request, slot, at): (LoopMoveRequest, Option<u32>, &LoopGround),
    ) -> Result<Result<LoopMoveReceipt, LoopMoveRefusal>, DurabilityError> {
        self.commit_loop_with_source(
            Some(permit),
            recovery,
            node,
            fence,
            command,
            content,
            request,
            None,
            None,
            slot,
            &[],
            None,
            None,
            None,
            Some(at),
            None,
        )
        .await
    }
}
