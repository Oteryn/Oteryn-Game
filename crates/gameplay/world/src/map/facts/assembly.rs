#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct MovementAppearances {
    items: Vec<u16>,
    additional_items: Vec<u16>,
    static_surfaces: Vec<u16>,
    seal_action: u16,
    seal_text_limit: usize,
}

static MOVEMENT_APPEARANCES: std::sync::LazyLock<Result<MovementAppearances, serde_json::Error>> =
    std::sync::LazyLock::new(|| {
        serde_json::from_str(include_str!(
            "../../../../../../content/quests/world-callbacks/movement-appearances.json"
        ))
    });

#[test]
fn movement_appearances_load() -> Result<(), &'static str> {
    let rows = MOVEMENT_APPEARANCES
        .as_ref()
        .map_err(|_| "invalid movement appearances")?;
    for group in [&rows.items, &rows.additional_items, &rows.static_surfaces] {
        assert!(!group.is_empty() && !group.contains(&0));
    }
    Ok(())
}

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
        let light_period_items =
            oteryn_gameplay_quests::quest::world_callbacks::light_period::shared_items()
                .map_err(|error| LoadError::Bundle(oteryn_world_bundle::Error::Format(error)))?;
        let appearances = MOVEMENT_APPEARANCES
            .as_ref()
            .map_err(|_| FactsRefusal::ItemReference)?;
        let mut movement_solidities = BTreeMap::new();
        let mut movement_definitions: BTreeMap<_, _> = appearances
            .items
            .iter()
            .copied()
            .chain(light_period_items.iter().map(|item| item.appearance))
            .chain(oteryn_gameplay_quests::quest::world_callbacks::TARGETS)
            .chain(oteryn_gameplay_quests::quest::world_callbacks::FUSE_ITEMS)
            .chain(appearances.additional_items.iter().copied())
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
        for &appearance in &appearances.static_surfaces {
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
        // A timed tool transform can light an object whose lit form is never placed
        // on the base map (authored-world-callbacks.json, Ferumbras basins).
        let callbacks = oteryn_gameplay_quests::quest::world_callbacks::embedded_callbacks()
            .map_err(|error| LoadError::Bundle(oteryn_world_bundle::Error::Format(error)))?;
        let mut shown_later = oteryn_gameplay_quests::quest::creature_steps::shown_later();
        shown_later.extend(callbacks.iter().filter_map(|row| row.effects.transform));
        shown_later.extend(callbacks.iter().filter_map(|row| {
            row.effects.reset_after_ms?;
            let tool = row
                .item_on_target
                .as_ref()
                .filter(|tool| tool.selected_instance)?;
            tool.target_replacement.or(row.effects.transform)
        }));
        for appearance in shown_later {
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
            palette: Arc::new(palette),
            movement_definitions,
            movement_solidities,
            movement_blocks,
            ids: unique,
            placements: Arc::default(),
            depot_towns: BTreeSet::new(),
            map_source_items: Arc::default(),
            map_source_children: Arc::default(),
            unsupported_source_containers: BTreeSet::new(),
            houses: Arc::default(),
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
            // The palette gives a speed only to a ground, also to one under an Item key.
            Some((_, after)) if Some(*after) != phase_ground => self
                .override_palette(*after)
                .and_then(|entry| entry.ground_speed)
                .unwrap_or(0),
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
                Arc::make_mut(&mut self.houses).push((pos, tile.house));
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
                // Grant a move handle only when the mint can retain the inscription.
                let parchment_seal =
                    key == oteryn_gameplay_items::map_pickup::PARCHMENT_SEAL_PLACEMENT;
                let written = item.attrs.text.is_some()
                    && (parchment_seal || item.attrs.action.is_none())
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
                                && oteryn_gameplay_items::map_pickup::written_item(key, &entry.key)
                        })
                    && inscription_attributes(&item.attrs);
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
                    bound: !written && (dropped || bound(&item.attrs) || fixed_reward),
                    fixed_reward,
                    dropped,
                    count: item
                        .attrs
                        .count
                        .filter(|count| (1..=100).contains(count))
                        .unwrap_or(1),
                    sub_type: item.attrs.charges.unwrap_or(0),
                    attrs: item.attrs.clone(),
                    pickup: if written && parchment_seal {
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
                    Arc::make_mut(&mut self.placements).push((key, placement));
                }
            }
            if blocks {
                blocked.insert(pos);
            }
        }
    }

    /// Orders the recorded placements and house tiles for lookup.
    pub fn finish(&mut self) {
        let placements = Arc::make_mut(&mut self.placements);
        placements.sort_unstable_by_key(|(key, _)| *key);
        placements.shrink_to_fit();
        let houses = Arc::make_mut(&mut self.houses);
        houses.sort_unstable();
        houses.dedup();
        houses.shrink_to_fit();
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

fn inscription_attributes(attrs: &Attrs) -> bool {
    let Ok(facts) = MOVEMENT_APPEARANCES.as_ref() else {
        return false;
    };
    attrs.count.is_none_or(|count| count == 1)
        && attrs
            .action
            .is_none_or(|action| action == facts.seal_action)
        && attrs.unique.is_none()
        && attrs.door.is_none()
        && attrs.depot.is_none()
        && attrs.teleport.is_none()
        && attrs.description.is_none()
        && attrs.charges.is_none()
        && attrs
            .text
            .as_ref()
            .is_some_and(|text| !text.is_empty() && text.len() <= facts.seal_text_limit)
}
