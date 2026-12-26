use super::*;

fn creature(icons: NativeCreatureIcons) -> WorldSpatialEntity {
    WorldSpatialEntity {
        motion: None,
        display_name: None,
        kind: EntityKind::Creature,
        entity: EntityRef {
            identity: [9; ENTITY_IDENTITY_BYTES],
            generation: 1,
        },
        position: ActorPosition {
            x: 32373,
            y: 31151,
            floor: 8,
        },
        detail: EntityDetail::ActorWithIcons {
            direction: StepDirection::South,
            appearance_ref: 1,
            health_percent: 100,
            icons,
        },
    }
}

#[test]
fn hidden_health_is_one_mark_on_a_creature_under_capability_803() -> Result<(), WorldSpatialError> {
    let selected = EntityFields::selected(&[6, CAPABILITY_CREATURE_HEALTH_HIDDEN_V1]);
    let legacy = EntityFields::selected(&[6]);
    let hidden = creature(NativeCreatureIcons::default().with_health_hidden());
    let bytes = encode_entity(&hidden, selected, None)?;
    assert_eq!(bytes[bytes.len() - MAX_HEALTH_HIDDEN_BYTES..], [0x88, 1, 1]);
    assert_eq!(decode_entity(&bytes, selected)?, (hidden, None));

    // Without the capability the entry has no mark, and a mark fails closed.
    let plain = encode_entity(&hidden, legacy, None)?;
    assert_eq!(plain, bytes[..bytes.len() - MAX_HEALTH_HIDDEN_BYTES]);
    assert_eq!(
        decode_entity(&bytes, legacy),
        Err(WorldSpatialError::Malformed)
    );
    let (shown, _) = decode_entity(&plain, selected)?;
    assert!(matches!(shown.detail, EntityDetail::Actor { .. }));

    // Another value, a repeated mark and a player with the mark are refused.
    for wrong in [&[0x88, 1, 0][..], &[0x88, 1, 2], &[0x88, 1, 1, 0x88, 1, 1]] {
        let mut bad = plain.clone();
        bad.extend_from_slice(wrong);
        assert_eq!(
            decode_entity(&bad, selected),
            Err(WorldSpatialError::Malformed)
        );
    }
    let mut player = hidden;
    player.kind = EntityKind::Player;
    assert_eq!(
        encode_entity(&player, selected, None),
        Err(WorldSpatialError::Malformed)
    );
    Ok(())
}

#[test]
fn hidden_health_and_icons_share_an_entry() -> Result<(), WorldSpatialError> {
    let icon = NativeCreatureIcon {
        category: 1,
        id: 6,
        count: 15,
    };
    let both = EntityFields::selected(&[
        6,
        CAPABILITY_NATIVE_CREATURE_ICONS_V1,
        CAPABILITY_CREATURE_HEALTH_HIDDEN_V1,
    ]);
    let entity = creature(NativeCreatureIcons::new(&[icon])?.with_health_hidden());
    let bytes = encode_entity(&entity, both, None)?;
    assert_eq!(decode_entity(&bytes, both)?, (entity, None));
    Ok(())
}

#[test]
fn a_boss_shield_stands_on_a_creature_under_capability_803() -> Result<(), WorldSpatialError> {
    let shield = |count| NativeCreatureIcon {
        category: 0,
        id: 9,
        count,
    };
    let icons_only = EntityFields::selected(&[6, CAPABILITY_NATIVE_CREATURE_ICONS_V1]);
    let both = EntityFields::selected(&[
        6,
        CAPABILITY_NATIVE_CREATURE_ICONS_V1,
        CAPABILITY_CREATURE_HEALTH_HIDDEN_V1,
    ]);
    let boss = creature(NativeCreatureIcons::new(&[shield(20)])?);
    let bytes = encode_entity(&boss, both, None)?;
    assert_eq!(bytes[bytes.len() - 8..], [0x72, 6, 8, 0, 16, 9, 24, 20]);
    assert_eq!(decode_entity(&bytes, both)?, (boss, None));

    // Without 803 the bytes stay as before, and the icon fails closed.
    let plain = encode_entity(&boss, icons_only, None)?;
    assert_eq!(plain, bytes[..bytes.len() - 8]);
    assert_eq!(
        decode_entity(&bytes, icons_only),
        Err(WorldSpatialError::Malformed)
    );

    // No shield without a count, above 20, or on a player.
    for count in [0, 21] {
        assert!(NativeCreatureIcons::new(&[shield(count)]).is_err());
    }
    let mut player = boss;
    player.kind = EntityKind::Player;
    assert_eq!(
        encode_entity(&player, both, None),
        Err(WorldSpatialError::Malformed)
    );
    Ok(())
}

#[test]
fn a_delta_read_with_its_party_icons_keeps_the_hidden_health() -> Result<(), WorldSpatialError> {
    let selected = EntityFields::selected(&[6, CAPABILITY_CREATURE_HEALTH_HIDDEN_V1]);
    let hidden = creature(NativeCreatureIcons::default().with_health_hidden());
    let delta = WorldSpatialEntitiesDelta {
        content_generation: [7; CONTENT_GENERATION_BYTES],
        actor_position: hidden.position,
        enter: vec![hidden],
        update: Vec::new(),
        leave: Vec::new(),
    };
    let bytes =
        encode_world_spatial_entities_delta_with_fields(&delta, selected, &EntityLights::new())?;
    let (read, _, icons) = decode_world_spatial_entities_delta_with_icons(&bytes, selected)?;
    assert_eq!((read, icons), (delta, None));
    Ok(())
}
