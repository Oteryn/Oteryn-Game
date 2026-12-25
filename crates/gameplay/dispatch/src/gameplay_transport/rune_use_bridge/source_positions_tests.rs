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
    let stale = EntityRef {
        generation: other.generation + 1,
        ..other
    };
    let frame = crate::gameplay_transport::wire_position::WirePositionFrame::from_pin(
        Some(&scene.room),
        scene.room.movement_cells(),
        scene.runtime.content_pin(),
        scene.runtime.map_revision_digest(),
    )
    .ok_or("sealed Source frame")?;
    // Intense Healing stays self-only; Ultimate Healing and Antidote are
    // friendly entity runes for any visible player (`player_support_rune`).
    for (item, requested, allowed) in [
        (3152, caster, true),
        (3152, other, false),
        (3160, caster, true),
        (3160, other, true),
        (3160, stale, false),
        (3153, caster, true),
        (3153, other, true),
        (3153, stale, false),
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
            |_| true,
        )
        .map(|(mapped, legacy)| (mapped, legacy.creature))
        .map_err(|refusal| refusal.disposition);
        assert_eq!(
            selected,
            if allowed {
                Ok((SpellTarget::AttackTarget, Some(requested)))
            } else {
                Err(UseDisposition::TargetIllegal)
            },
            "rune {item}, self target {}, other {}",
            requested == caster,
            requested == other
        );
        assert!(
            oteryn_gameplay_spell_rules::dispatch_plans::rune_use::direct_rune(spell),
            "rune {item} must pass legacy USE carrier admission"
        );
    }
    Ok(())
}

