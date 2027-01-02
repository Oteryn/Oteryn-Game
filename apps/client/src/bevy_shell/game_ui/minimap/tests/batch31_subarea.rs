//! "Current area" under the mouse of the whole client, before and after the player's step.
use crate::bevy_shell::{
    click_harness::{SIZES, TestResult, scenario},
    game_ui::live_client_tests::batch17_script::{Answer, Played, fault, visible_texts},
};
use oteryn_client_runtime::cyclopedia_map::geometry as atlas;
use oteryn_session::{
    ActorPosition, EntityDetail, EntityKind, EntityRef, StepDirection, WorldSpatialEntity,
    test_support::wire::{world_spatial, world_spatial_entities as spatial},
};

const REGION: u32 = 23;
const AREA: u32 = 109;
const QUERY: u32 = 109;
const ATLAS: u32 = 72;

/// The player one tile to the south, as the server tells it after the step.
fn step() -> Result<Vec<u8>, String> {
    let position = ActorPosition {
        x: 100,
        y: 101,
        floor: 7,
    };
    let mut identity = [1; 16];
    identity[6] = 0x70;
    identity[8] = 0x80;
    spatial::encode_world_spatial_entities_delta(&spatial::WorldSpatialEntitiesDelta {
        content_generation: [17; 32],
        actor_position: position,
        enter: Vec::new(),
        update: vec![WorldSpatialEntity {
            entity: EntityRef {
                identity,
                generation: 1,
            },
            kind: EntityKind::Player,
            position,
            motion: None,
            display_name: None,
            detail: EntityDetail::Actor {
                direction: StepDirection::South,
                appearance_ref: 1,
                health_percent: 100,
            },
        }],
        leave: Vec::new(),
    })
    .map_err(fault)
}

#[test]
fn the_current_area_is_named_after_a_click_and_forgotten_after_a_step() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let mut asked = 0;
            // `gameplay_transport/subarea.rs` of dispatch-core answers 109 with the region and
            // the subarea, zero outside of both; `cyclopedia/atlas.rs` answers 72 with names.
            let mut played =
                Played::new(size, &[6, 57, 93], &[], move |kind, payload| match kind {
                    QUERY => {
                        asked += 1;
                        let (region, area) = if asked == 1 { (REGION, AREA) } else { (0, 0) };
                        let mut reply = vec![u8::from(region != 0)];
                        reply.extend(region.to_le_bytes());
                        reply.extend(area.to_le_bytes());
                        Ok(Answer::accept(reply))
                    }
                    ATLAS => {
                        let request = atlas::decode_request(payload).map_err(fault)?;
                        if (request.area, request.floor) != (REGION, atlas::AREA_LIST) {
                            return Ok(Answer::reject(Vec::new()));
                        }
                        atlas::encode_reply(&atlas::Reply::Areas(atlas::AreaPage {
                            parent: REGION,
                            after: 0,
                            next: None,
                            areas: vec![atlas::Area {
                                id: AREA,
                                parent: REGION,
                                name: "Nibelor".into(),
                            }],
                        }))
                        .map(Answer::accept)
                        .map_err(fault)
                    }
                    _ => Ok(Answer::reject(Vec::new())),
                })?;
            assert!(!visible_texts(&mut played.client.app).contains(&"Nibelor".to_owned()));
            // The original map has no such button, so it shows only under the mouse.
            assert!(!visible_texts(&mut played.client.app).contains(&"Current area".to_owned()));
            let minimap = {
                let world = played.client.app.world_mut();
                world
                    .query_filtered::<&bevy::prelude::UiGlobalTransform, bevy::prelude::With<super::super::MiniImage>>()
                    .iter(world)
                    .next()
                    .ok_or("minimap")?
                    .translation
            };
            played.client.move_to(minimap)?;
            played.press_at("Current area")?;
            assert!(played.sent(QUERY)?.is_empty());
            let named = |texts: &[String]| texts.iter().any(|text| text == "Nibelor");
            played.texts("the name of the area", named)?;

            played.push(
                world_spatial::STATE_DOMAIN_WORLD_SPATIAL_VISIBILITY,
                1,
                spatial::DELTA_TYPE_WORLD_SPATIAL_ENTITIES_V2,
                step()?,
            )?;
            played.texts("no name after the step", move |texts| !named(texts))?;

            played.press_at("Current area")?;
            assert!(played.sent(QUERY)?.is_empty());
            played.texts("the answer for the new tile", |texts| {
                texts
                    .iter()
                    .any(|text| text == "You are outside the mapped subareas.")
            })?;
            assert!(played.unread(QUERY).is_empty());
        }
        Ok(())
    })
}
