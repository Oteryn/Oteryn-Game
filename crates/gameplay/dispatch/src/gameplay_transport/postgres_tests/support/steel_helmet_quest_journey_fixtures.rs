use super::fixture::{Harness, debug};
use super::stealth_ring_quest_journey_fixtures::{
    Journey, Reward, Route, checkpoint, claim, local, position, target, tile, use_placement, walk,
};
use super::{AdmittedSession, ComposedFreshAdmission, TestResult};
use crate::map::overlay::TilePos;
use oteryn_protocol_oteryn::{
    world_object::UseDisposition,
    world_spatial::StepDirection::{
        self, East, North, NorthEast, NorthWest, South, SouthEast, SouthWest, West,
    },
};

pub(super) const STEEL: Journey = Journey {
    slug: "steel_helmet_quest",
    quest: "oteryn:quest.steel_helmet_quest",
    track: "oteryn:quest-progress/authored/steel-helmet/stage",
    minimum: tile(32442, 31934, -8),
    maximum: tile(32502, 31984, -4),
    start: tile(32490, 31965, -7),
    premium: false,
    route: Route::Hideout,
    tools: &["oteryn:item.tibia.i3457", "oteryn:item.tibia.i3003"],
    rewards: &[
        Reward {
            key: "oteryn:reward-claim.kv.steelhelmet1",
            marker: "oteryn:quest-progress/kv/steelhelmet1/claimed",
            at: tile(32460, 31951, -5),
            item: "oteryn:item.tibia.i3031",
            quantity: 56,
        },
        Reward {
            key: "oteryn:reward-claim.kv.steelhelmet2",
            marker: "oteryn:quest-progress/kv/steelhelmet2/claimed",
            at: tile(32464, 31957, -5),
            item: "oteryn:item.tibia.i3031",
            quantity: 47,
        },
        Reward {
            key: "oteryn:reward-claim.kv.steelhelmet3",
            marker: "oteryn:quest-progress/kv/steelhelmet3/claimed",
            at: tile(32462, 31947, -4),
            item: "oteryn:item.tibia.i3351",
            quantity: 1,
        },
        Reward {
            key: "oteryn:reward-claim.kv.steelhelmet4",
            marker: "oteryn:quest-progress/kv/steelhelmet4/claimed",
            at: tile(32467, 31962, -4),
            item: "oteryn:item.tibia.i2815",
            quantity: 1,
        },
    ],
};

async fn tool_use(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    item: u16,
    at: TilePos,
) -> TestResult {
    use oteryn_protocol_oteryn::world_object::{
        MapUseTarget, UseIntent, UseTarget, encode_item_use_intent,
    };
    use std::num::NonZeroU64;
    owner.clock_origin = owner
        .clock_origin
        .checked_sub(std::time::Duration::from_secs(2))
        .ok_or("tool use clock")?;
    let native = owner
        .active_generation
        .and_then(|g| g.native_gameplay())
        .ok_or("native gameplay")?;
    let item_ref = native
        .item_index()
        .and_then(|index| {
            index.definition_ref(
                "Item",
                &format!("oteryn:item.tibia.i{item}"),
                "definition-r1",
            )
        })
        .ok_or("native tool definition")?;
    let payload = encode_item_use_intent(&UseIntent {
        target: UseTarget::Item(NonZeroU64::MIN),
        use_with: None,
        use_with_position: None,
        use_with_map_item: Some(MapUseTarget::Object(target(owner, at, 0)?)),
    })
    .map_err(debug)?;
    let (next, disposition, _) = super::rust_lottery_fixtures::exchange(
        owner,
        *admitted,
        admitted.continuity.next_command_id,
        &payload,
        Some(item_ref),
        None,
    )
    .await?;
    *admitted = next;
    assert_eq!(
        disposition,
        UseDisposition::Committed,
        "tool {item} at {at:?}"
    );
    Ok(())
}

