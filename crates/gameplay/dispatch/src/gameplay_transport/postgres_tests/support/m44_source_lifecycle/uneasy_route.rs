//! Fandom An Uneasy Alliance missions 1–2. The retained fragile wall is i2296.
//! Use the map owner's outdoor destruction, rope and stair handling.
use super::super::questpc8_authored_programmes_fixtures::{object_target, step};
use super::super::questpc8_mystery_geometry_fixtures::arrive;
use super::*;
use crate::map::overlay::TilePos;
use oteryn_protocol_oteryn::{
    world_object::{MapUseTarget, UseIntent, UseTarget, encode_item_use_intent},
    world_spatial::StepDirection,
};

const fn tile(x: u16, y: u16, z: i8) -> TilePos {
    TilePos { x, y, floor: -z }
}
async fn stand(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    a: &AdmittedSession,
    p: TilePos,
) -> TestResult {
    let pos = owner
        .runtime
        .lock()
        .await
        .read_actor_position(a.runtime_actor.ok_or("player")?)
        .map_err(debug)?
        .position();
    assert_eq!(
        pos,
        super::super::quest_world_callbacks_fixtures::local(Position {
            x: p.x,
            y: p.y,
            floor: p.floor
        })
    );
    Ok(())
}
async fn supply(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    a: &AdmittedSession,
    item: &str,
    n: u64,
) -> TestResult {
    let fence = owner
        .current_quest_fence(a.game_session_id)
        .await
        .map_err(|_| "fence")?
        .ok_or("fence")?;
    super::super::quest_world_callbacks_fixtures::input_item(
        owner,
        fence.item_fence(),
        &quest::world_callbacks::Offering {
            position: AT,
            item: item.into(),
            count: 1,
        },
        n,
        true,
    )
    .await
}
async fn tool(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    a: &mut AdmittedSession,
    item: &str,
    target: WorldObjectTarget,
) -> TestResult<UseDisposition> {
    let source = owner
        .active_generation
        .and_then(|g| g.native_gameplay())
        .and_then(|g| g.item_index())
        .and_then(|i| i.definition_ref("Item", item, "definition-r1"))
        .ok_or("tool")?;
    let payload = encode_item_use_intent(&UseIntent {
        target: UseTarget::Item(std::num::NonZeroU64::MIN),
        use_with: None,
        use_with_position: None,
        use_with_map_item: Some(MapUseTarget::Object(target)),
    })
    .map_err(debug)?;
    owner.clock_origin -= std::time::Duration::from_secs(2);
    let (next, result, _) = super::super::rust_lottery_fixtures::exchange(
        owner,
        *a,
        a.continuity.next_command_id,
        &payload,
        Some(source),
        None,
    )
    .await?;
    *a = next;
    Ok(result)
}
pub(super) async fn breach(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    a: &mut AdmittedSession,
) -> TestResult {
    let sword = "oteryn:item.tibia.i3264";
    supply(owner, a, sword, 9810).await?;
    arrive(owner, a, tile(33031, 31274, 5)).await?;
    let bars = tile(33031, 31275, 5);
    let target = object_target(owner, bars, 1)?;
    for _ in 0..80 {
        assert_eq!(
            tool(owner, a, sword, target.clone()).await?,
            UseDisposition::Committed
        );
        if object_target(owner, bars, 1)?.expected_revision != target.expected_revision {
            break;
        }
    }
    assert_eq!(
        tool(owner, a, sword, target).await?,
        UseDisposition::StaleState
    );
    step(owner, a, a.continuity.next_command_id, StepDirection::South).await?;
    stand(owner, a, bars).await?;
    step(owner, a, a.continuity.next_command_id, StepDirection::South).await?;
    stand(owner, a, tile(33031, 31276, 5)).await
}
pub(super) async fn ascend(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    a: &mut AdmittedSession,
) -> TestResult {
    let rope = "oteryn:item.tibia.i3003";
    supply(owner, a, rope, 9811).await?;
    for (x, z) in [(33175, 7), (33173, 6)] {
        let spot = tile(x, 31305, z);
        arrive(owner, a, spot).await?;
        let target = object_target(owner, spot, 0)?;
        assert_eq!(
            tool(owner, a, rope, target).await?,
            UseDisposition::Committed
        );
        stand(owner, a, tile(x, 31306, z - 1)).await?;
    }
    arrive(owner, a, tile(33158, 31303, 10)).await?;
    step(owner, a, a.continuity.next_command_id, StepDirection::North).await?;
    stand(owner, a, tile(33158, 31301, 9)).await?;
    arrive(owner, a, tile(33155, 31298, 3)).await
}
