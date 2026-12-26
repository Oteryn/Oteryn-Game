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
