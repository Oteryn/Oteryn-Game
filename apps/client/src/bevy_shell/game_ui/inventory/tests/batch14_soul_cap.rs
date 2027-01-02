//! The Soul and Cap boxes of the whole client on a real session.
use super::*;
use crate::bevy_shell::{
    click_harness::{SIZES, TestResult, scenario},
    game_ui::live_client_tests::Live,
};
use oteryn_session::{
    ActorPosition, ActorVitals,
    inventory_capacity::InventoryCapacity,
    test_support::wire::{
        DomainSnapshot, actor_spell, item_view, world_spatial,
        world_spatial_entities::{self as spatial, DeltaSidecar},
    },
};

/// The item view, the visibility domain and the capacity on it.
const CAPABILITIES: [u32; 3] = [4, 6, 508];

fn vitals(soul: u32) -> TestResult<Vec<u8>> {
    Ok(actor_spell::encode_actor_vitals(&ActorVitals {
        health: 100,
        max_health: 100,
        mana: 100,
        max_mana: 100,
        soul,
        ..default()
    })
    .map_err(|error| format!("{error:?}"))?)
}

fn join(size: [u32; 2]) -> TestResult<Live> {
    let vitals = vitals(100)?;
    let inventory =
        item_view::encode_character_inventory(&item_view::CharacterInventory::default())
            .map_err(|error| format!("{error:?}"))?;
    let container = item_view::encode_open_container(&item_view::OpenContainer::default())
        .map_err(|error| format!("{error:?}"))?;
    let domains = [
        (actor_spell::STATE_DOMAIN_ACTOR_VITALS, &vitals),
        (item_view::STATE_DOMAIN_CHARACTER_INVENTORY, &inventory),
        (item_view::STATE_DOMAIN_OPEN_CONTAINER, &container),
    ]
    .map(|(domain_id, payload)| DomainSnapshot {
        domain_id,
        revision: 1,
        snapshot_type: 1,
        payload,
    });
    Live::new(size, &CAPABILITIES, &domains)
}

/// The value under the caption of the box, when the player sees the box.
fn shown(app: &mut App, caption: &str) -> Option<String> {
    let world = app.world_mut();
    let entity = world
        .query::<(Entity, &Name, &InheritedVisibility, &ComputedNode)>()
        .iter(world)
        .find_map(|(entity, name, visible, node)| {
            (name.as_str() == caption && visible.get() && node.size().cmpgt(Vec2::ZERO).all())
                .then_some(entity)
        })?;
    let mut texts = world
        .get::<Children>(entity)?
        .iter()
        .filter_map(|child| world.get::<Text>(child));
    (texts.next()?.0.strip_suffix(':') == Some(caption)).then_some(())?;
    texts.next().map(|text| text.0.clone())
}

/// The server sends the free capacity in hundredths of an ounce.
fn send_free(live: &mut Live, revision: u64, free: u32) -> TestResult {
    let payload = spatial::encode_world_spatial_entities_sidecar_delta(
        [17; 32],
        ActorPosition {
            x: 100,
            y: 100,
            floor: 7,
        },
        &DeltaSidecar::InventoryCapacity(InventoryCapacity {
            capacity: 60_000,
            free,
        }),
    )
    .map_err(|error| format!("{error:?}"))?;
    live.server.push(
        world_spatial::STATE_DOMAIN_WORLD_SPATIAL_VISIBILITY,
        revision,
        spatial::DELTA_TYPE_WORLD_SPATIAL_ENTITIES_V2,
        &payload,
    )
}

fn wait(live: &mut Live, caption: &str, value: &str) -> TestResult {
    live.client.wait(&format!("{caption} {value}"), |app| {
        shown(app, caption).is_some_and(|text| text == value)
    })
}

#[test]
fn capacity_and_soul_frames_change_the_boxes_beside_the_equipment() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let mut live = join(size)?;
            wait(&mut live, "Soul", "100")?;
            assert_ne!(shown(&mut live.client.app, "Cap").as_deref(), Some("412.9"));

            send_free(&mut live, 1, 41_299)?;
            wait(&mut live, "Cap", "412.9")?;
            assert_eq!(
                shown(&mut live.client.app, "Soul").as_deref(),
                Some("100"),
                "the capacity moved the soul"
            );

            live.server.push(
                actor_spell::STATE_DOMAIN_ACTOR_VITALS,
                1,
                actor_spell::DELTA_TYPE_ACTOR_VITALS_V1,
                &vitals(97)?,
            )?;
            wait(&mut live, "Soul", "97")?;
            assert_eq!(shown(&mut live.client.app, "Cap").as_deref(), Some("412.9"));

            // Something heavy was picked up, then everything that was left to carry.
            send_free(&mut live, 2, 507)?;
            wait(&mut live, "Cap", "5.07")?;
            send_free(&mut live, 3, 0)?;
            wait(&mut live, "Cap", "0")?;
        }
        Ok(())
    })
}
