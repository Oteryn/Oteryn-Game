//! Druid outfits Griffinclaw startup transform fixtures.
use super::{
    AdmittedSession, ComposedFreshAdmission, TestResult,
    fixture::{Harness, debug},
};
use crate::gameplay_transport::connection::FreshAdmissionAuthority as _;
use crate::gameplay_transport::quest_callbacks::{matches, startup_transforms::Cycle};
use crate::map::view::{MapFacts, placement_key};
use oteryn_gameplay_quests::quest::world_callbacks::{Callback, Offering, Position};
use oteryn_protocol_oteryn::world_object::{
    MapUseTarget, UseDisposition, UseIntent, UseTarget, WorldObjectTarget, encode_item_use_intent,
};

pub(super) const NAME: &str = "druid-griffinclaw";
pub(super) const AT: Position = Position {
    x: 32024,
    y: 32830,
    floor: -4,
};
pub(super) const START: Position = Position {
    x: AT.x + 1,
    y: AT.y + 1,
    ..AT
};

pub(super) fn world(
    native: &crate::content::native_gameplay::NativeGameplayState,
    callback: &Callback,
) -> TestResult<crate::map::boot::BundleWorld> {
    use super::l6_world_pickups_fixtures::{NativeCrop, native_scene_with_appearances};
    let rule = callback.effects.startup_transform.ok_or("startup rule")?;
    native_scene_with_appearances(
        native,
        vec![NativeCrop {
            bytes: include_bytes!(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/../../../content/world/placements/region-z04-x125-y128.b3"
            )),
            region: (4, AT.x / 256, AT.y / 256),
            bounds: (AT.x, AT.y, START.x + 1, START.y + 1),
            start: (START.x, START.y),
            expected: vec![],
        }],
        &[],
        &[rule.dormant],
    )
}