// Take the Kazordoon hideout's shovel pit, rope spot and both sets of ladders.
pub(super) async fn steel(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    h: &Harness,
    log_index: Option<usize>,
    config: &Journey,
) -> TestResult {
    const NORTH_LADDER: TilePos = tile(32460, 31948, -6);
    const SOUTH_LADDER: TilePos = tile(32467, 31966, -6);
    const NORTH_TO_SOUTH: &[StepDirection] = &[
        South, South, South, South, South, South, SouthEast, SouthEast, SouthEast, SouthEast,
        SouthEast, South, South, South, South, South, SouthEast,
    ];
    tool_use(owner, admitted, 3457, tile(32489, 31965, -7)).await?;
    walk(owner, admitted, &[West]).await?;
    assert_eq!(
        position(owner, *admitted).await?,
        local(tile(32489, 31965, -8))
    );
    walk(owner, admitted, &[West; 7]).await?;
    walk(
        owner,
        admitted,
        &[
            SouthWest, SouthWest, SouthWest, West, West, SouthWest, West, West, West, West, West,
            NorthWest, West, West, NorthWest,
        ],
    )
    .await?;
    tool_use(owner, admitted, 3003, tile(32466, 31966, -8)).await?;
    assert_eq!(
        position(owner, *admitted).await?,
        local(tile(32466, 31967, -7))
    );
    walk(owner, admitted, &[NorthWest]).await?;
    checkpoint(owner, admitted, h, log_index, config, 1, 0).await?;

    walk(owner, admitted, &[North; 6]).await?;
    walk(owner, admitted, &[NorthWest]).await?;
    walk(owner, admitted, &[North; 7]).await?;
    walk(owner, admitted, &[NorthWest, North, North, North, North]).await?;
    use_placement(
        owner,
        admitted,
        tile(32463, 31946, -7),
        2,
        UseDisposition::Committed,
    )
    .await?;
    assert_eq!(
        position(owner, *admitted).await?,
        local(tile(32463, 31947, -6))
    );
    walk(owner, admitted, &[West, West]).await?;
    claim(owner, admitted, NORTH_LADDER, UseDisposition::Committed).await?;
    walk(owner, admitted, &[South]).await?;
    assert_eq!(
        position(owner, *admitted).await?,
        local(tile(32460, 31950, -5))
    );
    checkpoint(owner, admitted, h, log_index, config, 2, 0).await?;
    claim(
        owner,
        admitted,
        config.rewards[0].at,
        UseDisposition::Committed,
    )
    .await?;
    checkpoint(owner, admitted, h, log_index, config, 2, 1).await?;

    walk(owner, admitted, &[North; 2]).await?;
    assert_eq!(position(owner, *admitted).await?, local(NORTH_LADDER));
    walk(owner, admitted, NORTH_TO_SOUTH).await?;
    claim(owner, admitted, SOUTH_LADDER, UseDisposition::Committed).await?;
    walk(owner, admitted, &[West, NorthWest, NorthWest]).await?;
    walk(owner, admitted, &[North; 7]).await?;
    assert_eq!(
        position(owner, *admitted).await?,
        local(tile(32464, 31958, -5))
    );
    claim(
        owner,
        admitted,
        config.rewards[1].at,
        UseDisposition::Committed,
    )
    .await?;
    checkpoint(owner, admitted, h, log_index, config, 2, 2).await?;

    walk(owner, admitted, &[South; 7]).await?;
    walk(
        owner,
        admitted,
        &[SouthEast, East, East, North, North, NorthWest],
    )
    .await?;
    walk(owner, admitted, &[North; 6]).await?;
    walk(owner, admitted, &[NorthWest; 3]).await?;
    walk(owner, admitted, &[North; 3]).await?;
    walk(owner, admitted, &[NorthWest; 2]).await?;
    claim(owner, admitted, NORTH_LADDER, UseDisposition::Committed).await?;
    walk(owner, admitted, &[East, SouthEast, SouthEast, SouthEast]).await?;
    claim(
        owner,
        admitted,
        tile(32465, 31953, -5),
        UseDisposition::Committed,
    )
    .await?;
    walk(
        owner,
        admitted,
        &[NorthWest, North, NorthWest, North, North, North],
    )
    .await?;
    assert_eq!(
        position(owner, *admitted).await?,
        local(tile(32463, 31948, -4))
    );
    claim(
        owner,
        admitted,
        config.rewards[2].at,
        UseDisposition::Committed,
    )
    .await?;
    checkpoint(owner, admitted, h, log_index, config, 2, 3).await?;

    walk(
        owner,
        admitted,
        &[South, South, South, SouthEast, SouthEast],
    )
    .await?;
    walk(owner, admitted, &[NorthWest; 5]).await?;
    walk(owner, admitted, NORTH_TO_SOUTH).await?;
    claim(owner, admitted, SOUTH_LADDER, UseDisposition::Committed).await?;
    claim(
        owner,
        admitted,
        tile(32466, 31966, -5),
        UseDisposition::Committed,
    )
    .await?;
    walk(owner, admitted, &[NorthEast, North, NorthWest, North]).await?;
    assert_eq!(
        position(owner, *admitted).await?,
        local(tile(32466, 31963, -4))
    );
    claim(
        owner,
        admitted,
        config.rewards[3].at,
        UseDisposition::Committed,
    )
    .await?;
    checkpoint(owner, admitted, h, log_index, config, 2, 4).await
}
