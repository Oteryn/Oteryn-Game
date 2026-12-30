use super::*;

#[test]
fn srx3_native_creature_icons_decode_into_native_labels_and_clear_on_removal()
-> Result<(), Box<dyn std::error::Error>> {
    use oteryn_session::test_support::wire::world_spatial_entities as wire;
    let at = oteryn_session::ActorPosition {
        x: 100,
        y: 200,
        floor: 0,
    };
    let own = oteryn_session::EntityRef {
        identity: [1; 16],
        generation: 1,
    };
    let mut scene = Scene::centered_on(
        Arc::new(World::builtin()?),
        None,
        TileCoord::new(100, 200),
        StepDir::South,
        &[],
    )?;
    let mut entity = wire::WorldSpatialEntity {
        motion: None,
        display_name: None,
        kind: wire::EntityKind::Player,
        entity: own,
        position: at,
        detail: wire::EntityDetail::ActorWithIcons {
            direction: oteryn_session::StepDirection::South,
            appearance_ref: 1,
            health_percent: 100,
            icons: wire::NativeCreatureIcons::new(&[
                wire::NativeCreatureIcon {
                    category: 0,
                    id: 2,
                    count: 0,
                },
                wire::NativeCreatureIcon {
                    category: 0,
                    id: 2,
                    count: 111,
                },
                wire::NativeCreatureIcon {
                    category: 0,
                    id: 17,
                    count: 100,
                },
            ])
            .map_err(|error| format!("{error:?}"))?,
        },
    };
    let fields = wire::EntityFields::selected(&[6, wire::CAPABILITY_NATIVE_CREATURE_ICONS_V1]);
    for visible in [true, false] {
        if !visible {
            entity.detail = wire::EntityDetail::Actor {
                direction: oteryn_session::StepDirection::South,
                appearance_ref: 1,
                health_percent: 100,
            };
        }
        let snapshot = wire::WorldSpatialEntitiesSnapshot {
            content_generation: [0; 32],
            actor_position: at,
            own_identity: own.identity,
            entities: vec![entity],
        };
        let bytes = wire::encode_world_spatial_entities_snapshot_with_fields(
            &snapshot,
            fields,
            &wire::EntityLights::new(),
        )
        .map_err(|error| format!("{error:?}"))?;
        let (decoded, _) = wire::decode_world_spatial_entities_snapshot_with_fields(&bytes, fields)
            .map_err(|error| format!("{error:?}"))?;
        assert_eq!(
            decoded.entities[0].detail, entity.detail,
            "native labels must consume decoded actual field14, including visible zero and duplicate icon IDs"
        );
        scene.set_presentations(
            &[VisibleAppearance {
                forge_stacks: None,
                light: None,
                entity: decoded.entities[0],
                look: None,
            }],
            0,
        )?;
        assert_eq!(
            scene.name_count(),
            usize::from(visible),
            "native icon-only label must appear without a creature name and disappear when full source list clears"
        );
        if visible {
            let expected = scene.cache.name("[Cross 0] [Cross 111] [Up 100]", 100);
            assert_eq!(
                scene.names[0].1, expected,
                "native glyph label must retain both RedCross source entries, visible zero, exact counts and source ordering"
            );
            assert!(
                scene.sprites().len() >= expected.glyphs.len(),
                "labels must create native glyph quads"
            );
        }
    }
    Ok(())
}

#[test]
fn a_hidden_creature_keeps_its_icons_but_loses_its_name() -> Result<(), Box<dyn std::error::Error>>
{
    use oteryn_session::test_support::wire::{entity_names, world_spatial_entities as wire};
    let at = oteryn_session::ActorPosition {
        x: 100,
        y: 200,
        floor: 0,
    };
    let actor = |identity, kind, x, name, icons| {
        Ok::<_, Box<dyn std::error::Error>>(wire::WorldSpatialEntity {
            motion: None,
            display_name: Some(
                entity_names::EntityDisplayName::new(name).map_err(|error| format!("{error:?}"))?,
            ),
            kind,
            entity: oteryn_session::EntityRef {
                identity: [identity; 16],
                generation: 1,
            },
            position: oteryn_session::ActorPosition { x, ..at },
            detail: wire::EntityDetail::ActorWithIcons {
                direction: oteryn_session::StepDirection::South,
                appearance_ref: 1,
                health_percent: 100,
                icons,
            },
        })
    };
    let fields = wire::EntityFields::selected(&[
        wire::CAPABILITY_WORLD_SPATIAL_ENTITIES,
        entity_names::CAPABILITY_WORLD_SPATIAL_ENTITIES_V2,
        wire::CAPABILITY_NATIVE_CREATURE_ICONS_V1,
        wire::CAPABILITY_CREATURE_HEALTH_HIDDEN_V1,
    ]);
    let shield = wire::NativeCreatureIcons::new(&[wire::NativeCreatureIcon {
        category: 0,
        id: 9,
        count: 3,
    }])
    .map_err(|error| format!("{error:?}"))?;
    let bare = wire::NativeCreatureIcons::default();
    let mut scene = Scene::centered_on(
        Arc::new(World::builtin()?),
        None,
        TileCoord::new(100, 200),
        StepDir::South,
        &[],
    )?;
    for (icons, label) in [
        (shield.with_health_hidden(), Some("[PurpleShield 3]")),
        (bare.with_health_hidden(), None),
        (shield, Some("The Monster [PurpleShield 3]")),
        (bare, Some("The Monster")),
    ] {
        let snapshot = wire::WorldSpatialEntitiesSnapshot {
            content_generation: [0; 32],
            actor_position: at,
            own_identity: [1; 16],
            entities: vec![
                actor(1, wire::EntityKind::Player, 100, "Knight", bare)?,
                actor(2, wire::EntityKind::Creature, 101, "The Monster", icons)?,
            ],
        };
        let bytes = wire::encode_world_spatial_entities_snapshot_with_fields(
            &snapshot,
            fields,
            &wire::EntityLights::new(),
        )
        .map_err(|error| format!("{error:?}"))?;
        let (decoded, _) = wire::decode_world_spatial_entities_snapshot_with_fields(&bytes, fields)
            .map_err(|error| format!("{error:?}"))?;
        let creature = decoded
            .entities
            .iter()
            .find(|entity| entity.kind == wire::EntityKind::Creature)
            .copied()
            .ok_or("decoded creature")?;
        scene.set_presentations(
            &[VisibleAppearance {
                forge_stacks: None,
                light: None,
                entity: creature,
                look: None,
            }],
            0,
        )?;
        assert_eq!(
            scene.name_count(),
            usize::from(label.is_some()),
            "{label:?}"
        );
        if let Some(label) = label {
            assert_eq!(scene.names[0].1, scene.cache.name(label, 100));
        }
    }
    Ok(())
}

#[path = "native_icons_play.rs"]
mod play;