pub(super) async fn exercise(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    h: &Harness,
    callback: &Callback,
    fence: crate::durability::character_progression::CurrentCharacterGameplayFence,
) -> TestResult {
    let map = owner.bundle_map().ok_or("map")?;
    let binding = callback
        .selector
        .native
        .as_ref()
        .ok_or("flower placement")?;
    let rule = callback.effects.startup_transform.ok_or("startup rule")?;
    let tool = callback
        .item_on_target
        .as_ref()
        .ok_or("botanist's container")?;
    let key = placement_key(
        crate::map::overlay::TilePos {
            x: AT.x,
            y: AT.y,
            floor: AT.floor,
        },
        binding.ordinal,
    )
    .ok_or("flower key")?;
    let mut cycle = Cycle::new(map, std::slice::from_ref(callback));
    let interval = u64::from(rule.interval_ms) * 1_000;
    assert_eq!(
        (interval, rule.one_in, rule.active_intervals),
        (86_400_000_000, 30, [1, 1])
    );
    assert!(
        !matches(map, callback, key),
        "packed bloom is not a live occurrence"
    );
    cycle.tick(map, 0, || Some(1));
    assert_eq!(cycle.next_due(), Some(interval));
    assert!(!matches(map, callback, key));
    cycle.tick(map, interval, || Some(0));
    assert!(matches(map, callback, key));
    let end = cycle.next_due().ok_or("first bloom deadline")?;
    assert_eq!(map.facts.expire_movement_items(end - 1), 0);
    assert_eq!(map.facts.expire_movement_items(end), 1);
    assert!(!matches(map, callback, key));
    let world = owner.world_id.as_bytes();
    let epoch = (0..1024)
        .find(|epoch| {
            let roll =
                oteryn_gameplay_world_change::daily::draw_for_epoch(world, *epoch, &callback.key);
            rule.active_duration_us(roll).is_some()
        })
        .ok_or("a blooming save")?;
    let mut cycle = Cycle::new(map, std::slice::from_ref(callback));
    cycle.tick_epoch(map, world, epoch);
    let revision = map.facts.object_revision(key);
    cycle.tick_epoch(map, world, epoch);
    cycle.tick(map, end, || Some(1));
    assert_eq!(map.facts.object_revision(key), revision);
    assert_eq!(map.facts.expire_movement_items(end + interval), 0);
    assert!(matches(map, callback, key));

    // The plant only gives the flower to a druid on the Druid Hat errand.
    super::qengine_outfit_stories_fixtures::seed_quest_prerequisites(
        h,
        owner,
        admitted,
        &[(
            "oteryn:quest-progress/quest/u7_8/druid_outfits/druid_hat_addon".into(),
            1,
        )],
        91,
    )
    .await?;
    super::quest_world_callbacks_fixtures::input_item(
        owner,
        fence.item_fence(),
        &Offering {
            position: START,
            item: tool.item.clone(),
            count: tool.count,
        },
        61,
        true,
    )
    .await?;
    let reference = owner
        .active_generation
        .and_then(|generation| generation.native_gameplay())
        .and_then(|native| native.item_index())
        .and_then(|index| index.definition_ref("Item", &tool.item, "definition-r1"))
        .ok_or("container reference")?;
    // A carried item on a map object is a USE only under capabilities 4, 11 and 15.
    admitted.continuity.selected_capabilities =
        crate::gameplay_transport::capabilities::SelectedCapabilities::select(
            owner.offered_capabilities(),
            &[4, 6, 11, 15, 18],
        )
        .ok_or("carried use capabilities")?;
    let mut placement = map.overlay.base().digest().to_vec();
    placement.extend_from_slice(&key.to_be_bytes());
    let payload = encode_item_use_intent(&UseIntent {
        target: UseTarget::Item(std::num::NonZeroU64::MIN),
        use_with: None,
        use_with_map_item: Some(MapUseTarget::Object(WorldObjectTarget {
            placement,
            expected_revision: map.facts.object_revision(key),
        })),
        use_with_position: None,
    })
    .map_err(debug)?;
    let (next, refused, _) = super::item_craft_fixtures::exchange(
        owner,
        *admitted,
        admitted.continuity.next_command_id,
        &payload,
        Some(reference),
    )
    .await?;
    *admitted = next;
    assert_ne!(
        refused,
        UseDisposition::Committed,
        "Ceiron has not assigned the task"
    );
    assert!(matches(map, callback, key));
    let task = callback.storage.get(1).ok_or("Ceiron task")?;
    super::rottin_rewards_fixtures::seed_tracks(h, owner, admitted, &[(&task.track, 1)]).await?;
    owner.clock_origin = owner
        .clock_origin
        .checked_sub(std::time::Duration::from_secs(1))
        .ok_or("semantic clock")?;
    let map = owner.bundle_map().ok_or("map after task")?;
    let command = admitted.continuity.next_command_id;
    let (next, result, actual) = super::item_craft_fixtures::exchange(
        owner,
        *admitted,
        admitted.continuity.next_command_id,
        &payload,
        Some(reference),
    )
    .await?;
    *admitted = next;
    assert_eq!(result, UseDisposition::Committed);
    let (next, replay, _) =
        super::item_craft_fixtures::exchange(owner, *admitted, command, &actual, None).await?;
    *admitted = next;
    assert_eq!(replay, result);
    assert!(
        matches(map, callback, key),
        "sampling must not end another player's bloom"
    );
    assert_eq!(
        map.facts
            .expire_movement_items(cycle.next_due().ok_or("save")?),
        1
    );
    assert!(!matches(map, callback, key));
    assert_eq!(
        map.facts
            .expire_movement_items(cycle.next_due().ok_or("second bloom deadline")?),
        0
    );
    let inventory = super::paradox_tower_journey_fixtures::carried(owner, admitted, h).await?;
    let sample = tool.replacement.as_ref().ok_or("sample key")?;
    assert!(
        inventory
            .iter()
            .any(|(item, count)| item == sample && *count == 1)
    );
    assert!(!inventory.iter().any(|(item, _)| item == &tool.item));
    let harvest = callback.storage.first().ok_or("harvest track")?;
    let state = h
        .root
        .read_character_quest_state(owner.character, fence.character_id)
        .await
        .map_err(debug)?;
    assert_eq!(state.tracks().get(&harvest.track), Some(&harvest.set));
    Ok(())
}
