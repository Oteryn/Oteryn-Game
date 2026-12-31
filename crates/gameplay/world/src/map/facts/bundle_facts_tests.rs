#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used)]
    use super::*;
    use crate::foundation::{ChannelId, WorldId};
    use crate::map::boot::{boot, tests as fixture};

    include!("bundle_collision_tests.rs");

    #[test]
    fn ape_city_monument_replacement_is_qualified_outside_the_palette() {
        let (bytes, _) = fixture::bundle();
        let bundle = oteryn_world_bundle::bundle::read(&bytes).expect("source bundle");
        let reference = NonZeroU32::new(3).expect("monument item");
        let definitions = |key: &str| match key {
            "oteryn:item.tibia.i4851" => Some(ItemDefinition {
                reference,
                solid: Some(true),
                blocks_projectile: true,
                pickupable: false,
                door: false,
            }),
            _ => fixture::items(key),
        };
        let facts = BundleFacts::palette(&bundle.manifest, definitions).expect("palette");
        assert_eq!(
            facts.override_blocks(EntryFacts {
                definition: MapDefinition::Item(reference),
                terrain_kind: None,
                appearance_id: 4851,
                blocks_projectile: true,
                pickupable: false,
                bound: false,
                count: 1,
                sub_type: 0,
            }),
            Some(true)
        );
    }

    #[test]
    fn quest_routes_load_locked_doors_and_pick_action() {
        use crate::map::door::DoorUse;
        use oteryn_world_bundle::sector::{Item, Tile};

        let (bytes, _) = fixture::bundle();
        let bundle = oteryn_world_bundle::bundle::read(&bytes).expect("source bundle");
        let mut facts = BundleFacts::palette(&bundle.manifest, fixture::items).expect("palette");
        let door_item = |key: &str| {
            let id = key
                .strip_prefix("oteryn:item.tibia.i")?
                .parse::<u32>()
                .ok()?;
            let open = matches!(id, 5099 | 5108 | 5112 | 7713 | 7716);
            Some(ItemDefinition {
                reference: NonZeroU32::new(id)?,
                solid: Some(!open),
                blocks_projectile: !open,
                pickupable: false,
                door: true,
            })
        };
        let mut push = |x, y, floor, appearance: u16, door| {
            let entry = PaletteEntry {
                key: format!("oteryn:item.tibia.i{appearance}"),
                family: Family::Item,
                id: u32::from(appearance) - 1,
                terrain: None,
            };
            let resolved = palette_facts(&entry, &door_item).expect("source appearance");
            std::sync::Arc::make_mut(&mut facts.palette)[3]
                .facts
                .appearance_id = resolved.facts.appearance_id;
            std::sync::Arc::make_mut(&mut facts.palette)[3].door_predicates =
                resolved.door_predicates;
            std::sync::Arc::make_mut(&mut facts.palette)[3].door = door;
            facts.push(
                &bundle.manifest,
                &Sector {
                    floor,
                    sx: x / 32,
                    sy: y / 32,
                    tiles: vec![Tile {
                        x,
                        y,
                        flags: 0,
                        house: 0,
                        zones: Vec::new(),
                        items: vec![
                            Item {
                                palette: 0,
                                depth: 0,
                                attrs: Attrs::default(),
                            },
                            Item {
                                palette: 3,
                                depth: 0,
                                attrs: Attrs::default(),
                            },
                        ],
                    }],
                },
                &mut BTreeSet::new(),
            );
            placement_key(TilePos { x, y, floor }, 1).expect("placement")
        };
        let doors = [
            (32645, 31906, -3, 7714, 3800),
            (32600, 31926, -6, 7711, 3801),
            (32450, 31967, -10, 5106, 3802),
            (32452, 31972, -10, 5097, 3802),
            (32456, 31972, -10, 5097, 3802),
            (32457, 31966, -10, 5106, 3802),
            (32602, 31975, -14, 7714, 3802),
            (32603, 31975, -14, 7714, 3802),
            (32624, 31929, -3, 7714, 3802),
        ]
        .map(|(x, y, z, id, action)| {
            let closed = u32::from(id);
            let door = palette_door(
                &format!("oteryn:item.tibia.i{id}"),
                closed,
                closed,
                &door_item,
            );
            (push(x, y, z, id, door), action)
        });
        let level_door = push(
            33085,
            31650,
            -10,
            5111,
            palette_door("oteryn:item.tibia.i5111", 5111, 5111, &door_item),
        );
        let pick_tile = push(33081, 31651, -11, 355, PaletteDoor::No);
        facts.finish();

        for (key, action) in doors {
            assert_eq!(
                facts.doors().toggle(key, 0, false, 100, false),
                Some(DoorUse::Locked)
            );
            assert_eq!(
                facts.doors().use_key(key, 0, action + 1),
                Some(DoorUse::Locked)
            );
            assert_eq!(
                facts.doors().use_key(key, 0, action),
                Some(DoorUse::Toggled {
                    revision: 1,
                    open: true
                })
            );
        }
        assert_eq!(
            facts.doors().toggle(level_door, 0, false, 59, false),
            Some(DoorUse::Locked)
        );
        assert_eq!(
            facts.doors().toggle(level_door, 0, false, 60, false),
            Some(DoorUse::Toggled {
                revision: 1,
                open: true
            })
        );
        let action = facts.terrain_tool_action(pick_tile).expect("pick target");
        assert_eq!(action, Some(101));
        let catalogue = crate::terrain_tools::crystal_core_bindings();
        let plan = crate::terrain_tools::dispatch(
            &catalogue,
            "oteryn:item.tibia.i3456",
            355,
            action,
            1_000,
        )
        .expect("source pick route");
        assert_eq!(plan.binding.transformed, 394);
        assert_eq!(plan.first_deadline_unix_ms, Some(301_000));
    }

    #[test]
    fn source_house_membership_keeps_adjacent_identities_and_refuses_ambiguity() {
        use oteryn_world_bundle::sector::Tile;
        let (bytes, _) = fixture::bundle();
        let bundle = oteryn_world_bundle::bundle::read(&bytes).expect("source bundle");
        let mut facts = BundleFacts::palette(&bundle.manifest, fixture::items).expect("palette");
        let tile = |x, house| Tile {
            x,
            y: 100,
            flags: 0,
            house,
            zones: Vec::new(),
            items: Vec::new(),
        };
        let at = |x| TilePos {
            x,
            y: 100,
            floor: -7,
        };
        let mut sector = Sector {
            floor: -7,
            sx: 0,
            sy: 0,
            tiles: vec![tile(100, 3437), tile(101, 3438), tile(102, 0)],
        };
        facts.push(&bundle.manifest, &sector, &mut BTreeSet::new());
        facts.finish();
        assert_eq!(facts.house_id(at(100)), Some(3437));
        assert_eq!(facts.house_id(at(101)), Some(3438));
        assert_eq!(facts.house_id(at(102)), None);
        assert_eq!(
            facts.house_id(TilePos {
                floor: -8,
                ..at(100)
            }),
            None
        );
        let tiles_by_house = |facts: &BundleFacts| {
            let tiles = facts.tiles_by_house();
            for (house, tiles) in &tiles {
                assert_eq!(*tiles, facts.house_tiles(*house).collect::<Vec<_>>());
            }
            tiles
        };
        assert_eq!(
            tiles_by_house(&facts),
            BTreeMap::from([(3437, vec![at(100)]), (3438, vec![at(101)])])
        );
        sector.tiles = vec![tile(100, 9999)];
        facts.push(&bundle.manifest, &sector, &mut BTreeSet::new());
        facts.finish();
        assert_eq!(facts.house_id(at(100)), None);
        assert!(facts.house_tile(at(100)));
        assert_eq!(facts.house_id(at(101)), Some(3438));
        assert_eq!(
            tiles_by_house(&facts),
            BTreeMap::from([(3438, vec![at(101)])])
        );
    }

    #[test]
    fn worldchg_thawing_added_identity_and_harvest_cas_survive_callback_reordering()
    -> Result<(), &'static str> {
        let (bytes, _) = fixture::bundle();
        let bundle = oteryn_world_bundle::bundle::read(&bytes).expect("source bundle");
        let items = |key: &str| {
            if matches!(key, "oteryn:item.tibia.i13842" | "oteryn:item.tibia.i13843") {
                fixture::items("item:coin")
            } else {
                fixture::items(key)
            }
        };
        let one = BundleFacts::palette(&bundle.manifest, items).expect("facts");
        let two = BundleFacts::palette(&bundle.manifest, items).expect("facts");
        let pos = TilePos {
            x: 32255,
            y: 31079,
            floor: -5,
        };
        assert!(one.create_world_change_item(pos, 13842));
        let first = MapFacts::movement_items(&one, pos)[0];
        let view::EntrySource::Added(id) = first.source else {
            return Err("Added source");
        };
        assert!(two.create_movement_item(pos, 13842, 0, || true));
        let unrelated = MapFacts::movement_items(&two, pos)[0];
        assert!(two.create_world_change_item(pos, 13842));
        assert_eq!(MapFacts::movement_items(&two, pos)[1].source, first.source);
        assert_ne!(unrelated.source, first.source);
        assert_eq!(
            two.install_world_change_harvest_state(id.get(), 1, 13843),
            Some(true)
        );
        assert_eq!(
            MapFacts::movement_items(&two, pos)[1].facts.appearance_id,
            13843
        );
        assert_eq!(MapFacts::object_revision(&two, id.get()), 1);
        assert!(two.create_world_change_item(pos, 13842));
        assert_eq!(MapFacts::movement_items(&two, pos).len(), 2);
        assert_eq!(
            MapFacts::movement_items(&two, pos)[1].facts.appearance_id,
            13843
        );
        assert_eq!(
            two.install_world_change_harvest_state(id.get(), 1, 13842),
            Some(false)
        );
        assert_eq!(
            two.install_world_change_harvest_state(id.get(), 2, 13842),
            Some(true)
        );
        assert_eq!(
            two.install_world_change_harvest_state(id.get(), 1, 13843),
            Some(true)
        );
        assert_eq!(
            MapFacts::movement_items(&two, pos)[1].facts.appearance_id,
            13842
        );
        assert_eq!(MapFacts::movement_items(&two, pos)[0], unrelated);
        Ok(())
    }

    #[test]
    fn srx3_house_effects_share_one_queue_but_never_cross_scope_or_generation() {
        use crate::foundation::{RuntimeScopeRefV1, ScopeOwnershipGeneration, WorldId};
        let id = |n| {
            let mut id = [n; 16];
            id[6] = 0x70;
            id[8] = 0x80;
            id
        };
        let world = WorldId::decode(&id(1)).expect("world");
        let house = RuntimeScopeRefV1::Instance {
            world_id: world,
            instance_id: id(2),
        };
        let other_house = RuntimeScopeRefV1::Instance {
            world_id: world,
            instance_id: id(3),
        };
        let generation = ScopeOwnershipGeneration::new(1).expect("generation");
        let other_generation = ScopeOwnershipGeneration::new(2).expect("new generation");
        let (bytes, _) = fixture::bundle();
        let bundle = oteryn_world_bundle::bundle::read(&bytes).expect("source bundle");
        let facts = BundleFacts::palette(&bundle.manifest, fixture::items).expect("palette");
        let private = TilePos {
            x: 300,
            y: 301,
            floor: -7,
        };
        assert!(facts.emit_movement_effect(private, 11));
        assert!(facts.emit_scoped_movement_effect(house, generation, private, 13));
        assert_eq!(facts.movement_effects_since(0), vec![(1, private, 11)]);
        assert_eq!(
            facts.scoped_movement_effects_since(house, generation, 0),
            vec![(2, private, 13)]
        );
        assert!(
            facts
                .scoped_movement_effects_since(house, generation, 2)
                .is_empty()
        );
        assert!(
            facts
                .scoped_movement_effects_since(other_house, generation, 0)
                .is_empty()
        );
        assert!(
            facts
                .scoped_movement_effects_since(house, other_generation, 0)
                .is_empty()
        );
        for _ in 0..512 {
            assert!(facts.emit_movement_effect(private, 11));
        }
        assert!(
            facts
                .scoped_movement_effects_since(house, generation, 0)
                .is_empty(),
            "scoped entries share the existing bounded queue eviction"
        );
        assert_eq!(facts.movement_effects_since(0).len(), 512);
    }

    #[test]
    fn world_change_item_is_added_without_an_effect() {
        let (bytes, _) = fixture::bundle();
        let bundle = oteryn_world_bundle::bundle::read(&bytes).expect("source bundle");
        let items = |key: &str| {
            if key == "oteryn:item.tibia.i13842" {
                fixture::items("item:coin")
            } else {
                fixture::items(key)
            }
        };
        let facts = BundleFacts::palette(&bundle.manifest, items).expect("palette");
        let pos = TilePos {
            x: 32_255,
            y: 31_079,
            floor: -5,
        };
        assert!(facts.create_world_change_item(pos, 13_842));
        let entries = MapFacts::movement_items(&facts, pos);
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].facts.appearance_id, 13_842);
        assert!(facts.movement_effects_since(0).is_empty());
        assert!(!facts.create_world_change_item(pos, 1));
        assert_eq!(MapFacts::movement_items(&facts, pos).len(), 1);
    }

    #[test]
    fn movement_item_removal_keeps_other_items_and_pinned_views() {
        let (bytes, _) = fixture::bundle();
        let bundle = oteryn_world_bundle::bundle::read(&bytes).expect("source bundle");
        let items = |key: &str| {
            if key == "oteryn:item.tibia.i435" || key == "oteryn:item.tibia.i13842" {
                fixture::items("item:coin")
            } else {
                fixture::items(key)
            }
        };
        let facts = BundleFacts::palette(&bundle.manifest, items).expect("palette");
        let pos = TilePos {
            x: 32482,
            y: 32170,
            floor: -14,
        };
        assert!(facts.create_movement_item(pos, 435, 0, || true));
        assert!(facts.create_movement_item(pos, 435, 0, || true));
        assert!(facts.create_movement_item(pos, 13842, 0, || true));
        let pinned = facts.pinned();
        let first = MapFacts::movement_items(&facts, pos)[0].source;
        let first_id = match first {
            view::EntrySource::Added(id) => Some(id),
            _ => None,
        }
        .expect("volatile sewer");
        assert!(!facts.remove_movement_item(pos, first_id.get(), 1));
        assert!(facts.remove_movement_item(pos, first_id.get(), 435));
        let remaining = MapFacts::movement_items(&facts, pos);
        assert_eq!(remaining.len(), 2);
        assert_ne!(remaining[0].source, first);
        assert_eq!(remaining[0].facts.appearance_id, 435);
        assert_eq!(remaining[1].facts.appearance_id, 13842);
        let second_id = match remaining[0].source {
            view::EntrySource::Added(id) => Some(id),
            _ => None,
        }
        .expect("volatile sewer");
        assert!(facts.remove_movement_item(pos, second_id.get(), 435));
        assert!(!facts.remove_movement_item(pos, second_id.get(), 435));
        assert_eq!(MapFacts::movement_items(&facts, pos).len(), 1);
        assert_eq!(MapFacts::movement_items(&pinned, pos).len(), 3);
        assert!(facts.movement_effects_since(0).is_empty());
    }

    #[test]
    fn a_pushed_movement_item_keeps_its_key_and_lies_on_top() {
        let (bytes, _) = fixture::bundle();
        let bundle = oteryn_world_bundle::bundle::read(&bytes).expect("source bundle");
        let items = |key: &str| {
            if key == "oteryn:item.tibia.i435" || key == "oteryn:item.tibia.i13842" {
                fixture::items("item:coin")
            } else {
                fixture::items(key)
            }
        };
        let facts = BundleFacts::palette(&bundle.manifest, items).expect("palette");
        let from = TilePos {
            x: 32482,
            y: 32170,
            floor: -14,
        };
        let to = TilePos { x: 32483, ..from };
        assert!(facts.create_movement_item(to, 13842, 0, || true));
        let key = facts.place_movement_item(from, 435).expect("item");
        assert!(!facts.move_movement_item(key, to, from), "wrong source");
        assert!(!facts.move_movement_item(key + 1, from, to), "unknown key");
        assert!(facts.move_movement_item(key, from, to));
        assert!(MapFacts::movement_items(&facts, from).is_empty());
        let there: Vec<_> = MapFacts::movement_items(&facts, to)
            .iter()
            .map(|entry| entry.facts.appearance_id)
            .collect();
        assert_eq!(there, [13842, 435]);
        assert_eq!(
            MapFacts::movement_item(&facts, key).map(|(pos, _)| pos),
            Some(to)
        );
        assert!(!facts.move_movement_item(key, from, to), "a repeat");
    }

    #[test]
    fn qn5_feroxa_trap_counterparts_resolve_without_a_base_placement()
    -> Result<(), Box<dyn std::error::Error>> {
        let (bytes, _) = fixture::bundle();
        let bundle = oteryn_world_bundle::bundle::read(&bytes)?;
        let items = |key: &str| {
            if matches!(key, "oteryn:item.tibia.i22059" | "oteryn:item.tibia.i22074") {
                let mut definition = fixture::items("item:coin")?;
                definition.pickupable = key.ends_with("22074");
                Some(definition)
            } else {
                fixture::items(key)
            }
        };
        let facts =
            BundleFacts::palette(&bundle.manifest, items).map_err(|error| format!("{error:?}"))?;
        let open = facts
            .movement_item_facts(22059)
            .ok_or("unplaced open trap counterpart")?;
        let closed = facts
            .movement_item_facts(22074)
            .ok_or("unplaced closed trap counterpart")?;
        assert!(!open.pickupable);
        assert!(closed.pickupable);
        Ok(())
    }

    #[test]
    fn gnome_daily_callback_replacements_resolve_without_a_base_placement()
    -> Result<(), Box<dyn std::error::Error>> {
        let (bytes, _) = fixture::bundle();
        let bundle = oteryn_world_bundle::bundle::read(&bytes)?;
        let items = |key: &str| match key {
            "oteryn:item.tibia.i15800"
            | "oteryn:item.tibia.i19213"
            | "oteryn:item.tibia.i19379" => {
                let mut definition = fixture::items("item:coin")?;
                definition.pickupable = false;
                Some(definition)
            }
            _ => fixture::items(key),
        };
        let facts =
            BundleFacts::palette(&bundle.manifest, items).map_err(|error| format!("{error:?}"))?;
        let key = placement_key(
            TilePos {
                x: 7,
                y: 0,
                floor: -7,
            },
            1,
        )
        .ok_or("placement")?;
        for appearance in [15800, 19213, 19379] {
            let replacement = facts
                .quest_callback_replacement(key, appearance)
                .ok_or_else(|| format!("unplaced quest callback replacement {appearance}"))?;
            assert_eq!(replacement.appearance_id, appearance);
            assert!(!replacement.pickupable);
        }
        Ok(())
    }

    #[test]
    fn terrain_tool_action_never_admits_a_dropped_teleport_or_unique_binding() {
        let key = placement_key(
            TilePos {
                x: 7,
                y: 0,
                floor: -7,
            },
            1,
        )
        .expect("placement");
        let mut facts = BundleFacts::default();
        std::sync::Arc::make_mut(&mut facts.placements).push((
            key,
            Placement {
                palette: 0,
                bound: true,
                fixed_reward: false,
                dropped: true,
                count: 1,
                sub_type: 0,
                attrs: Attrs {
                    action: Some(101),
                    ..Attrs::default()
                },
                pickup: Err(pickup::Ineligible::NotPickupable),
            },
        ));
        assert_eq!(facts.terrain_tool_action(key), None);
        std::sync::Arc::make_mut(&mut facts.placements)[0].1.dropped = false;
        assert_eq!(facts.terrain_tool_action(key), Some(Some(101)));
        std::sync::Arc::make_mut(&mut facts.placements)[0]
            .1
            .attrs
            .unique = Some(1);
        assert_eq!(facts.terrain_tool_action(key), None);
    }

    #[test]
    fn terrain_projection_admits_only_the_bound_cask_pair_and_existing_pick_action() {
        let key = placement_key(
            TilePos {
                x: 7,
                y: 0,
                floor: -7,
            },
            1,
        )
        .expect("placement");
        for (action, source, target, allowed) in [
            (40041, 4848, 3134, true),
            (40041, 4848, 4848, true),
            (40041, 3696, 3134, false),
            (40042, 4848, 3134, false),
            (40041, 4848, 5462, false),
            (101, 354, 394, true),
        ] {
            let before = EntryFacts {
                definition: MapDefinition::Item(NonZeroU32::MIN),
                terrain_kind: None,
                appearance_id: source,
                blocks_projectile: false,
                pickupable: false,
                bound: true,
                count: 1,
                sub_type: 0,
            };
            let mut facts = BundleFacts::default();
            std::sync::Arc::make_mut(&mut facts.palette).push(PaletteFacts {
                static_surface: false,
                family: Family::Item,
                id: 0,
                facts: before,
                ground_speed: None,
                solid: false,
                door: PaletteDoor::No,
                door_predicates: DoorPredicates::default(),
            });
            std::sync::Arc::make_mut(&mut facts.placements).push((
                key,
                Placement {
                    palette: 0,
                    bound: true,
                    fixed_reward: false,
                    dropped: false,
                    count: 1,
                    sub_type: 0,
                    attrs: Attrs {
                        action: Some(action),
                        ..Attrs::default()
                    },
                    pickup: Err(pickup::Ineligible::NotPickupable),
                },
            ));
            assert_eq!(
                facts.install_terrain_state(
                    key,
                    1,
                    EntryFacts {
                        appearance_id: target,
                        ..before
                    }
                ),
                allowed,
                "action={action} source={source} target={target}"
            );
        }
    }
}
