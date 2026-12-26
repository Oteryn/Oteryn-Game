impl BundleFacts {
    /// The facts of `manifest`'s palette. `item` serves the definition of an Item key.
    pub fn palette(
        manifest: &Manifest,
        item: impl Fn(&str) -> Option<ItemDefinition>,
    ) -> Result<Self, FactsRefusal> {
        let item = |key: &str| {
            let mut definition = item(key)?;
            if !definition.door
                && let Some(solid) = palette_appearance(key)
                    .and_then(super::door_registry::qualified_startup_door_solidity)
            {
                definition.door = true;
                definition.solid = Some(solid);
                definition.blocks_projectile = solid;
                definition.pickupable = false;
            }
            Some(definition)
        };
        let palette = manifest
            .palette
            .iter()
            .map(|entry| palette_facts(entry, &item))
            .collect::<Result<Vec<_>, _>>()?;
        let mut ids: Vec<(u32, u32)> = palette
            .iter()
            .enumerate()
            .map(|(index, entry)| (entry.id, index as u32))
            .collect();
        ids.sort_unstable();
        let mut unique: Vec<(u32, u32)> = Vec::with_capacity(ids.len());
        for (id, index) in ids {
            match unique.last_mut() {
                Some(last) if last.0 == id => last.1 = AMBIGUOUS,
                _ => unique.push((id, index)),
            }
        }
        // 188: spent Botany spider web (Crystal actions_fire_bug.lua:125-129).
        // 234, 2066 and the furniture: Tibia Tales destruction and construction outputs.
        // 430: occupied Lighthouse pressure plate (Crystal movement-stair.lua:6-16).
        // 7175/7177: stunned bear and pushed mammoth (Crystal action_horn.lua).
        // 3682, 12187, 12189: Bushwhacking entrance, laid net and captured merchant.
        // 4851, 4996: Ape City spent statue and jar (Crystal actions_mission9_snake_destroyer.lua).
        // 6389: the Lions Rock ritual fountain need not be placed in the loaded bundle.
        // 5658, 5687: the two Griffinclaw states can be absent from a selected region palette.
        // 6473, 6474: the timed Rottin wall repairs.
        // 167: open Koshei coffin (Crystal 201189f8 action_switch.lua:32).
        // 4851 and 4996: Banuta monument and broken amphora after Snake Destroyer strikes.
        // 7252: painted baby seal (Crystal actions_paint.lua:27), absent from the base palette.
        // 7845: the lava created by Crystal Brotherhood lever 3047.
        // 10840: Forgotten Knowledge portal after both Replica death counters fill.
        // 7872: the temporary Thieves Guild Cathedral wall note.
        // 9043: the seasonal Lightbringer's Basin.
        // 23815 and 23816: the grown birch and the seeded pot
        // (Crystal forgotten_knowledge/actions_plant.lua:414-428).
        // 7872: the temporary Thieves Guild Cathedral wall note.
        // 13842: W05b Thawing ice flower (Crystal thawing.lua:1).
        // 15800, 19213 and 19379: repaired crystal, charged pacifier and discharged monolith.
        // 19212: a spent Spike mound (Crystal actions_spirit_shovel.lua:19).
        // 17678 and 17680: Rafzan's smashed trunk and sign, restored by timer.
        // 25783: Raven Herb Bush, created at night and removed on sunrise.
        // 25797: the free fairy appears until the source's thirty-second reset.
        let light_period_items =
            oteryn_gameplay_quests::quest::world_callbacks::light_period::shared_items()
                .map_err(|error| LoadError::Bundle(oteryn_world_bundle::Error::Format(error)))?;
        // 50244: the lit mainland Monk shrine (Crystal actions_mainland_shrines.lua).
        let mut movement_solidities = BTreeMap::new();
        let mut movement_definitions: BTreeMap<_, _> = [
            167, 188, 189, 216, 430, 435, 1025, 1772, 1841, 1949, 2118, 2119, 2120, 2184, 3145,
            3146, 3514, 3682, 4851, 4996, 5022, 5658, 5687, 5858, 6389, 6473, 6474, 6966, 7175,
            7177, 7181, 7252, 7845, 7872, 8524, 9043, 9125, 9126, 9929, 9933, 9934, 9935, 9936,
            9937, 9938, 9939, 10186, 10187, 10840, 12187, 12189, 12369, 12506, 12511, 12935, 13842,
            13843, 13976, 14018, 14020, 14053, 14055, 14064, 14074, 14076, 14077, 14163, 14164,
            14255, 15800, 17678, 17680, 17939, 19212, 19213, 19379, 21804, 21805, 21812, 22059,
            22074, 23815, 23816, 25051, 25783, 25797, 26077, 26087, 26100, 39949, 42075, 49362,
            50244,
        ]
        .into_iter()
        .chain(6594..=6608)
        .chain(light_period_items.iter().map(|item| item.appearance))
        .chain(oteryn_gameplay_quests::quest::world_callbacks::TARGETS)
        .chain(oteryn_gameplay_quests::quest::world_callbacks::FUSE_ITEMS)
        // The body of a staged quest death, both forms of the large seashell and a special
        // firework that burns (Crystal special_firework_rocket.lua:2).
        .chain([4240, 197, 198, 30_329])
        .chain([234, 2066, 2374, 2904, 2979, 2998, 3485])
        .filter_map(|id| {
            let definition = item(&format!("oteryn:item.tibia.i{id}"))?;
            movement_solidities.insert(id, definition.solid.unwrap_or(true));
            Some((
                id,
                EntryFacts {
                    definition: MapDefinition::Item(definition.reference),
                    terrain_kind: None,
                    appearance_id: id,
                    blocks_projectile: definition.blocks_projectile,
                    pickupable: definition.pickupable,
                    bound: false,
                    count: 1,
                    sub_type: 0,
                },
            ))
        })
        .collect();
        // These fixed projections appear only after their World callbacks.
        // Use the same source record as the native bundle palette.
        for appearance in [
            1722, 1723, 38644, 38648, 38850, 39140, 39146, 39390, 39570, 44598, 53682, 54572,
            54573, 54574, 54575, 54636,
        ] {
            let key = format!("oteryn:world-object.tibia.i{appearance}");
            let surface = crate::content::qualified_static_surface(&key)
                .ok_or(FactsRefusal::ItemReference)?;
            let id = crate::content::static_surface_definition_id(&key)
                .ok_or(FactsRefusal::ItemReference)?;
            let projected = palette_facts(
                &PaletteEntry {
                    key,
                    id,
                    family: Family::Terrain,
                    terrain: Some(oteryn_world_bundle::bundle::Terrain {
                        kind: TerrainKind::Common,
                        walkable: None,
                        ground_speed: None,
                        blocks_projectile: Some(surface.blocks_projectile),
                    }),
                },
                &item,
            )?;
            movement_definitions.insert(appearance, projected.facts);
            movement_solidities.insert(appearance, projected.solid);
        }
        // Quest rows put these on the map later. An appearance that the base palette has keeps
        // the palette's own facts.
        for appearance in oteryn_gameplay_quests::quest::creature_steps::shown_later() {
            if movement_definitions.contains_key(&appearance)
                || palette
                    .iter()
                    .any(|entry| entry.facts.appearance_id == appearance)
            {
                continue;
            }
            let Some(definition) = item(&format!("oteryn:item.tibia.i{appearance}")) else {
                continue;
            };
            movement_solidities.insert(appearance, definition.solid.unwrap_or(true));
            movement_definitions.insert(
                appearance,
                EntryFacts {
                    definition: MapDefinition::Item(definition.reference),
                    terrain_kind: None,
                    appearance_id: appearance,
                    blocks_projectile: definition.blocks_projectile,
                    pickupable: definition.pickupable,
                    bound: false,
                    count: 1,
                    sub_type: 0,
                },
            );
        }
        let mut movement_blocks: BTreeMap<_, _> = movement_definitions
            .keys()
            .filter_map(|id| Some((*id, item(&format!("oteryn:item.tibia.i{id}"))?.solid?)))
            .collect();
        // These source-backed appearances have no base placements or movable Item policy.
        const CHYLLFROEST_APPEARANCES: &str = include_str!(
            "../../../../../../content/quests/world-callbacks/tinder-box-appearances.json"
        );
        if let Ok(replacements) =
            serde_json::from_str::<Vec<(u16, bool, bool)>>(CHYLLFROEST_APPEARANCES)
        {
            for (appearance, solid, blocks_projectile) in replacements {
                let Some(definition) = item(&format!("oteryn:item.tibia.i{appearance}")) else {
                    continue;
                };
                movement_definitions.insert(
                    appearance,
                    EntryFacts {
                        definition: MapDefinition::Item(definition.reference),
                        terrain_kind: None,
                        appearance_id: appearance,
                        blocks_projectile,
                        pickupable: false,
                        bound: false,
                        count: 1,
                        sub_type: 0,
                    },
                );
                movement_blocks.insert(appearance, solid);
                movement_solidities.insert(appearance, solid);
            }
        }
        Ok(Self {
            palette,
            movement_definitions,
            movement_solidities,
            movement_blocks,
            ids: unique,
            placements: Vec::new(),
            depot_towns: BTreeSet::new(),
            map_source_items: BTreeMap::new(),
            map_source_children: BTreeMap::new(),
            unsupported_source_containers: BTreeSet::new(),
            houses: Vec::new(),
            daily_variant_passages: BTreeSet::new(),
            house_doors: Vec::new(),
            doors: DoorBook::default(),
            door_entry: BTreeMap::new(),
            rotations: Mutex::default(),
            callbacks: Arc::default(),
            monster_steps: Mutex::default(),
        })
    }

    /// Whether palette entry `index` has blocking collision facts. An index
    /// outside the palette blocks.
    pub fn blocks(&self, index: u32) -> bool {
        self.palette
            .get(index as usize)
            .is_none_or(|entry| entry.solid)
    }

    /// Collision of a transformed entry whose exact definition and appearance
    /// already have qualified palette or native unplaced-state facts. Unknown targets cannot
    /// clear a blocker from the immutable base map.
    fn override_blocks(&self, after: EntryFacts) -> Option<bool> {
        if let (Some(qualified), Some(solid)) = (
            self.movement_definitions.get(&after.appearance_id),
            self.movement_solidities.get(&after.appearance_id),
        ) && qualified.definition == after.definition
            && qualified.terrain_kind == after.terrain_kind
            && qualified.blocks_projectile == after.blocks_projectile
        {
            return Some(*solid);
        }

        if self.movement_definitions.get(&after.appearance_id) == Some(&after)
            && let Some(blocked) = self.movement_blocks.get(&after.appearance_id)
        {
            return Some(*blocked);
        }
        self.override_palette(after).map(|entry| entry.solid)
    }

    fn override_palette(&self, after: EntryFacts) -> Option<&PaletteFacts> {
        let reference = match after.definition {
            MapDefinition::Item(reference) | MapDefinition::Terrain(reference) => reference,
        };
        let matches = |entry: &&PaletteFacts| {
            entry.facts.definition == after.definition
                && entry.facts.appearance_id == after.appearance_id
        };
        if let Some(entry) = self
            .unique_index(reference.get() - 1)
            .and_then(|index| self.palette.get(index as usize))
            .filter(matches)
        {
            return Some(entry);
        }
        let mut entries = self.palette.iter().filter(matches);
        let entry = entries.next()?;
        entries.next().is_none().then_some(entry)
    }

    fn projected_base_ground_speed(
        &self,
        callbacks: &CallbackStates,
        pos: TilePos,
        tile: TileView<'_>,
    ) -> u16 {
        let Some((ordinal, _)) = tile.ground() else {
            return 0;
        };
        placement_key(pos, ordinal).map_or(0, |key| {
            // The callback collision owner retains authored walkability unless it publishes
            // an explicit passability change for this ground placement.
            let walkable = callbacks
                .passable
                .get(&key)
                .copied()
                .unwrap_or(tile.walkable());
            self.projected_ground_speed(
                callbacks,
                key,
                (walkable, tile.stored_ground_speed()),
                None,
            )
        })
    }

    fn projected_ground_speed(
        &self,
        callbacks: &CallbackStates,
        key: u64,
        authored: (bool, u16),
        phase_ground: Option<EntryFacts>,
    ) -> u16 {
        if callbacks.hidden.contains(&key) {
            return 0;
        }
        let (walkable, stored) = authored;
        let stored = match callbacks.changed.get(&key) {
            Some((_, after)) if Some(*after) != phase_ground => {
                if after.terrain_kind != Some(TerrainKind::Ground) {
                    return 0;
                }
                self.override_palette(*after)
                    .and_then(|entry| entry.ground_speed)
                    .unwrap_or(0)
            }
            _ => stored,
        };
        view::effective_ground_speed(walkable, stored)
    }

    /// Records the placements, house tiles and doors of one sector of `manifest`, and adds to
    /// `blocked` the tiles one of whose top-level entries is a `wall` Terrain or a solid Item. A
    /// door entry does not block here: [`DoorBook`] answers it by its current state.
    pub fn push(&mut self, manifest: &Manifest, sector: &Sector, blocked: &mut BTreeSet<TilePos>) {
        for tile in &sector.tiles {
            let pos = TilePos {
                x: tile.x,
                y: tile.y,
                floor: sector.floor,
            };
            if tile.house != 0 {
                self.houses.push((pos, tile.house));
            }
            self.capture_nested_sources(pos, tile);
            let top = tile.items.iter().filter(|item| item.depth == 0);
            let mut blocks = false;
            for (ordinal, item) in top.enumerate() {
                let mut item = item.clone();
                let palette = self.palette.get(item.palette as usize);
                if let Some(entry) = palette
                    && tile
                        .items
                        .iter()
                        .filter(|other| other.depth == 0 && other.palette == item.palette)
                        .count()
                        == 1
                {
                    source_bindings::apply(
                        pos,
                        entry.facts.appearance_id,
                        tile.house,
                        &mut item.attrs,
                    );
                }
                let door = palette.map_or(PaletteDoor::No, |entry| entry.door);
                let DoorPredicates {
                    level,
                    quest,
                    authored_open,
                } = palette.map_or_else(DoorPredicates::default, |entry| entry.door_predicates);
                let action = item.attrs.action.filter(|action| *action > 0);
                let required_level = action
                    .filter(|_| level)
                    .map(|action| u32::from(action).saturating_sub(1000));
                let required_storage = action.filter(|_| quest);
                let key = u8::try_from(ordinal)
                    .ok()
                    .filter(|ordinal| *ordinal <= MAX_BASE_ORDINAL)
                    .and_then(|ordinal| placement_key(pos, ordinal));
                // Preserve the source House and door numbers before ordinary Channel door
                // classification deliberately seals House doors.
                if tile.house != 0
                    && door != PaletteDoor::No
                    && let Some(number) = item.attrs.door.filter(|number| *number != 0)
                {
                    self.house_doors.push((pos, tile.house, number, key));
                }
                // A dropped teleport is a bound, non-materialized placement, never a door.
                let dropped =
                    key.is_some_and(|key| manifest.dropped_teleports.binary_search(&key).is_ok());
                // Key and level door actions are interpreted by this owner. Quest and other
                // bindings retain their existing owner and remain sealed here.
                let key_action = matches!(door, PaletteDoor::Pair { key_door: true, .. })
                    && !bound_without_action(&item.attrs);
                let level_action = required_level.is_some()
                    && item.attrs.unique.is_none()
                    && item.attrs.door.is_none();
                let quest_action = required_storage.is_some()
                    && item.attrs.unique.is_none()
                    && item.attrs.door.is_none();
                let missing_predicate = (level || quest) && action.is_none();
                let door = if dropped
                    || missing_predicate
                    || (bound(&item.attrs) && !key_action && !level_action && !quest_action)
                {
                    PaletteDoor::No
                } else if tile.house != 0 && matches!(door, PaletteDoor::Pair { .. }) {
                    // A house door belongs to the house runtime, never to the channel DoorBook.
                    PaletteDoor::Sealed
                } else {
                    door
                };
                let closed_solid = self.blocks(item.palette)
                    && !(tile.house == 0
                        && !dropped
                        && self
                            .palette
                            .get(item.palette as usize)
                            .is_some_and(|entry| {
                                source_bindings::walkable_coal_basin_flame(
                                    pos,
                                    ordinal,
                                    entry.facts.appearance_id,
                                )
                            }));
                blocks |= closed_solid && door == PaletteDoor::No;
                let Some(key) = key else {
                    // A door beyond the ordinal reach cannot be named, so it blocks as a wall.
                    blocks |= closed_solid;
                    continue;
                };
                let tracked = matches!(door, PaletteDoor::Pair { .. });
                if !dropped && (tracked || authored_open) {
                    use door::DoorEntryRequirement::{Level, MissingAction, Storage};
                    let requirement = required_level
                        .map(Level)
                        .or_else(|| required_storage.map(Storage))
                        .or_else(|| missing_predicate.then_some(MissingAction));
                    if let Some(requirement) = requirement {
                        self.door_entry
                            .entry(pos)
                            .or_default()
                            .push(PlacedDoorEntry {
                                key,
                                tracked,
                                requirement,
                            });
                    }
                }
                let quest_bound = |appearance| {
                    item.attrs.unique.is_some_and(|unique| unique > 0)
                        || (tile.house == 0
                            && u8::try_from(ordinal).is_ok_and(|ordinal| {
                                let cell = BoundCell {
                                    x: pos.x,
                                    y: pos.y,
                                    floor: pos.floor,
                                };
                                is_fixed_native_reward_fixture(cell, ordinal, appearance)
                            }))
                };
                if let Some(appearance) = palette.map(|entry| entry.facts.appearance_id)
                    && door::walks_back(appearance, action, || quest_bound(appearance))
                {
                    self.door_entry
                        .entry(pos)
                        .or_default()
                        .push(PlacedDoorEntry {
                            key,
                            tracked: false,
                            requirement: door::DoorEntryRequirement::WalkBack,
                        });
                }
                match door {
                    PaletteDoor::Pair {
                        open,
                        closed_solid,
                        open_solid,
                        locked,
                        key_forms,
                        close_pose,
                        starts_open,
                        ..
                    } => {
                        self.doors.push(
                            key,
                            closed_solid,
                            open_solid,
                            open,
                            locked,
                            item.attrs.action,
                            required_level,
                            required_storage,
                        );
                        self.doors.set_key_forms(key_forms);
                        self.doors.set_close_pose(close_pose, starts_open);
                    }
                    PaletteDoor::Sealed => {
                        self.doors.push_sealed();
                        blocks |= closed_solid;
                    }
                    PaletteDoor::No => {}
                }
                let ordinal = ordinal as u8;
                // The exact map seal preserves its inscription through the durable mint.
                let parchment_seal = key
                    == oteryn_gameplay_items::map_pickup::PARCHMENT_SEAL_PLACEMENT
                    && tile.house == 0
                    && !dropped
                    && !self.map_source_children.contains_key(&key)
                    && !self.unsupported_source_containers.contains(&key)
                    && palette.is_some_and(|entry| entry.facts.pickupable)
                    && manifest
                        .palette
                        .get(item.palette as usize)
                        .is_some_and(|entry| {
                            entry.family == Family::Item
                                && entry.key
                                    == oteryn_gameplay_items::map_pickup::PARCHMENT_SEAL_ITEM
                        })
                    && parchment_seal_attributes(&item.attrs);
                let fixed_reward = tile.house == 0
                    && item.attrs == Attrs::default()
                    && self.palette.get(item.palette as usize).is_some_and(|p| {
                        p.facts.pickupable
                            && is_fixed_native_reward_fixture(
                                BoundCell {
                                    x: pos.x,
                                    y: pos.y,
                                    floor: pos.floor,
                                },
                                ordinal,
                                p.facts.appearance_id,
                            )
                    });
                let placement = Placement {
                    palette: item.palette,
                    bound: !parchment_seal && (dropped || bound(&item.attrs) || fixed_reward),
                    fixed_reward,
                    dropped,
                    count: item
                        .attrs
                        .count
                        .filter(|count| (1..=100).contains(count))
                        .unwrap_or(1),
                    sub_type: item.attrs.charges.unwrap_or(0),
                    attrs: item.attrs.clone(),
                    pickup: if parchment_seal {
                        Ok(1)
                    } else {
                        pickup::eligibility(
                            tile,
                            sector.floor,
                            ordinal,
                            palette.is_some_and(|entry| entry.facts.pickupable),
                            &manifest.dropped_teleports,
                        )
                        .map(|entry| entry.quantity)
                        .and_then(|quantity| {
                            if item.attrs.unique.is_some() {
                                Err(pickup::Ineligible::Unique)
                            } else if item.attrs.action.is_some() {
                                Err(pickup::Ineligible::Action)
                            } else {
                                Ok(quantity)
                            }
                        })
                    },
                };
                let plain = Placement {
                    palette: item.palette,
                    bound: false,
                    fixed_reward: false,
                    dropped: false,
                    count: 1,
                    sub_type: 0,
                    attrs: Attrs::default(),
                    pickup: self
                        .palette
                        .get(item.palette as usize)
                        .filter(|p| p.facts.pickupable)
                        .map_or(Err(pickup::Ineligible::NotPickupable), |_| Ok(1)),
                };
                let ambiguous = self
                    .palette
                    .get(item.palette as usize)
                    .is_none_or(|entry| self.unique_index(entry.id) != Some(item.palette));
                if placement != plain || ambiguous {
                    if let Some(town) = placement.attrs.depot {
                        self.depot_towns.insert(town);
                    }
                    self.placements.push((key, placement));
                }
            }
            if blocks {
                blocked.insert(pos);
            }
        }
    }

    /// Orders the recorded placements and house tiles for lookup.
    pub fn finish(&mut self) {
        self.placements.sort_unstable_by_key(|(key, _)| *key);
        self.placements.shrink_to_fit();
        self.houses.sort_unstable();
        self.houses.dedup();
        self.houses.shrink_to_fit();
        self.house_doors.sort_unstable();
        self.house_doors.shrink_to_fit();
        self.doors.finish();
    }

    /// Whether quest furniture sends a player back from `pos`, whatever doors stand there.
    #[cfg(any(test, feature = "test-support"))]
    pub fn qualification_walks_back(&self, pos: TilePos) -> bool {
        self.blocks_player_entry(pos, |requirement| {
            !matches!(requirement, door::DoorEntryRequirement::WalkBack)
        })
    }

    pub(super) fn blocks_player_entry(
        &self,
        pos: TilePos,
        admits: impl Fn(door::DoorEntryRequirement) -> bool,
    ) -> bool {
        self.door_entry.get(&pos).is_some_and(|doors| {
            doors.iter().any(
                |&PlacedDoorEntry {
                     key,
                     tracked,
                     requirement,
                 }| {
                    (!tracked || self.doors.open_at(key))
                        && !self.base_hidden(key)
                        && !admits(requirement)
                },
            )
        })
    }
}

fn parchment_seal_attributes(attrs: &Attrs) -> bool {
    attrs.count.is_none_or(|count| count == 1)
        && attrs.action.is_none_or(|action| action == 104)
        && attrs.unique.is_none()
        && attrs.door.is_none()
        && attrs.depot.is_none()
        && attrs.teleport.is_none()
        && attrs.description.is_none()
        && attrs.charges.is_none()
        && attrs
            .text
            .as_ref()
            .is_some_and(|text| !text.is_empty() && text.len() <= 7996)
}
