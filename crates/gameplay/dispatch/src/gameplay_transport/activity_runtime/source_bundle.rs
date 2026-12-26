//! Materialize only a sealed, pinned donor capture through the existing bundle codec.
//! No rectangle is filled: absent donor tiles stay absent. Native Item references
//! are resolved anew against the same active generation as the qualified source room.
use crate::content::bosses::activity_template::PinnedActivitySourceRoom;
use crate::content::{ActiveGeneration, QualifiedNativeEntryRoom};
use crate::foundation::{ChannelId, RuntimeScopeRefV1, WorldId};
#[cfg(test)]
#[allow(unused_imports)]
use oteryn_world_bundle::bundle;
use sha2::Digest;
#[cfg(test)]
#[allow(unused_imports)]
use std::collections::BTreeMap;

#[cfg(test)]
#[allow(unused_imports)]
use oteryn_gameplay_dispatch_core::gameplay_transport::activity_runtime::source_bundle::Capture;
pub(in crate::gameplay_transport) use oteryn_gameplay_dispatch_core::gameplay_transport::activity_runtime::source_bundle::qualify_for_scope;

pub(in crate::gameplay_transport) fn qualify(
    room: &QualifiedNativeEntryRoom,
    source: PinnedActivitySourceRoom,
    active: &ActiveGeneration,
    world: WorldId,
    channel: ChannelId,
) -> Result<QualifiedNativeEntryRoom, ()> {
    qualify_for_scope(
        room,
        source,
        active,
        RuntimeScopeRefV1::channel(world, channel),
    )
}

#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
mod tests {
    use super::*;
    use crate::content::LogicalCell;
    use crate::map::boot::BundleCollisionIndexExt;

    #[test]
    fn srx3_soul_war_actual_content_qualifies_five_recipes_and_keeps_greed_closed()
    -> Result<(), String> {
        std::thread::Builder::new()
            .name("srx3-soul-war-entry-content".into())
            .stack_size(64 * 1024 * 1024)
            .spawn(exercise_soul_war_entry)
            .map_err(|error| error.to_string())?
            .join()
            .map_err(|_| "actual Soul War content qualification panicked".to_owned())?
    }

