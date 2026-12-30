//! Exercise the real addressed parcel after sender cooldown. The parent case
//! retries the same parcel with its ordinary contents after removing the box.
use super::*;

pub(super) async fn refuse(
    owner: &crate::gameplay_transport::ComposedFreshAdmission<'_, '_, '_>,
    admitted: crate::gameplay_transport::connection::AdmittedSession,
    pool: &sqlx::PgPool,
    parcel: [u8; 16],
    post: LoopMove,
) -> TestResult {
    use crate::bestiary_postgres_harness::id;
    let actor = admitted.runtime_actor.ok_or("sender")?;
    let fence = admitted.item_fence.ok_or("mail fence")?;
    let command = |command_id| UseCommand {
        game_session_id: admitted.game_session_id,
        command_id,
        item_fence: Some(fence),
    };
    let pies = id(243);
    let mut tx = pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role=replica")
        .execute(&mut *tx)
        .await?;
    sqlx::query("INSERT INTO game_item_instances(item_instance_id,world_id,definition_family,definition_production_key,definition_revision_ref,quantity,lifecycle,minted_transaction_id)
        VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,'Item','oteryn:item.tibia.i119','definition-r1',1,1,encode($3,'hex')::uuid)")
        .bind(pies.as_slice()).bind(fence.runtime_scope.world_id().as_bytes().as_slice()).bind(id(244).as_slice()).execute(&mut *tx).await?;
    sqlx::query("INSERT INTO game_item_container_entries(item_instance_id,world_id,character_id,parent_item_instance_id,placement_ordinal,placed_transaction_id)
        SELECT encode($1,'hex')::uuid,world_id,character_id,item_instance_id,98,encode($2,'hex')::uuid FROM game_item_container_slots WHERE character_id=encode($3,'hex')::uuid")
        .bind(pies.as_slice()).bind(id(245).as_slice()).bind(fence.character_id.as_bytes().as_slice()).execute(&mut *tx).await?;
    tx.commit().await?;
    let move_box = |target| LoopMove {
        item: ItemKey::Instance(pies),
        count: None,
        target,
        slot: None,
    };
    assert_eq!(
        owner
            .move_loop_item(
                actor,
                command(1601),
                move_box(LoopTarget::Container(ItemKey::Instance(parcel)))
            )
            .await,
        LoopMoveResult::Committed
    );
    let before = state(pool, parcel).await?;
    for number in [1602, 1602, 1603] {
        assert_eq!(
            owner
                .move_loop_item(actor, command(number), post)
                .await,
            LoopMoveResult::Refused(LoopMoveRefusal::Rejected)
        );
        assert_eq!(state(pool, parcel).await?, before);
        let nested:bool=sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM game_item_nested_entries WHERE item_instance_id=encode($1,'hex')::uuid AND parent_item_instance_id=encode($2,'hex')::uuid)")
            .bind(pies.as_slice()).bind(parcel.as_slice()).fetch_one(pool).await?;
        assert!(nested);
    }
    assert_eq!(
        owner
            .move_loop_item(actor, command(1604), move_box(LoopTarget::MainBackpack))
            .await,
        LoopMoveResult::Committed
    );
    Ok(())
}
