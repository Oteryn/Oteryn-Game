//! Physical projections join the existing Channel callback fact owner.
oteryn_gameplay_world_change::content_constants! {
    "../../../../../../content/movement/mage-tower.json",
    x: u16,
    y: u16,
    floor: i8,
    portal: u16,
}

use super::*;

/// Apply only after the existing World owner has resolved the current admitted
/// Mage stage in its fenced physical turn. `closed` is stage4, five minutes after
/// the credited Raging Mage death. Reset boots a fresh base map.
impl BundleFacts {
    pub fn project_mage_tower_entry(&self, base: &super::super::WorldBase, closed: bool) -> bool {
        let at = TilePos {
            x: FACTS.x,
            y: FACTS.y,
            floor: FACTS.floor,
        };
        if self.house_tile(at) {
            return false;
        }
        let Some(tile) = base.tile(at.x, at.y, at.floor) else {
            return false;
        };
        // Retained native B3: 12379 ground followed by10840 at top-level ordinal1.
        // The donor startup table assigns UID13405, but this B3 has no such attr.
        let ordinal = 1;
        let Some((&id, _)) = tile
            .ids()
            .iter()
            .zip(tile.depths())
            .filter(|(_, depth)| **depth == 0)
            .nth(usize::from(ordinal))
        else {
            return false;
        };
        let Some(key) = placement_key(at, ordinal) else {
            return false;
        };
        let Some(facts) = self.base_entry(at, ordinal, id) else {
            return false;
        };
        if facts.appearance_id != FACTS.portal {
            return false;
        }
        if self.base_hidden(key) == closed {
            return true;
        }
        // Existing callback owner atomically pairs visibility with this exact
        // source revision. It never changes the10842 exit's independent key.
        self.apply_quest_callback(
            key,
            self.object_revision(key),
            facts,
            &[key],
            &[],
            !closed,
            None,
        )
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used)]
    use super::*;

    #[test]
    fn ordered_use_projects_successive_jar_and_wall_states() {
        use oteryn_gameplay_world_change::counter::ordered_use::{State, mummy};
        use oteryn_world_bundle::{bundle, sector};

        let binding = mummy::bindings().expect("bindings");
        let [jar, wall] = [binding.jars[0], binding.walls[0]];
        let to_pos = |placement: mummy::Placement| {
            let [x, y, z] = placement.position;
            TilePos {
                x,
                y,
                floor: -i8::try_from(z).expect("floor"),
            }
        };
        let [jar_at, wall_at] = [to_pos(jar), to_pos(wall)];
        let (bytes, mut pins) = crate::map::boot::tests::bundle_with_items(
            "oteryn:item.tibia.i12511",
            "oteryn:item.tibia.i1603",
        );
        let mut manifest = bundle::read(&bytes).expect("fixture").manifest;
        manifest.world = bundle::Extent {
            min_x: jar_at.x.min(wall_at.x),
            min_y: jar_at.y.min(wall_at.y),
            // The World extent excludes its maximum coordinates.
            max_x: jar_at.x.max(wall_at.x) + 1,
            max_y: jar_at.y.max(wall_at.y) + 1,
            floors: vec![wall_at.floor, jar_at.floor],
        };
        let item = |palette| sector::Item {
            palette,
            depth: 0,
            attrs: Default::default(),
        };
        let mut sectors =
            [(jar_at, jar.ordinal, 3), (wall_at, wall.ordinal, 4)].map(|(at, ordinal, palette)| {
                bundle::Sector {
                    floor: at.floor,
                    sx: at.x / 32,
                    sy: at.y / 32,
                    tiles: vec![sector::Tile {
                        x: at.x,
                        y: at.y,
                        flags: 0,
                        house: 0,
                        zones: vec![],
                        items: vec![item(0); usize::from(ordinal)]
                            .into_iter()
                            .chain([item(palette)])
                            .collect(),
                    }],
                }
            });
        sectors.sort_by_key(bundle::order);
        let bytes = oteryn_world_bundle::writer::write(&manifest, &sectors, &Default::default())
            .expect("written");
        pins.digest = bundle::read(&bytes).expect("read").digest;
        let base = crate::map::load(&bytes, &pins).expect("base");
        let id = |seed| {
            let mut bytes = [seed; 16];
            bytes[6] = 0x70;
            bytes[8] = 0x80;
            bytes
        };
        let world = crate::map::boot::boot(
            &bytes,
            &crate::map::boot::BootPins {
                map_revision: crate::map::overlay::map_revision(&base),
                bundle: pins,
                start: jar_at,
            },
            crate::foundation::WorldId::decode(&id(51)).expect("world"),
            crate::foundation::ChannelId::decode(&id(52)).expect("channel"),
            |key| {
                let (reference, solid) = match key {
                    "oteryn:item.tibia.i12511" => (1, false),
                    "oteryn:item.tibia.i1603" => (2, true),
                    "oteryn:item.tibia.i12506" => (3, false),
                    "oteryn:item.tibia.i3514" => (4, true),
                    _ => return None,
                };
                Some(ItemDefinition {
                    reference: NonZeroU32::new(reference)?,
                    solid: Some(solid),
                    blocks_projectile: solid,
                    pickupable: false,
                    door: false,
                })
            },
        )
        .expect("boot");
        let facts = world.facts();
        let jar_key = placement_key(jar_at, jar.ordinal).expect("jar");
        assert_eq!(facts.mummy_jar_step(world.base(), jar_key), Some(0));
        let first = State {
            completed: 1,
            ..State::default()
        };
        assert!(facts.project_mummy_objects(world.base(), first, 10));
        let revision = facts.object_revision(jar_key);
        assert!(revision > 0);
        let final_jar = State {
            completed: mummy::RULES.steps,
            opened_ms: Some(20),
            ..State::default()
        };
        assert!(facts.project_mummy_objects(world.base(), final_jar, 20));
        assert_eq!(facts.object_revision(jar_key), revision);
        assert!(!facts.quest_callback_blocked(world.base(), wall_at, true));
        assert!(facts.project_mummy_objects(world.base(), final_jar, 20 + mummy::BARRIER_MS));
        assert!(facts.quest_callback_blocked(world.base(), wall_at, true));
        assert_eq!(facts.movement_items(wall_at).len(), 1);
        assert!(facts.project_mummy_objects(
            world.base(),
            State::default(),
            21 + mummy::BARRIER_MS
        ));
        assert!(facts.movement_items(wall_at).is_empty());
        assert!(facts.object_revision(jar_key) > revision);
    }

    #[test]
    fn worldchg_mage_phase_hides_only_native_entry_and_restores_it() {
        use oteryn_world_bundle::{bundle, sector};
        let (bytes, mut pins) = crate::map::boot::tests::bundle_with_items(
            "oteryn:item.tibia.i10840",
            "oteryn:item.tibia.i10842",
        );
        let mut manifest = bundle::read(&bytes).expect("fixture").manifest;
        manifest.world = bundle::Extent {
            min_x: 32942,
            min_y: 31527,
            max_x: 33144,
            max_y: 31593,
            floors: vec![-8, -2],
        };
        let item = |palette| sector::Item {
            palette,
            depth: 0,
            attrs: Default::default(),
        };
        let mut sectors = vec![
            bundle::Sector {
                floor: -2,
                sx: 33143 / 32,
                sy: 31527 / 32,
                tiles: vec![sector::Tile {
                    x: 33143,
                    y: 31527,
                    flags: 0,
                    house: 0,
                    zones: vec![],
                    items: vec![item(0), item(3)],
                }],
            },
            bundle::Sector {
                floor: -8,
                sx: 32942 / 32,
                sy: 31592 / 32,
                tiles: vec![sector::Tile {
                    x: 32942,
                    y: 31592,
                    flags: 0,
                    house: 0,
                    zones: vec![],
                    items: vec![item(0), item(0), item(4)],
                }],
            },
        ];
        sectors.sort_by_key(bundle::order);
        let bytes = oteryn_world_bundle::writer::write(&manifest, &sectors, &Default::default())
            .expect("written");
        pins.digest = bundle::read(&bytes).expect("read").digest;
        let base = crate::map::load(&bytes, &pins).expect("base");
        let id = |label| {
            let mut bytes = [label; 16];
            bytes[6] = 0x70;
            bytes[8] = 0x80;
            bytes
        };
        let world = crate::map::boot::boot(
            &bytes,
            &crate::map::boot::BootPins {
                map_revision: crate::map::overlay::map_revision(&base),
                bundle: pins,
                start: TilePos {
                    x: 33143,
                    y: 31527,
                    floor: -2,
                },
            },
            crate::foundation::WorldId::decode(&id(42)).expect("World"),
            crate::foundation::ChannelId::decode(&id(43)).expect("Channel"),
            |key| {
                Some(ItemDefinition {
                    reference: NonZeroU32::new(match key {
                        "oteryn:item.tibia.i10840" => 1,
                        "oteryn:item.tibia.i10842" => 2,
                        _ => return None,
                    })?,
                    solid: Some(false),
                    blocks_projectile: false,
                    pickupable: false,
                    door: false,
                })
            },
        )
        .expect("boot");
        let entry = placement_key(
            TilePos {
                x: 33143,
                y: 31527,
                floor: -2,
            },
            1,
        )
        .expect("entry");
        let exit = placement_key(
            TilePos {
                x: 32942,
                y: 31592,
                floor: -8,
            },
            2,
        )
        .expect("exit");
        let facts = world.facts();
        assert!(!facts.base_hidden(entry));
        assert!(facts.project_mage_tower_entry(world.base(), true));
        assert!(facts.base_hidden(entry));
        assert!(
            !facts.base_hidden(exit),
            "10842 escape always survives tower closure"
        );
        let revision = facts.object_revision(entry);
        assert!(facts.project_mage_tower_entry(world.base(), true));
        assert_eq!(
            facts.object_revision(entry),
            revision,
            "repeated projection is idempotent"
        );
        assert!(facts.project_mage_tower_entry(world.base(), false));
        assert!(!facts.base_hidden(entry));
        assert!(!facts.base_hidden(exit));
        assert!(facts.object_revision(entry) > revision);
    }
}