    fn exercise_soul_war_entry() -> Result<(), String> {
        use crate::content::bosses::activity_template::{
            ActivityTemplateRefusal, PinnedActivitySourceRoom as Room,
        };
        use crate::content::native_gameplay::{
            NativeGameplayInput, test_support::try_activate_input,
        };

        fn debug(error: impl std::fmt::Debug) -> String {
            format!("{error:?}")
        }
        let mut world_bytes = [89; 16];
        world_bytes[6] = 0x70;
        world_bytes[8] = 0x80;
        let world = oteryn_protocol_oteryn::WorldId::decode(&world_bytes).map_err(debug)?;
        let mut channel_bytes = world_bytes;
        channel_bytes[0] = 90;
        let channel = ChannelId::decode(&channel_bytes).map_err(debug)?;
        let manifest = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join(
            if env!("CARGO_PKG_NAME") == "oteryn-game-server" {
                "../../content/spells.manifest.json"
            } else {
                "../../../content/spells.manifest.json"
            },
        );
        // Keep the actual source world, profiles, source witnesses and reward rows.
        // No test policy or handwritten callback grant replaces their qualification.
        let input = NativeGameplayInput::from_manifest(&manifest).map_err(debug)?;
        let (controller, pin) = try_activate_input(world, &input).map_err(debug)?;
        let active = controller.active().ok_or("actual native activation")?;
        let native = active.native_gameplay().ok_or("actual native gameplay")?;
        let revision = native
            .training_formula()
            .ok_or("actual content revision")?
            .content_revision();
        assert!(native.qualifies_soul_war_callbacks(active.identity().server_artifact_digest()));

        // Crystal201189f lib/quests/soul_war.lua:286-478. Each role must reach its
        // own dedicated recipe, including Purple rather than a generic Mego alias.
        for (source, boss, creature, position, cooldown) in [
            (
                Room::GoshnarsMalice,
                "oteryn:boss.goshnar_s_malice",
                "oteryn:creature.goshnar_s_malice",
                [33709, 31599, 14],
                72_000,
            ),
            (
                Room::GoshnarsSpite,
                "oteryn:boss.goshnar_s_spite",
                "oteryn:creature.goshnar_s_spite",
                [33743, 31632, 14],
                72_000,
            ),
            (
                Room::GoshnarsHatred,
                "oteryn:boss.goshnar_s_hatred",
                "oteryn:creature.goshnar_s_hatred",
                [33744, 31599, 14],
                72_000,
            ),
            (
                Room::GoshnarsCruelty,
                "oteryn:boss.goshnar_s_cruelty",
                "oteryn:creature.goshnar_s_cruelty",
                [33856, 31866, 7],
                72_000,
            ),
            (
                Room::GoshnarsMegalomania,
                "oteryn:boss.goshnar_s_megalomania",
                "oteryn:creature.goshnar_s_megalomania_purple",
                [33710, 31634, 14],
                crate::content::bosses::activity_template::SOUL_WAR_FINAL_RETRY_SECONDS,
            ),
        ] {
            let captured = active
                .qualify_activity_source_room(pin.qualified_room(), source)
                .map_err(|error| format!("actual {source:?} source room: {error:?}"))?;
            // The production entry qualifier receives physical Bundle coordinates.
            // Use its existing codec/Map owner, including the source-z conversion.
            let room = qualify(&captured, source, active, world, channel)
                .map_err(|_| format!("actual {source:?} source bundle"))?;
            let template = active
                .qualify_soul_war_activity_template(&room, revision, source)
                .map_err(|error| format!("actual {source:?} dedicated recipe: {error:?}"))?;
            assert_eq!(template.boss_key(), boss);
            assert_eq!(template.creature_key(), creature);
            let [x, y, z] = position;
            assert_eq!(template.boss_position(), LogicalCell { x, y, z });
            assert_eq!(template.room().pinned_activity_source_room(), Some(source));
            assert_eq!(template.cooldown_seconds(), cooldown);
            assert_eq!(
                (
                    template.minimum_level(),
                    template.minimum_players(),
                    template.maximum_players(),
                    template.time_limit_seconds(),
                    template.after_kill_seconds(),
                ),
                (250, 1, 5, 1200, 60)
            );
            let runtime_pin = template.issue_runtime_pin(active).map_err(debug)?;
            assert_eq!(
                runtime_pin.server_artifact_digest(),
                active.identity().server_artifact_digest()
            );
            assert_eq!(
                runtime_pin.frame_binding_digest(),
                room.frame_binding().digest()
            );
            assert_eq!(
                runtime_pin.map_revision_digest(),
                room.map_revision_digest()
            );

            assert!(matches!(
                active.qualify_soul_war_activity_template(&room, revision, Room::GoshnarsGreed),
                Err(ActivityTemplateRefusal::SourceMapUnavailable)
            ));
        }

        let greed_source = active
            .qualify_activity_source_room(pin.qualified_room(), Room::GoshnarsGreed)
            .map_err(debug)?;
        let greed_room = qualify(&greed_source, Room::GoshnarsGreed, active, world, channel)
            .map_err(|_| "actual Greed source bundle")?;
        let greed_template = active
            .qualify_soul_war_activity_template(&greed_room, revision, Room::GoshnarsGreed)
            .map_err(|error| format!("accepted Greed source recipe: {error:?}"))?;
        assert_eq!(greed_template.boss_key(), "oteryn:boss.goshnar_s_greed");
        let native = active
            .native_gameplay()
            .ok_or("actual decoded native generation")?;
        let raw = native
            .creature_profiles()
            .records
            .iter()
            .find(|record| record.profile.target.key == "oteryn:creature.soul_sphere")
            .ok_or("actual raw Sphere record")?;
        let crate::content::ProjectV2AuthoringProfileData::Creature(raw_profile) =
            &raw.profile.data
        else {
            return Err("actual raw Sphere Creature profile".into());
        };
        assert_eq!(
            raw_profile.health,
            Some(15),
            "immutable compiled source evidence"
        );
        assert!(
            crate::content::native_soul_war_callbacks::qualifies_document(
                native.creature_profiles()
            )
        );
        let policy = native
            .policies()
            .policies()
            .iter()
            .find(|policy| policy.definition_key == "oteryn:creature.soul_sphere")
            .ok_or("actual decoded effective Sphere policy")?;
        let facts = native
            .reward_table()
            .encounter_facts("oteryn:creature.soul_sphere")
            .ok_or("actual decoded effective Sphere encounter facts")?;
        assert_eq!(
            facts.maximum_health,
            Some(15_000),
            "reward encounter facts share the qualified birth policy; raw source remains15"
        );
        assert_eq!(policy.definition_revision, "definition-r1");
        assert_eq!(
            policy.maximum_health, 15_000,
            "owner-selected effective health"
        );
        Ok(())
    }

