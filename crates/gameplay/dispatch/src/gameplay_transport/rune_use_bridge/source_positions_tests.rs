use super::*;

#[test]
fn healing_and_dispel_rune_use_selects_exact_player_targets() -> Result<(), String> {
    let mut scene = crate::gameplay_transport::wire_position::test_scene::source_scene()?;
    let mut other_session = *scene.session.as_bytes();
    other_session[15] ^= 1;
    let other_session =
        crate::foundation::GameSessionId::decode(&other_session).map_err(|e| format!("{e:?}"))?;
    let reservation = scene
        .runtime
        .reserve_fresh_session(other_session)
        .map_err(|e| format!("{e:?}"))?;
    let other = scene
        .runtime
        .commit_fresh_session(reservation)
        .map_err(|e| format!("{e:?}"))?;
    scene
        .runtime
        .initialize_first_entry_position(other)
        .map_err(|e| format!("{e:?}"))?;
    let players = scene.runtime.visible_entities().players;
    let player_ref = |actor| {
        players
            .iter()
            .find(|p| p.actor == actor)
            .map(|p| EntityRef {
                identity: p.actor.placement_identity(),
                generation: p.generation,
            })
            .ok_or("visible player")
    };
    let caster = player_ref(scene.actor)?;
    let other = player_ref(other)?;
    let frame = crate::gameplay_transport::wire_position::WirePositionFrame::from_pin(
        Some(&scene.room),
        scene.room.movement_cells(),
        scene.runtime.content_pin(),
        scene.runtime.map_revision_digest(),
    )
    .ok_or("sealed Source frame")?;
    for (item, requested, allowed) in [
        (3152, caster, true),
        (3152, other, false),
        (3160, caster, true),
        (3160, other, false),
        (3153, caster, true),
        (3153, other, true),
        (
            3153,
            EntityRef {
                generation: other.generation + 1,
                ..other
            },
            false,
        ),
    ] {
        let spell = scene
            .book
            .rune(item)
            .ok_or_else(|| format!("native rune {item}"))?;
        let intent = UseIntent {
            target: UseTarget::Item(
                oteryn_protocol_oteryn::item_view::ItemHandle::new(1).ok_or("handle")?,
            ),
            use_with: Some(requested),
            use_with_position: None,
            use_with_map_item: None,
        };
        let selected = target(
            &scene.runtime,
            scene.actor,
            spell,
            intent,
            scene.fence,
            frame,
        )
        .map(|(mapped, legacy)| (mapped, legacy.creature));
        assert_eq!(
            selected,
            if allowed {
                Ok((SpellTarget::AttackTarget, Some(requested)))
            } else {
                Err(UseDisposition::TargetIllegal)
            },
            "rune {item}, self target {}",
            requested == caster
        );
        assert!(
            oteryn_gameplay_spell_rules::dispatch_plans::rune_use::direct_rune(spell),
            "rune {item} must pass legacy USE carrier admission"
        );
    }
    Ok(())
}

#[test]
fn srx3_source_rune_position_boundary_maps_target_and_keeps_original_use() -> Result<(), String> {
    let scene = crate::gameplay_transport::wire_position::test_scene::source_scene()?;
    assert!(scene.room.pinned_activity_source_room().is_some());
    let spell = scene.book.rune(3191).ok_or("actual native area rune")?;
    assert!(
        !spell.needs_target,
        "fixture uses the existing native area rune"
    );
    let original = UseIntent {
        target: UseTarget::Item(
            oteryn_protocol_oteryn::item_view::ItemHandle::new(1).ok_or("handle")?,
        ),
        use_with: None,
        use_with_position: Some(SpellTargetPosition {
            x: scene.wire.x,
            y: scene.wire.y,
            floor: scene.wire.floor,
        }),
        use_with_map_item: None,
    };
    let bytes = encode_item_use_intent(&original).map_err(|e| format!("{e:?}"))?;
    let (mapped, legacy) = target(
        &scene.runtime,
        scene.actor,
        spell,
        original.clone(),
        scene.fence,
        crate::gameplay_transport::wire_position::WirePositionFrame::from_pin(
            Some(&scene.room),
            scene.room.movement_cells(),
            scene.runtime.content_pin(),
            scene.runtime.map_revision_digest(),
        )
        .ok_or("actual sealed Source frame")?,
    )
    .map_err(|e| format!("actual Source Rune ingress: {e:?}"))?;
    assert_eq!(
        mapped,
        SpellTarget::Position(SpellTargetPosition {
            x: scene.physical.x,
            y: scene.physical.y,
            floor: scene.physical.floor
        })
    );
    assert_eq!(
        legacy.original, original,
        "retained payment/replay binding uses original wire input"
    );
    assert_eq!(legacy.binding().map_err(|e| format!("{e:?}"))?, bytes);
    Ok(())
}
