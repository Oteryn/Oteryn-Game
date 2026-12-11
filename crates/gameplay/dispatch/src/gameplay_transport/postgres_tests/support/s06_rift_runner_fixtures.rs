use super::fixture::{Harness, debug};
use super::{AdmittedSession, ComposedFreshAdmission, TestResult};
use crate::gameplay_transport::connection::FreshAdmissionAuthority;
use oteryn_gameplay_quests::quest::world_callbacks::{Offering, Position};
use oteryn_protocol_oteryn::world_object::{UseDisposition, UseIntent, UseTarget, encode_item_use_intent};

const ITEM: &str = "oteryn:item.tibia.i22865";
const MOUNT: &str = "oteryn:content.mount.rift_runner";
const REWARD: &str = "oteryn:quest-reward/ferumbras-rift-runner";

#[derive(Clone, Copy)]
pub(super) enum ScrollUse {
    Inventory,
    Shortcut,
}

pub(super) async fn before(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    h: &Harness,
) -> TestResult {
    let fence = owner
        .current_quest_fence(admitted.game_session_id)
        .await
        .map_err(|()| "fence")?
        .ok_or("fence")?;
    super::quest_world_callbacks_fixtures::input_item(
        owner,
        fence.item_fence(),
        &Offering {
            position: Position { x: 33275, y: 32390, floor: -8 },
            item: ITEM.into(),
            count: 1,
        },
        19265,
        true,
    )
    .await?;
    assert_eq!(use_scroll(owner, admitted).await?, UseDisposition::Rejected);
    assert_eq!(receipt_count(h).await?, 0);
    Ok(())
}

pub(super) async fn after(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    h: &Harness,
    route: ScrollUse,
) -> TestResult {
    let fence = owner
        .current_quest_fence(admitted.game_session_id)
        .await
        .map_err(|()| "fence")?
        .ok_or("fence")?;
    let character = fence.character_id.as_bytes().as_slice();
    let scroll: sqlx::types::Uuid = sqlx::query_scalar(
        "SELECT i.item_instance_id FROM game_item_container_entries e
         JOIN game_item_instances i USING(item_instance_id)
         WHERE e.character_id=encode($1,'hex')::uuid
           AND i.lifecycle=1 AND i.definition_production_key=$2",
    )
    .bind(character)
    .bind(ITEM)
    .fetch_one(&h.pool)
    .await?;

    match route {
        ScrollUse::Inventory => {
            assert_eq!(use_scroll(owner, admitted).await?, UseDisposition::Committed);
            assert_eq!(use_scroll(owner, admitted).await?, UseDisposition::Rejected);
        }
        ScrollUse::Shortcut => {
            // The chest scenario already filled the backpack, including empty bags.
            let bag: sqlx::types::Uuid = sqlx::query_scalar(
                "SELECT i.item_instance_id FROM game_item_container_entries e
                 JOIN game_item_instances i USING(item_instance_id)
                 WHERE e.character_id=encode($1,'hex')::uuid
                   AND i.lifecycle=1 AND i.definition_production_key='oteryn:item.tibia.i2854'
                   AND NOT EXISTS (
                       SELECT 1 FROM game_item_nested_entries n
                       WHERE n.parent_item_instance_id=i.item_instance_id
                   )
                 ORDER BY e.placement_ordinal LIMIT 1",
            )
            .bind(character)
            .fetch_one(&h.pool)
            .await?;
            super::qengine_rewards_fixtures::into_bag(
                owner,
                admitted,
                *scroll.as_bytes(),
                *bag.as_bytes(),
                19267,
            )
            .await?;

            assert_eq!(
                use_scroll_shortcut(owner, admitted).await?,
                UseDisposition::Committed
            );
            assert_eq!(
                use_scroll_shortcut(owner, admitted).await?,
                UseDisposition::Rejected
            );
        }
    }
    assert_eq!(receipt_count(h).await?, 1);
    let retained: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM game_quest_reward_sources s
         JOIN game_item_instances i ON i.item_instance_id=s.retained_detector
         WHERE s.transition_key=$1 AND i.definition_production_key=$2 AND i.lifecycle=1
         AND s.retained_detector=$3",
    )
    .bind(REWARD)
    .bind(ITEM)
    .bind(scroll)
    .fetch_one(&h.pool)
    .await?;
    assert_eq!(retained, 1);
    let observation = owner
        .appearance_observation(admitted.runtime_actor.ok_or("actor")?, admitted.game_session_id, vec![])
        .await
        .ok_or("appearance after Mysterious Scroll")?;
    assert!(observation.catalogue.mounts.iter().any(|mount| mount == MOUNT));
    Ok(())
}

async fn use_scroll(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
) -> TestResult<UseDisposition> {
    let reference = scroll_reference(owner)?;
    let payload = encode_item_use_intent(&UseIntent {
        target: UseTarget::Item(std::num::NonZeroU64::MIN),
        use_with: None,
        use_with_map_item: None,
        use_with_position: None,
    })
    .map_err(debug)?;
    let (next, disposition, _) = super::rust_lottery_fixtures::exchange(
        owner,
        *admitted,
        admitted.continuity.next_command_id,
        &payload,
        Some(reference),
        None,
    )
    .await?;
    *admitted = next;
    Ok(disposition)
}

fn scroll_reference(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
) -> TestResult<std::num::NonZeroU32> {
    owner
        .active_generation
        .and_then(|generation| generation.native_gameplay())
        .and_then(|native| native.item_index())
        .and_then(|index| index.definition_ref("Item", ITEM, "definition-r1"))
        .ok_or_else(|| "admitted Mysterious Scroll".into())
}

async fn use_scroll_shortcut(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
) -> TestResult<UseDisposition> {
    let reference = scroll_reference(owner)?;
    let payload = encode_item_use_intent(&UseIntent {
        target: UseTarget::ItemByDefinition(reference),
        use_with: None,
        use_with_map_item: None,
        use_with_position: None,
    })
    .map_err(debug)?;
    let reply = super::quest_world_callbacks_fixtures::wire(
        owner,
        admitted,
        admitted.continuity.next_command_id,
        oteryn_protocol_oteryn::world_object::COMMAND_TYPE_USE_INTENT,
        payload,
    )
    .await?;
    oteryn_protocol_oteryn::world_object::decode_use_result(&reply).map_err(debug)
}

async fn receipt_count(h: &Harness) -> TestResult<i64> {
    Ok(
        sqlx::query_scalar(
            "SELECT count(*) FROM game_quest_reward_sources WHERE transition_key=$1",
        )
        .bind(REWARD)
        .fetch_one(&h.pool)
        .await?,
    )
}
