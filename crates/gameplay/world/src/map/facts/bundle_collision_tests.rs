    fn item_solid(key: &str) -> bool {
        let entry = PaletteEntry {
            key: key.into(),
            family: Family::Item,
            id: 0,
            terrain: None,
        };
        let definition = |_: &str| {
            Some(ItemDefinition {
                reference: NonZeroU32::MIN,
                solid: None,
                blocks_projectile: false,
                pickupable: false,
                door: false,
            })
        };
        palette_facts(&entry, &definition).expect("facts").solid
    }

    #[test]
    fn mimar_holy_portal_is_walkable_without_an_item_profile() {
        assert!(!item_solid("oteryn:item.tibia.i25056"));
    }

    #[test]
    fn explicit_transition_solidity_overrides_the_walkable_fallback() -> Result<(), String> {
        let entry = PaletteEntry {
            key: "oteryn:item.tibia.i25056".into(),
            family: Family::Item,
            id: 0,
            terrain: None,
        };
        for (solid, blocked) in [(None, false), (Some(true), true), (Some(false), false)] {
            let facts = palette_facts(&entry, &|_| {
                Some(ItemDefinition {
                    reference: NonZeroU32::MIN,
                    solid,
                    blocks_projectile: false,
                    pickupable: false,
                    door: false,
                })
            })
            .map_err(|error| format!("Mimar holy portal: {error:?}"))?;
            assert_eq!(facts.solid, blocked, "profile solidity {solid:?}");
        }
        Ok(())
    }

    #[test]
    fn cursed_crystal_stair_inherits_the_source_collision_fact() {
        let source: serde_json::Value = serde_json::from_str(include_str!(
            "../../../../../../content/world/objects/objects-06000-06499.json"
        ))
        .expect("WorldObject catalogue");
        let stair = source["records"]
            .as_array()
            .expect("WorldObject records")
            .iter()
            .find(|record| record["identity"]["key"] == "oteryn:world-object.tibia.i19387")
            .expect("Cursed Crystal stair");
        let blocks = &stair["collision"]["blocks_movement"];
        assert_eq!(blocks["state"], "KNOWN");
        assert_eq!(blocks["value"], false);
        assert!(!item_solid(&TILES.cursed_crystal_stair));
    }

    #[test]
    fn kazordoon_hideout_archway_inherits_the_source_collision_facts() {
        let source: serde_json::Value = serde_json::from_str(include_str!(
            "../../../../../../content/world/objects/objects-00000-00499.json"
        ))
        .expect("WorldObject catalogue");
        let records = source["records"].as_array().expect("WorldObject records");
        for key in ARCHWAYS.kazordoon_archway {
            let object = key.replace(":item.", ":world-object.");
            let record = records
                .iter()
                .find(|record| record["identity"]["key"] == object)
                .expect("Kazordoon archway");
            let blocks = &record["collision"]["blocks_movement"];
            assert_eq!(blocks["state"], "KNOWN");
            assert_eq!(blocks["value"], false);
            assert!(!item_solid(key));
        }
    }

    #[test]
    fn item_transform_rotation_refuses_house_custody_bound_and_pickupable_items() {
        use oteryn_protocol_oteryn::world_object::UseDisposition;
        let pos = TilePos {
            x: 6,
            y: 0,
            floor: -7,
        };
        let key = placement_key(pos, 1).expect("key");
        let before = EntryFacts {
            definition: MapDefinition::Item(NonZeroU32::MIN),
            terrain_kind: None,
            appearance_id: 2358,
            blocks_projectile: false,
            pickupable: false,
            bound: false,
            count: 1,
            sub_type: 0,
        };
        let after = EntryFacts {
            appearance_id: 2359,
            ..before
        };
        for (house, before, after) in [
            (true, before, after),
            (
                false,
                EntryFacts {
                    bound: true,
                    ..before
                },
                after,
            ),
            (
                false,
                EntryFacts {
                    pickupable: true,
                    ..before
                },
                after,
            ),
            (
                false,
                before,
                EntryFacts {
                    pickupable: true,
                    ..after
                },
            ),
            (
                false,
                before,
                EntryFacts {
                    blocks_projectile: true,
                    ..after
                },
            ),
            (false, EntryFacts { count: 2, ..before }, after),
            (
                false,
                EntryFacts {
                    sub_type: 7,
                    ..before
                },
                after,
            ),
        ] {
            let mut facts = BundleFacts::default();
            if house {
                std::sync::Arc::make_mut(&mut facts.houses).push((pos, 1));
            }
            assert_eq!(
                facts.rotate_base(key, 0, before, after),
                UseDisposition::NothingToUse
            );
            assert_eq!(facts.object_revision(key), 0);
            assert!(facts.rotations.lock().expect("states").is_empty());
        }
    }

    /// A solid floor-change object keeps blocking; a plain item without the fact blocks too.
    #[test]
    fn solid_floor_change_objects_without_a_solidity_fact_block() {
        for key in SOLID_FLOOR_CHANGE.iter() {
            assert!(item_solid(&format!("oteryn:item.tibia.i{key}")), "{key}");
        }
        assert!(item_solid("oteryn:item.tibia.i100"));
        assert!(!item_solid("oteryn:item.tibia.i1950"));
        assert!(!item_solid("oteryn:item.tibia.i293"));
    }

    #[test]
    fn ghostship_ladder_1968_is_walkable_without_an_item_solidity_profile() {
        let ladder = "oteryn:item.tibia.i1968";
        let (bytes, bundle) = fixture::bundle_with_items(ladder, "item:coin");
        let base = crate::map::load(&bytes, &bundle).expect("base map");
        let pins = crate::map::boot::BootPins {
            map_revision: super::super::overlay::map_revision(&base),
            bundle,
            start: TilePos {
                x: 2,
                y: 0,
                floor: -7,
            },
        };
        let world_id = WorldId::decode(&[1, 0, 0, 0, 0, 1, 0x70, 0, 0x80, 0, 0, 0, 0, 0, 0, 1])
            .expect("world");
        let channel_id = ChannelId::decode(&[1, 0, 0, 0, 0, 2, 0x70, 0, 0x80, 0, 0, 0, 0, 0, 0, 2])
            .expect("channel");
        let landing = TilePos {
            x: 6,
            y: 0,
            floor: -7,
        };
        for (solid, enterable) in [(None, true), (Some(true), false)] {
            let world = boot(&bytes, &pins, world_id, channel_id, |key| {
                if key == ladder {
                    fixture::items("item:box").map(|definition| ItemDefinition {
                        solid,
                        ..definition
                    })
                } else {
                    fixture::items(key)
                }
            })
            .expect("bundle with ladder");
            assert_eq!(
                world.enterable(landing),
                enterable,
                "profile solidity {solid:?}"
            );
        }
    }

    /// An Item entry routed to a `ground` Terrain record, or to a `border` the terrain catalogue
    /// proves walkable, does not block without a solidity fact (BOOT_WORLD_BUNDLE_REFUSED on the
    /// real World, where every ground is an Item key); an unwalkable or unknown border, a wall,
    /// any other Terrain kind and a stated solidity keep blocking.
    #[test]
    fn terrain_routed_grounds_and_walkable_borders_without_a_solidity_fact_do_not_block() {
        let facts = |key: &str, kind: Option<TerrainKind>, walkable: Option<bool>| {
            let solid = |solid: Option<bool>| {
                let entry = PaletteEntry {
                    key: key.into(),
                    family: Family::Item,
                    id: 0,
                    terrain: kind.map(|kind| oteryn_world_bundle::bundle::Terrain {
                        kind,
                        walkable,
                        ground_speed: (kind == TerrainKind::Ground).then_some(150),
                        blocks_projectile: None,
                    }),
                };
                let definition = move |_: &str| {
                    Some(ItemDefinition {
                        reference: NonZeroU32::MIN,
                        solid,
                        blocks_projectile: false,
                        pickupable: false,
                        door: false,
                    })
                };
                palette_facts(&entry, &definition).expect("facts").solid
            };
            assert!(solid(Some(true)), "stated solid {key} {kind:?}");
            solid(None)
        };
        let ground = Some(TerrainKind::Ground);
        let border = Some(TerrainKind::Border);
        assert!(
            !facts("oteryn:item.tibia.i4408", ground, Some(true)),
            "ground"
        );
        assert!(
            !facts("oteryn:item.tibia.i1109", border, None),
            "walkable border"
        );
        // The catalogue says these borders are not walkable: they keep blocking.
        for id in [30614, 4633, 439] {
            let key = format!("oteryn:item.tibia.i{id}");
            assert!(facts(&key, border, None), "unwalkable border {id}");
        }
        assert!(
            facts("oteryn:item.tibia.i1109", border, Some(false)),
            "stated unwalkable"
        );
        assert!(
            facts("item:border", border, None),
            "border without a catalogue id"
        );
        for kind in [
            TerrainKind::Wall,
            TerrainKind::Roof,
            TerrainKind::Field,
            TerrainKind::Common,
        ] {
            assert!(
                facts("oteryn:item.tibia.i4408", Some(kind), None),
                "{kind:?}"
            );
        }
        assert!(facts("oteryn:item.tibia.i4408", None, None), "plain item");
    }

    #[test]
    fn a_walkable_wall_layer_does_not_block_an_authored_transition() {
        for (key, family) in [
            ("oteryn:item.tibia.i11553", Family::Item),
            ("oteryn:terrain.tibia.i11553", Family::Terrain),
        ] {
            let mut facts = BundleFacts::default();
            for (walkable, solid) in [
                (Some(true), None),
                (Some(false), None),
                (None, None),
                (Some(true), Some(true)),
            ] {
                let entry = PaletteEntry {
                    key: key.into(),
                    family,
                    id: 0,
                    terrain: Some(oteryn_world_bundle::bundle::Terrain {
                        kind: TerrainKind::Wall,
                        walkable,
                        ground_speed: None,
                        blocks_projectile: None,
                    }),
                };
                let entry = palette_facts(&entry, &|_| {
                    Some(ItemDefinition {
                        reference: NonZeroU32::MIN,
                        solid,
                        blocks_projectile: false,
                        pickupable: false,
                        door: false,
                    })
                })
                .expect("qualified wall layer");
                std::sync::Arc::make_mut(&mut facts.palette).push(entry);
            }
            assert!(!facts.blocks(0), "{key}");
            assert!(facts.blocks(1), "{key}");
            assert!(facts.blocks(2), "{key}");
            if family == Family::Item {
                assert!(facts.blocks(3), "{key}");
            }
        }
    }

    /// The unwalkable-border list equals the terrain catalogue's `border` records whose
    /// `walkable` fact is not KNOWN true.
    #[test]
    fn unwalkable_border_list_matches_content() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .ancestors()
            .find(|root| root.join("workspace-boundaries.toml").is_file())
            .expect("workspace root")
            .join("content/world/terrain");
        let (mut found, mut borders) = (Vec::new(), 0);
        for entry in std::fs::read_dir(dir).expect("dir") {
            let path = entry.expect("entry").path();
            let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
            if !(name.starts_with("terrain-") && name.ends_with(".json")) {
                continue;
            }
            let value: serde_json::Value =
                serde_json::from_slice(&std::fs::read(&path).expect("read")).expect("json");
            for record in value["records"].as_array().expect("records") {
                if record["kind"]["value"] != "border" {
                    continue;
                }
                borders += 1;
                let walkable = &record["walkable"];
                if walkable["state"] == "KNOWN" && walkable["value"] == true {
                    continue;
                }
                let key = record["identity"]["key"].as_str().expect("key");
                found.push(
                    key.rsplit_once(".i")
                        .expect("id")
                        .1
                        .parse::<u16>()
                        .expect("n"),
                );
            }
        }
        found.sort_unstable();
        assert!(borders > found.len(), "borders {borders}");
        assert_eq!(found.as_slice(), UNWALKABLE_BORDERS.as_slice());
    }

    /// The solid list equals the JSON catalogue's `blocks_movement` floor-change objects.
    #[test]
    fn solid_floor_change_list_matches_content() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .ancestors()
            .find(|root| root.join("workspace-boundaries.toml").is_file())
            .expect("workspace root")
            .join("content/world/objects");
        let mut found = Vec::new();
        for entry in std::fs::read_dir(dir).expect("dir") {
            let path = entry.expect("entry").path();
            let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
            if !(name.starts_with("objects-") && name.ends_with(".json")) {
                continue;
            }
            let value: serde_json::Value =
                serde_json::from_slice(&std::fs::read(&path).expect("read")).expect("json");
            for record in value["records"].as_array().expect("records") {
                let blocks = &record["collision"]["blocks_movement"];
                if record["floor_change"]["state"] == "KNOWN"
                    && blocks["state"] == "KNOWN"
                    && blocks["value"] == true
                {
                    let key = record["identity"]["key"].as_str().expect("key");
                    found.push(
                        key.rsplit_once(".i")
                            .expect("id")
                            .1
                            .parse::<u16>()
                            .expect("n"),
                    );
                }
            }
        }
        found.sort_unstable();
        assert_eq!(found.as_slice(), SOLID_FLOOR_CHANGE.as_slice());
    }

    /// Production item definitions carry no solidity fact: a stair routed to an Item entry is
    /// still walkable through its catalogue floor change, a box without the fact still blocks.
    #[test]
    fn floor_change_items_without_a_solidity_fact_are_walkable() {
        let (bytes, load) = fixture::floor_bundle();
        let unknown = |key: &str| {
            fixture::floor_items(key).map(|definition| ItemDefinition {
                solid: None,
                ..definition
            })
        };
        let world = boot(
            &bytes,
            &fixture::floor_pins(load),
            WorldId::decode(&[1, 0, 0, 0, 0, 1, 0x70, 0, 0x80, 0, 0, 0, 0, 0, 0, 1]).expect("id"),
            ChannelId::decode(&[1, 0, 0, 0, 0, 2, 0x70, 0, 0x80, 0, 0, 0, 0, 0, 0, 2]).expect("id"),
            unknown,
        )
        .expect("boot");
        let at = |x, floor| TilePos { x, y: 0, floor };
        assert!(world.enterable(at(1, -8)), "east stair");
        assert!(!world.enterable(at(1, -7)), "box");
    }