    #[test]
    fn srx3_pinned_activity_bundle_preserves_real_tiles_and_decodes_map_window()
    -> Result<(), String> {
        let id = |seed| {
            let mut bytes = [seed; 16];
            bytes[6] = 0x70;
            bytes[8] = 0x80;
            bytes
        };
        let world = WorldId::decode(&id(1)).map_err(|error| format!("{error:?}"))?;
        let channel = ChannelId::decode(&id(2)).map_err(|error| format!("{error:?}"))?;
        let (controller, pin) =
            crate::content::native_gameplay::test_support::activated_with_loot_tables(world, None);
        let active = controller.active().ok_or("active content")?;
        for source in PinnedActivitySourceRoom::ALL {
            let room = active
                .qualify_activity_source_room(pin.qualified_room(), source)
                .map_err(|error| format!("{error:?}"))?;
            let bundle = qualify(&room, source, active, world, channel)
                .map_err(|_| format!("{} pinned source bundle", source.name()))?;
            assert_eq!(bundle.pinned_activity_source_room(), Some(source));
            let unqualified = room
                .bundle_view(
                    bundle.movement_cells().clone(),
                    bundle.frame_binding().digest(),
                    bundle.map_revision_digest(),
                    bundle.entry_start(),
                )
                .ok_or("generic bundle view")?;
            assert_eq!(
                unqualified.pinned_activity_source_room(),
                None,
                "generic map projection never carries a source encounter role"
            );
            if source == PinnedActivitySourceRoom::GoshnarsSpite {
                let native = active.native_gameplay().ok_or("actual native closure")?;
                assert!(
                    native.qualify_spite_global_event(&bundle).is_some(),
                    "sealed real Bundle retains immutable GlobalEvent DATA in its current geometry"
                );
                assert!(
                    native.qualify_spite_global_event(&unqualified).is_none(),
                    "generic Bundle projection grants no registered GlobalEvent role"
                );
            }
            if matches!(
                source,
                PinnedActivitySourceRoom::GoshnarsSpite
                    | PinnedActivitySourceRoom::GoshnarsHatred
                    | PinnedActivitySourceRoom::GoshnarsCruelty
                    | PinnedActivitySourceRoom::GoshnarsMegalomania
                    | PinnedActivitySourceRoom::CallbackRagiaz
            ) {
                let original = active
                    .qualify_ambient_xml_spawn_policy(&room)
                    .map_err(|error| format!("{} actual Source XML: {error:?}", source.name()))?;
                let projected = active
                    .qualify_ambient_xml_spawn_policy(&bundle)
                    .map_err(|error| format!("{} sealed Bundle XML: {error:?}", source.name()))?;
                assert_eq!(projected.role(), original.role());
                assert_eq!(projected.sources(), original.sources());
                assert_eq!(projected.pins()[2], bundle.frame_binding().digest());
                assert_eq!(projected.pins()[3], bundle.map_revision_digest());
                assert!(
                    active
                        .qualify_ambient_xml_spawn_policy(&unqualified)
                        .is_err(),
                    "generic projection cannot grant source XML registration"
                );
            }
            let crate::content::native_cell_lookup::NativeMovementCollisionIndex::Bundle(index) =
                bundle.movement_cells().index()
            else {
                return Err("activity did not use the real bundle owner".into());
            };
            let capture: Capture =
                serde_json::from_slice(source.bytes()).map_err(|error| error.to_string())?;
            let references: BTreeMap<_, _> = capture
                .source_identity_bindings
                .iter()
                .map(|binding| {
                    let id = binding
                        .external_id
                        .parse::<u32>()
                        .map_err(|error| error.to_string())?;
                    if crate::content::qualified_static_binding(
                        &binding.target.family,
                        &binding.target.key,
                        &binding.target.revision,
                        id,
                    ) {
                        return Ok((
                            id,
                            crate::content::static_surface_definition_id(&binding.target.key)
                                .ok_or("static source definition")?,
                        ));
                    }
                    let reference = active
                        .native_gameplay()
                        .and_then(|native| native.item_index())
                        .and_then(|index| {
                            index.definition_ref(
                                "Item",
                                &binding.target.key,
                                &binding.target.revision,
                            )
                        })
                        .ok_or("native source Item")?;
                    Ok((id, reference.get() - 1))
                })
                .collect::<Result<_, String>>()?;
            assert_eq!(index.map().overlay.base().tile_count(), capture.tiles.len());
            for tile in &capture.tiles {
                let [x, y, z] = tile.source_position;
                let actual = index
                    .map()
                    .overlay
                    .base()
                    .tile(x as u16, y as u16, -z as i8)
                    .ok_or("captured tile omitted")?;
                assert_eq!(
                    actual.ids(),
                    tile.items
                        .iter()
                        .map(|item| references[&item.server_item_id])
                        .collect::<Vec<_>>()
                );
                assert_eq!(
                    actual.depths(),
                    tile.items.iter().map(|item| item.depth).collect::<Vec<_>>()
                );
                for item in tile.items.iter().filter(|item| item.depth == 0) {
                    let Some(destination) = item.attributes.get("dest") else {
                        continue;
                    };
                    let [dx, dy, dz]: [i32; 3] = serde_json::from_value(destination.clone())
                        .map_err(|error| error.to_string())?;
                    if [dx, dy, dz] == [0; 3] {
                        continue;
                    }
                    let from = crate::map::overlay::TilePos {
                        x: x.try_into().map_err(|_| "TPx")?,
                        y: y.try_into().map_err(|_| "TPy")?,
                        floor: (-z).try_into().map_err(|_| "TPfloor")?,
                    };
                    let to = crate::map::overlay::TilePos {
                        x: dx.try_into().map_err(|_| "TPdestx")?,
                        y: dy.try_into().map_err(|_| "TPdesty")?,
                        floor: (-dz).try_into().map_err(|_| "TPdestfloor")?,
                    };
                    assert_eq!(
                        index.map().floors.teleport(from),
                        Some(to),
                        "retained donor TP attribute"
                    );
                    if !capture
                        .tiles
                        .iter()
                        .any(|tile| tile.source_position == [dx, dy, dz])
                    {
                        assert!(
                            index
                                .map()
                                .overlay
                                .base()
                                .tile(to.x, to.y, to.floor)
                                .is_none(),
                            "sparse metadata extent adds no destination geometry"
                        );
                        assert!(
                            bundle
                                .movement_cells()
                                .index()
                                .lookup(
                                    bundle.movement_cells().scope(),
                                    LogicalCell {
                                        x: dx,
                                        y: dy,
                                        z: dz
                                    }
                                )
                                .is_err(),
                            "an uncaptured destination grants no movement/source placement"
                        );
                        assert!(
                            bundle
                                .movement_cells()
                                .spell_tiles()
                                .lookup(
                                    bundle.movement_cells().scope(),
                                    LogicalCell {
                                        x: dx,
                                        y: dy,
                                        z: dz
                                    }
                                )
                                .is_err(),
                            "an uncaptured destination remains UNKNOWN"
                        );
                        assert!(
                            room.movement_cells()
                                .index()
                                .lookup(
                                    room.movement_cells().scope(),
                                    LogicalCell {
                                        x: dx,
                                        y: dy,
                                        z: dz
                                    }
                                )
                                .is_err(),
                            "original source coverage stays unchanged"
                        );
                    }
                }
                let source_cell = crate::content::LogicalCell { x, y, z };
                let target_cell = crate::content::LogicalCell { x, y, z };
                match room
                    .movement_cells()
                    .spell_tiles()
                    .lookup(room.movement_cells().scope(), source_cell)
                {
                    Ok(expected) => assert_eq!(
                        bundle
                            .movement_cells()
                            .spell_tiles()
                            .lookup(bundle.movement_cells().scope(), target_cell)
                            .map_err(|error| format!("{error:?}"))?
                            .flags(),
                        expected.flags(),
                        "{} source tile {source_cell:?}",
                        source.name()
                    ),
                    Err(_) => {
                        assert_eq!(
                            bundle
                                .movement_cells()
                                .index()
                                .lookup(bundle.movement_cells().scope(), target_cell),
                            Ok(crate::content::CollisionClass::Blocked),
                            "a captured UNKNOWN cell must retain actual blocked geometry"
                        );
                        match bundle
                            .movement_cells()
                            .spell_tiles()
                            .lookup(bundle.movement_cells().scope(), target_cell)
                        {
                            Ok(tile) => assert!(tile.flags().block_projectile),
                            Err(crate::content::SpellTileLookupError::Unknown) => (),
                            Err(error) => {
                                return Err(format!(
                                    "captured UNKNOWN cell became absent: {error:?}"
                                ));
                            }
                        }
                    }
                }
            }
            let map = index.map();
            let facts = map.facts.pinned();
            let view = super::super::super::world_map::MapViewSource {
                overlay: &map.overlay,
                facts: &facts,
                content_generation: active.identity().client_artifact_digest(),
                reset_epoch: 1,
            };
            let mut items =
                super::super::super::item_view::SessionItemView::resume(Default::default());
            let mut session = super::super::super::world_map::SessionMapView::default();
            let [x, y, z] = capture.source_entry;
            let update = session
                .update(
                    &mut items,
                    &view,
                    super::super::super::world_spatial::ActorPosition {
                        x,
                        y,
                        floor: -z as i16,
                    },
                )
                .map_err(|error| format!("{error:?}"))?
                .ok_or("source map update")?;
            let super::super::super::world_map::MapUpdate::Snapshot(snapshot) = update else {
                return Err("first activity map update was not a snapshot".into());
            };
            let decoded =
                oteryn_protocol_oteryn::world_map::decode_world_map_snapshot(&snapshot.payload)
                    .map_err(|error| format!("{error:?}"))?;
            assert!(decoded.tiles.iter().any(|tile| !tile.items.is_empty()));
        }
        Ok(())
    }
    #[test]
    fn srx3_pinned_activity_instances_isolate_ground_and_native_cues() -> Result<(), String> {
        use crate::map::view::MapFacts;
        let id = |seed| {
            let mut b = [seed; 16];
            b[6] = 0x70;
            b[8] = 0x80;
            b
        };
        let world = WorldId::decode(&id(1)).map_err(|e| format!("{e:?}"))?;
        let channel = ChannelId::decode(&id(2)).map_err(|e| format!("{e:?}"))?;
        let (controller, pin) =
            crate::content::native_gameplay::test_support::activated_with_loot_tables(world, None);
        let active = controller.active().ok_or("active")?;
        let kind = PinnedActivitySourceRoom::GoshnarsMalice;
        let source = active
            .qualify_activity_source_room(pin.qualified_room(), kind)
            .map_err(|e| format!("{e:?}"))?;
        let canonical = qualify(&source, kind, active, world, channel)
            .map_err(|_| "canonical source bundle")?;
        let registry = super::super::ActivityRuntimeRegistry::default();
        registry
            .register_source_room(kind, &canonical)
            .map_err(|_| "register source template")?;
        let first_scope =
            RuntimeScopeRefV1::instance(world, id(3)).map_err(|error| format!("{error:?}"))?;
        let second_scope =
            RuntimeScopeRefV1::instance(world, id(4)).map_err(|error| format!("{error:?}"))?;
        assert!(
            registry
                .fresh_source_room(kind, active, RuntimeScopeRefV1::channel(world, channel))
                .is_err(),
            "a private activity factory requires an Instance scope"
        );
        let first = registry
            .fresh_source_room(kind, active, first_scope)
            .map_err(|_| "first Instance facts")?;
        let second = registry
            .fresh_source_room(kind, active, second_scope)
            .map_err(|_| "second Instance facts")?;
        fn map(room: &QualifiedNativeEntryRoom) -> Option<&crate::map::boot::BundleMap> {
            match room.movement_cells().index() {
                crate::content::native_cell_lookup::NativeMovementCollisionIndex::Bundle(index) => {
                    Some(index.map())
                }
                _ => None,
            }
        }
        let capture: Capture = serde_json::from_slice(kind.bytes()).map_err(|e| e.to_string())?;
        let tile = capture
            .tiles
            .iter()
            .find(|tile| {
                let [x, y, z] = tile.source_position;
                tile.items.len() == 1
                    && tile.items[0].server_item_id != 409
                    && canonical
                        .movement_cells()
                        .index()
                        .lookup(canonical.movement_cells().scope(), LogicalCell { x, y, z })
                        == Ok(crate::content::CollisionClass::Walkable)
            })
            .ok_or("source nonwhite Ground cell")?;
        let [x, y, z] = tile.source_position;
        let pos = crate::map::overlay::TilePos {
            x: x.try_into().map_err(|_| "x")?,
            y: y.try_into().map_err(|_| "y")?,
            floor: (-z).try_into().map_err(|_| "floor")?,
        };
        let key = crate::map::view::placement_key(pos, 0).ok_or("Ground placement")?;
        let first = map(&first).ok_or("first Bundle owner")?;
        let second = map(&second).ok_or("second Bundle owner")?;
        let canonical = map(&canonical).ok_or("template Bundle owner")?;
        assert_eq!(first.overlay.runtime_scope(), first_scope);
        assert_eq!(second.overlay.runtime_scope(), second_scope);
        assert_eq!(
            canonical.overlay.runtime_scope(),
            RuntimeScopeRefV1::channel(world, channel)
        );
        assert_eq!(first.facts.object_revision(key), 0);
        assert!(
            first.facts.transform_movement_item(key, 409),
            "exact pinned white Ground definition"
        );
        assert!(first.facts.emit_movement_effect(pos, 56));
        assert_eq!(first.facts.object_revision(key), 1);
        assert_eq!(
            second.facts.object_revision(key),
            0,
            "party Ground state leaked between Instances"
        );
        assert_eq!(
            canonical.facts.object_revision(key),
            0,
            "the immutable source template was mutated"
        );
        assert_eq!(first.facts.movement_effects_since(0).len(), 1);
        assert!(
            second.facts.movement_effects_since(0).is_empty(),
            "native cue leaked between Instances"
        );
        assert!(canonical.facts.movement_effects_since(0).is_empty());
        Ok(())
    }
}
