#[cfg(test)]
mod visual_tests {
    use super::*;
    #[test]
    fn area_effect_pattern_repeats_without_resetting_animation() -> Result<(), &'static str> {
        let mut effect = convert(
            7,
            AppearanceMsg {
                id: Some(7),
                frame_group: vec![FrameGroupMsg {
                    sprite_info: Some(SpriteInfoMsg {
                        pattern_width: Some(2),
                        pattern_height: Some(2),
                        sprite_id: (1..=8).collect(),
                        animation: Some(AnimationMsg {
                            sprite_phase: vec![PhaseMsg {
                                duration_min: Some(75),
                                duration_max: Some(75),
                            }; 2],
                            ..Default::default()
                        }),
                        ..Default::default()
                    }),
                    ..Default::default()
                }],
                ..Default::default()
            },
        )
        .ok_or("effect")?;
        for (offset, expected) in [
            ([0, 0], [1, 0]),
            ([1, 0], [0, 0]),
            ([0, 1], [1, 1]),
            ([-1, -1], [0, 1]),
            ([2, 0], [1, 0]),
        ] {
            assert_eq!(effect.effect_pattern(offset), expected);
        }
        let key = |offset, ms| (effect.phase_at(ms), effect.effect_pattern(offset));
        assert_eq!(key([0, 0], 0), key([2, 0], 74));
        assert_ne!(key([0, 0], 0), key([1, 0], 0));
        assert_eq!(key([0, 0], 75), (Some(1), [1, 0]));
        assert_eq!(effect.phase_at(150), None);
        effect.pattern_width = 1;
        effect.pattern_height = 1;
        assert_eq!(effect.effect_pattern([-3, 7]), [0, 0]);
        Ok(())
    }

    #[test]
    fn legacy_effect_timing_expires_at_the_reference_tick() -> Result<(), &'static str> {
        for (id, duration) in [(1, 75_u64), (33, 300)] {
            let mut effect = convert(
                id,
                AppearanceMsg {
                    id: Some(id),
                    frame_group: vec![FrameGroupMsg {
                        sprite_info: Some(SpriteInfoMsg {
                            sprite_id: vec![1],
                            ..Default::default()
                        }),
                        ..Default::default()
                    }],
                    ..Default::default()
                },
            )
            .ok_or("effect")?;
            assert!(effect.phase_ms.is_empty());
            assert_eq!(effect.phase_at(duration - 1), Some(0));
            assert_eq!(effect.phase_at(duration), None);
            effect.phase_ms = vec![111];
            assert_eq!(effect.phase_at(110), Some(0));
            assert_eq!(effect.phase_at(111), None);
        }
        Ok(())
    }

    #[test]
    fn t012_verified_effects_animate_once_and_missiles_keep_direction()
    -> Result<(), Box<dyn std::error::Error>> {
        let root = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
        let store = AssetStore::open_pinned(
            &root.join("content/assets/files"),
            &root.join(crate::world::MANIFEST_PATH),
            crate::world::MANIFEST_SHA256,
        )?;
        let catalog = Catalog::load(&store)?;
        let mut index = AppearanceIndex::load(&store, &catalog)?;
        let sheets = SpriteSheets::new(store, catalog);
        let effect = index.visual(1, false).ok_or("effect 1 missing")?;
        assert_eq!(effect.phase_at(0), Some(0));
        assert_eq!(effect.phase_at(100), Some(1));
        assert_eq!(effect.phase_at(600), None);
        let first = index.resolve_visual(&sheets, 1, false, 0, [0, 0])?;
        let next = index.resolve_visual(&sheets, 1, false, 1, [0, 0])?;
        assert_ne!(first.cells, next.cells);
        assert!(!first.cells.is_empty());
        // Build a deterministic two-column grid from two verified sprite ids.
        let mut grid = effect.clone();
        let a = first.cells.first().ok_or("first sprite")?.sprite_id;
        let b = next.cells.first().ok_or("second sprite")?.sprite_id;
        assert_ne!(a, b);
        grid.pattern_width = 2;
        grid.pattern_height = 1;
        grid.pattern_depth = 1;
        grid.layers = 1;
        grid.phases = 2;
        grid.phase_ms = vec![75, 75];
        grid.sprite_ids = vec![a, b, b, a];
        index.effects.insert(1, grid);
        let sprite = |phase, offset| -> Result<u32, Box<dyn std::error::Error>> {
            let frame = index.resolve_visual(&sheets, 1, false, phase, offset)?;
            Ok(frame.cells.first().ok_or("grid cell")?.sprite_id)
        };
        assert_eq!(sprite(0, [0, 0])?, b);
        assert_eq!(sprite(0, [1, 0])?, a);
        assert_eq!(sprite(0, [-2, 0])?, b);
        assert_eq!(sprite(1, [0, 0])?, a);
        let nw = index.resolve_visual(&sheets, 1, true, 0, [-1, -1])?;
        let se = index.resolve_visual(&sheets, 1, true, 0, [1, 1])?;
        assert_ne!(nw.cells, se.cells);
        assert!(
            index
                .resolve_visual(&sheets, 65535, false, 0, [0, 0])
                .is_err()
        );
        Ok(())
    }
    #[test]
    fn map_phases_preserve_placement_and_reject_out_of_range_frames()
    -> Result<(), Box<dyn std::error::Error>> {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let store = AssetStore::open_pinned(
            &root.join("content/assets/files"),
            &root.join(crate::world::MANIFEST_PATH),
            crate::world::MANIFEST_SHA256,
        )?;
        let catalog = Catalog::load(&store)?;
        let index = AppearanceIndex::load(&store, &catalog)?;
        let sheets = SpriteSheets::new(store, catalog);
        let appearance = index
            .iter()
            .filter(|appearance| {
                appearance.phases > 1
                    && appearance.sprite_ids.first() != appearance.sprite_ids.get(1)
            })
            .min_by_key(|appearance| appearance.id)
            .ok_or("animated map item")?;
        let placement = Placement::at(100, 200, 7);
        let first = index.resolve(&sheets, appearance.id, placement)?;
        assert_eq!(
            first,
            index.resolve_phase(&sheets, appearance.id, placement, 0)?
        );
        assert_ne!(
            first.cells,
            index
                .resolve_phase(&sheets, appearance.id, placement, 1)?
                .cells
        );
        assert!(
            index
                .resolve_phase(&sheets, appearance.id, placement, appearance.phases)
                .is_err()
        );
        Ok(())
    }
}
