//! Move items from a corpse into the main backpack or a bag. A leaf: the unit-test archive mounts it
//! without the quest scenarios that also use it.
use super::fixture::debug;
use super::{ComposedFreshAdmission, TestResult};

// Direct connections have no node maintenance task. Service demand from a
// bounded pass that retired its holder before the next fixture pass.
pub(super) async fn maintain_ready(owner: &ComposedFreshAdmission<'_, '_, '_>) -> TestResult {
    if owner.root.has_ready_demand() {
        owner.root.maintain_ready_once().await.map_err(debug)?;
    }
    Ok(())
}

pub(super) async fn collect_loot(
    owner: &super::ComposedFreshAdmission<'_, '_, '_>,
    admitted: &super::AdmittedSession,
    h: &super::fixture::Harness,
    corpse: [u8; 16],
    item: &str,
    command: u64,
) -> TestResult<i64> {
    use super::fixture::debug;
    use crate::durability::{
        item_mint::TypedDefinitionRef,
        item_transfer::{ItemTransferDestination, ItemTransferRequest},
    };
    use crate::gameplay_transport::item_ref_admission::{NativeItemWeights, generation_item_facts};

    let (raw, quantity): (Vec<u8>, i64) = sqlx::query_as(
        "SELECT uuid_send(i.item_instance_id),i.quantity::bigint          FROM game_item_corpse_container_entries e JOIN game_item_instances i USING(item_instance_id)          WHERE e.parent_item_instance_id=encode($1,'hex')::uuid AND i.definition_production_key=$2          AND i.lifecycle=1 ORDER BY e.placement_ordinal LIMIT 1",
    )
    .bind(corpse.as_slice())
    .bind(item)
    .fetch_one(&h.pool)
    .await?;
    let native = owner
        .active_generation
        .and_then(|generation| generation.native_gameplay())
        .ok_or("native gameplay for quest loot")?;
    let fence = owner
        .current_quest_fence(admitted.game_session_id)
        .await
        .map_err(|_| "quest loot fence")?
        .ok_or("quest loot session")?
        .item_fence();
    let definition = |key: &str| TypedDefinitionRef {
        family: "Item".into(),
        production_key: key.into(),
        revision_ref: "definition-r1".into(),
    };
    let weights = NativeItemWeights(native);
    maintain_ready(owner).await?;
    let mut candidate = owner
        .root
        .freeze_item_transfer(
            owner.character,
            owner.holder,
            fence,
            ItemTransferRequest {
                weight_generation_digest: native.source_digest(),
                command: crate::foundation::CommandRef::new(
                    admitted.game_session_id,
                    crate::foundation::CommandId::new(command).map_err(debug)?,
                ),
                source_item_instance_id: raw.try_into().map_err(|_| "corpse item UUID")?,
                destination: ItemTransferDestination::MainBackpack,
                item: generation_item_facts(native, &definition(item)).map_err(debug)?,
                backpack: Some(
                    generation_item_facts(native, &definition("oteryn:item.tibia.i2854"))
                        .map_err(debug)?,
                ),
                content_revision: "content-1".into(),
                ruleset_revision: "ruleset-1".into(),
                sim_revision: "sim-1".into(),
            },
            &weights,
        )
        .await
        .map_err(debug)?;
    maintain_ready(owner).await?;
    let permit = owner
        .optional_spell_lane_permit()
        .await
        .ok_or("quest loot item lane")?;
    owner
        .root
        .commit_item_transfer(
            &permit,
            owner.character,
            owner.holder,
            fence,
            &mut candidate,
            &weights,
        )
        .await
        .map_err(debug)?;
    Ok(quantity)
}

pub(super) async fn into_bag(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &super::AdmittedSession,
    item: [u8; 16],
    bag: [u8; 16],
    ordinal: u64,
) -> TestResult {
    let fence = owner
        .current_quest_fence(admitted.game_session_id)
        .await
        .map_err(|_| "fence")?
        .ok_or("fence")?;
    let permit = owner.optional_spell_lane_permit().await.ok_or("permit")?;
    let native = owner
        .active_generation
        .and_then(|g| g.native_gameplay())
        .ok_or("native")?;
    let result = owner
        .root
        .commit_item_loop_move(
            &permit,
            owner.character,
            owner.holder,
            &fence.item_fence(),
            crate::foundation::CommandRef::new(
                admitted.game_session_id,
                crate::foundation::CommandId::new(ordinal).map_err(debug)?,
            ),
            &crate::gameplay_transport::item_ref_admission::NativeItemWeights(native),
            crate::durability::item_loop_move::LoopMoveRequest {
                item,
                count: None,
                pickup_cell: None,
                destination: crate::durability::item_loop_move::LoopDestination::Container(bag),
            },
        )
        .await
        .map_err(debug)?;
    assert!(result.is_ok(), "move into closed bag: {result:?}");
    Ok(())
}