#[test]
fn offensive_rune_use_preserves_the_exact_player_from_entity_and_tile() -> Result<(), String> {
    let mut scene = crate::gameplay_transport::wire_position::test_scene::source_scene()?;
    let spell = scene.book.rune(3179).ok_or("activated Stalagmite Rune")?;
    let mut session = *scene.session.as_bytes();
    session[15] ^= 1;
    let session =
        crate::foundation::GameSessionId::decode(&session).map_err(|e| format!("{e:?}"))?;
    let reserved = scene
        .runtime
        .reserve_fresh_session(session)
        .map_err(|e| format!("{e:?}"))?;
    let player = scene
        .runtime
        .commit_fresh_session(reserved)
        .map_err(|e| format!("{e:?}"))?;
    scene
        .runtime
        .initialize_first_entry_position(player)
        .map_err(|e| format!("{e:?}"))?;
    let position = scene
        .runtime
        .read_actor_position(player)
        .map_err(|e| format!("{e:?}"))?;
    let at = crate::foundation::MovementLocalPosition {
        x: position.position().x + 1,
        ..position.position()
    };
    scene
        .runtime
        .borrow_movement_position()
        .commit_cardinal(position, at)
        .map_err(|e| format!("{e:?}"))?;
    let visible = scene.runtime.visible_entities();
    let player = visible
        .players
        .iter()
        .find(|p| p.actor == player)
        .ok_or("visible player")?;
    let entity = EntityRef {
        identity: player.actor.placement_identity(),
        generation: player.generation,
    };
    let frame = crate::gameplay_transport::wire_position::WirePositionFrame::from_pin(
        Some(&scene.room),
        scene.room.movement_cells(),
        scene.runtime.content_pin(),
        scene.runtime.map_revision_digest(),
    )
    .ok_or("actual sealed Source frame")?;
    let at = frame.project(at).ok_or("wire target")?;
    let position = SpellTargetPosition {
        x: at.x,
        y: at.y,
        floor: at.floor,
    };
    for (use_with, use_with_position) in [(Some(entity), None), (None, Some(position))] {
        let original = UseIntent {
            target: UseTarget::Item(
                oteryn_protocol_oteryn::item_view::ItemHandle::new(1).ok_or("handle")?,
            ),
            use_with,
            use_with_position,
            use_with_map_item: None,
        };
        let (mapped, legacy) = target(
            &scene.runtime,
            scene.actor,
            spell,
            original,
            scene.fence,
            frame,
            |_| true,
        )
        .map_err(|e| format!("Stalagmite USE target {use_with:?}/{use_with_position:?}: {e:?}"))?;
        assert_eq!(mapped, SpellTarget::AttackTarget);
        assert_eq!(legacy.creature, Some(entity));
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
        |_| true,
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

#[test]
fn support_rune_tile_binds_the_visible_player_and_original_request() -> Result<(), String> {
    let scene = crate::gameplay_transport::wire_position::test_scene::source_scene()?;
    let frame = crate::gameplay_transport::wire_position::WirePositionFrame::from_pin(
        Some(&scene.room),
        scene.room.movement_cells(),
        scene.runtime.content_pin(),
        scene.runtime.map_revision_digest(),
    )
    .ok_or("sealed source frame")?;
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
    for item in [3153, 3160] {
        let spell = scene.book.rune(item).ok_or("activated support rune")?;
        let (mapped, legacy) = target(
            &scene.runtime,
            scene.actor,
            spell,
            original.clone(),
            scene.fence,
            frame,
            |_| true,
        )
        .map_err(|e| format!("rune {item}: {e:?}"))?;
        assert_eq!(mapped, SpellTarget::AttackTarget);
        assert!(legacy.targets_player(&scene.runtime, u64::from(scene.actor.actor_local_id())));
        assert_eq!(legacy.original, original);
    }
    Ok(())
}

#[test]
fn rune_wrong_floor_detail_preserves_legacy_result_bytes() -> Result<(), String> {
    use oteryn_protocol_oteryn::refusal_detail::{
        CAPABILITY_REFUSAL_DETAIL_V1, append_use_refusal_detail, split_refusal_detail,
    };
    use oteryn_protocol_oteryn::world_object::encode_use_result;

    let scene = crate::gameplay_transport::wire_position::test_scene::source_scene()?;
    let spell = scene.book.rune(3191).ok_or("activated area rune")?;
    let frame = crate::gameplay_transport::wire_position::WirePositionFrame::from_pin(
        Some(&scene.room),
        scene.room.movement_cells(),
        scene.runtime.content_pin(),
        scene.runtime.map_revision_digest(),
    )
    .ok_or("source wire frame")?;
    for (offset, expected) in [
        (-1, RefusalDetail::FirstGoUpstairs),
        (1, RefusalDetail::FirstGoDownstairs),
    ] {
        let intent = UseIntent {
            target: UseTarget::Item(
                oteryn_protocol_oteryn::item_view::ItemHandle::new(1).ok_or("handle")?,
            ),
            use_with: None,
            use_with_position: Some(SpellTargetPosition {
                x: scene.wire.x,
                y: scene.wire.y,
                floor: scene.wire.floor + offset,
            }),
            use_with_map_item: None,
        };
        let Err(refusal) = target(
            &scene.runtime,
            scene.actor,
            spell,
            intent,
            scene.fence,
            frame,
            |_| true,
        ) else {
            return Err("wrong-floor rune use was accepted".into());
        };
        assert_eq!(refusal.disposition, UseDisposition::TargetIllegal);
        assert_eq!(refusal.detail, Some(expected));

        let legacy = encode_use_result(refusal.disposition).map_err(|e| format!("{e:?}"))?;
        let mut unnegotiated = legacy.clone();
        append_use_refusal_detail(&mut unnegotiated, &[], refusal.disposition, refusal.detail);
        assert_eq!(unnegotiated, legacy);
        let mut negotiated = legacy.clone();
        append_use_refusal_detail(
            &mut negotiated,
            &[CAPABILITY_REFUSAL_DETAIL_V1],
            refusal.disposition,
            refusal.detail,
        );
        assert_eq!(
            split_refusal_detail(&negotiated),
            Ok((legacy.as_slice(), Some(expected)))
        );
    }
    Ok(())
}

/// Memory casts the runes whose charge is all that changes. A rune that makes a field, summons,
/// or takes a corpse or a creature keeps its transaction.
#[test]
fn memory_casts_only_the_runes_that_change_their_charge_alone() -> Result<(), String> {
    use crate::gameplay_transport::actor_spell::native_combat_cast::casts_from_the_bag;
    let scene = crate::gameplay_transport::wire_position::test_scene::source_scene()?;
    for (item, from_memory) in [
        (3152, true),
        (3153, true),
        (3155, true),
        (3160, true),
        (3191, true),
        (3148, false),
        (3177, false),
        (3178, false),
        (3188, false),
        (3197, false),
        (3203, false),
    ] {
        let Some(spell) = scene.book.rune(item) else {
            return Err(format!("rune {item} is not in the book"));
        };
        assert_eq!(casts_from_the_bag(spell), from_memory, "rune {item}");
    }
    Ok(())
}
