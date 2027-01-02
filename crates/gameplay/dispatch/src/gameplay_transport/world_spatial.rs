//! `FIRST-CONTROL-WIRE-V1` typed payload codecs (#642 owner acceptance 5853424280).
//!
//! Moved to `oteryn-protocol-oteryn::world_spatial` (ADR-0011 §2, #162 A6, task
//! `OTV2-20260928-protocol-oteryn-crate-c1a`): a client also needs these codecs, and that crate
//! has no dependency on this one. This module re-exports the whole original `pub` surface
//! unchanged, so nothing else in this crate needed to change.

mod appearance_visibility;

pub use oteryn_protocol_oteryn::entity_names::EntityDisplayName;
pub use oteryn_protocol_oteryn::world_spatial::*;
pub use oteryn_protocol_oteryn::world_spatial_entities::*;

pub use oteryn_gameplay_dispatch_core::gameplay_transport::world_spatial::{
    ChannelEntity, VisibleKind,
};

pub use oteryn_gameplay_dispatch_core::gameplay_transport::world_spatial::ChannelEntities;
pub use oteryn_gameplay_dispatch_movement::gameplay_transport::world_spatial::{
    LIGHT_UPDATE_INTERVAL_MS, PLACEHOLDER_ACTOR_DIRECTION, PLACEHOLDER_APPEARANCE_REF,
    PLACEHOLDER_HEALTH_PERCENT, STEP_WAIT_RECEIPTS_ENV, SessionVisibility, VisibilityUpdate,
    encode_visibility_delta_lit, encode_visibility_snapshot_lit, moved_step_wait_ms,
    step_wait_receipts_enabled, too_early_step_wait_ms,
};
#[cfg(test)]
use oteryn_gameplay_dispatch_movement::gameplay_transport::world_spatial::{
    dead, step_wait_receipts_switch, wire_entity,
};
#[cfg(test)]
pub use oteryn_gameplay_dispatch_movement::gameplay_transport::world_spatial::{
    encode_visibility_delta, encode_visibility_snapshot,
};

#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
#[allow(clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;
    use oteryn_protocol_oteryn::item_view::CAPABILITY_ITEM_VIEW_MOVE_V1;
    use oteryn_protocol_oteryn::world_clock::CAPABILITY_WORLD_LIGHT_V1;

    fn entity(n: u8, kind: EntityKind) -> WorldSpatialEntity {
        let mut identity = [0_u8; ENTITY_IDENTITY_BYTES];
        identity[15] = n;
        WorldSpatialEntity {
            motion: None,
            display_name: None,
            kind,
            entity: EntityRef {
                identity,
                generation: u64::from(n),
            },
            position: ActorPosition {
                x: i32::from(n),
                y: 0,
                floor: 7,
            },
            detail: EntityDetail::Actor {
                direction: StepDirection::South,
                appearance_ref: 3,
                health_percent: 50,
            },
        }
    }

    fn snapshot() -> WorldSpatialEntitiesSnapshot {
        let own = entity(0, EntityKind::Player);
        WorldSpatialEntitiesSnapshot {
            content_generation: [7; 32],
            actor_position: own.position,
            own_identity: own.entity.identity,
            entities: vec![own, entity(1, EntityKind::Creature)],
        }
    }

    #[test]
    fn look_shows_only_the_exact_shown_actor_generation() {
        let channel = channel([
            at(1, VisibleKind::Creature, 101, 100, 7),
            at(2, VisibleKind::Npc, 102, 100, 7),
            at(
                3,
                VisibleKind::Corpse {
                    native_appearance_id: None,
                    item_definition_ref: std::num::NonZeroU32::MIN,
                },
                103,
                100,
                7,
            ),
        ]);
        let mut view = SessionVisibility::with_objects(true);
        let snapshot = view.snapshot(&channel, &mut no_handles).expect("snapshot");
        for shown in &snapshot.entities {
            let actor = matches!(
                shown.kind,
                EntityKind::Player | EntityKind::Creature | EntityKind::Npc
            );
            assert_eq!(view.shows(shown.entity), actor);
            assert!(!view.shows(EntityRef {
                generation: shown.entity.generation + 1,
                ..shown.entity
            }));
        }
        assert!(
            snapshot
                .entities
                .iter()
                .any(|entity| entity.kind == EntityKind::Corpse)
        );
        assert!(!view.shows(EntityRef {
            identity: id(99),
            generation: 1
        }));
    }

    #[test]
    fn only_a_session_that_selected_capability_6_receives_the_entity_revision() {
        let snapshot = snapshot();
        // Old client against a new server: v1 type and payload, own actor only.
        let (kind, payload) = encode_visibility_snapshot(&[], &snapshot).expect("v1");
        assert_eq!(kind, SNAPSHOT_TYPE_WORLD_SPATIAL_V1);
        assert_eq!(
            decode_world_spatial(&payload),
            Ok(WorldSpatialObservation {
                content_generation: snapshot.content_generation,
                actor_position: snapshot.actor_position,
            })
        );
        // A session that selected another capability still gets v1.
        assert_eq!(
            encode_visibility_snapshot(&[1], &snapshot).expect("v1").0,
            SNAPSHOT_TYPE_WORLD_SPATIAL_V1
        );
        // New client against a new server: type 2 carries every entity.
        let selected = [CAPABILITY_WORLD_SPATIAL_ENTITIES];
        let (kind, payload) = encode_visibility_snapshot(&selected, &snapshot).expect("v2");
        assert_eq!(kind, SNAPSHOT_TYPE_WORLD_SPATIAL_ENTITIES_V2);
        assert_eq!(
            decode_world_spatial_snapshot_view(&selected, kind, &payload),
            Ok(WorldSpatialSnapshotView::Entities(snapshot))
        );
        // New client against an old server: it selected nothing and decodes the v1 type.
        let (kind, payload) = encode_visibility_snapshot(&[], &self::snapshot()).expect("v1");
        assert!(matches!(
            decode_world_spatial_snapshot_view(&[], kind, &payload),
            Ok(WorldSpatialSnapshotView::OwnActor(_))
        ));
    }

    #[test]
    fn delta_follows_the_same_gate_and_refuses_an_over_bound_change() {
        let delta = WorldSpatialEntitiesDelta {
            content_generation: [7; 32],
            actor_position: ActorPosition {
                x: 2,
                y: 0,
                floor: 7,
            },
            enter: vec![entity(2, EntityKind::Creature)],
            update: vec![entity(0, EntityKind::Player)],
            leave: vec![entity(1, EntityKind::Creature).entity],
        };
        let (kind, payload) = encode_visibility_delta(&[], &delta).expect("v1");
        assert_eq!(kind, DELTA_TYPE_WORLD_SPATIAL_V1);
        assert!(decode_world_spatial(&payload).is_ok());
        let selected = [CAPABILITY_WORLD_SPATIAL_ENTITIES];
        let (kind, payload) = encode_visibility_delta(&selected, &delta).expect("v2");
        assert_eq!(kind, DELTA_TYPE_WORLD_SPATIAL_ENTITIES_V2);
        assert_eq!(
            decode_world_spatial_delta_view(&selected, kind, &payload),
            Ok(WorldSpatialDeltaView::Entities(delta.clone()))
        );
        // The bound applies to v1 sessions too: the change is one the server must resync.
        let mut over = delta;
        over.leave = (0..=255_u8)
            .map(|n| entity(n, EntityKind::Creature).entity)
            .collect();
        assert_eq!(
            encode_visibility_delta(&[], &over),
            Err(WorldSpatialError::LimitExceeded)
        );
    }

    /// The rollout switch is off unless it is exactly `1`.
    #[test]
    fn the_step_wait_receipt_switch_is_off_unless_exactly_1() {
        use std::ffi::OsStr;
        assert!(!step_wait_receipts_switch(None));
        for off in ["", "0", "true", "on", "yes", " 1", "1 ", "01", "TRUE"] {
            assert!(!step_wait_receipts_switch(Some(OsStr::new(off))), "{off:?}");
        }
        assert!(step_wait_receipts_switch(Some(OsStr::new("1"))));
        assert_eq!(STEP_WAIT_RECEIPTS_ENV, "OTERYN_STEP_WAIT_RECEIPTS");
    }

    #[test]
    fn the_receipt_is_the_recorded_duration_or_the_time_left_rounded_up() {
        use std::time::Duration;
        assert_eq!(moved_step_wait_ms(Some(Duration::from_millis(100))), 100);
        assert_eq!(
            moved_step_wait_ms(Some(Duration::from_millis(111_150))),
            111_150
        );
        assert_eq!(moved_step_wait_ms(Some(Duration::from_micros(100_500))), 0);
        assert_eq!(moved_step_wait_ms(Some(Duration::from_secs(1 << 40))), 0);
        assert_eq!(moved_step_wait_ms(None), 0);
        assert_eq!(too_early_step_wait_ms(None), 0);
        assert_eq!(too_early_step_wait_ms(Some(Duration::ZERO)), 0);
        assert_eq!(too_early_step_wait_ms(Some(Duration::from_nanos(1))), 1);
        assert_eq!(
            too_early_step_wait_ms(Some(Duration::from_micros(99_001))),
            100
        );
        assert_eq!(
            too_early_step_wait_ms(Some(Duration::from_millis(100))),
            100
        );
        assert_eq!(
            too_early_step_wait_ms(Some(Duration::from_secs(1 << 40))),
            u32::MAX
        );
    }

    /// ITEM-VIEW-1b: with capability 4 every object carries its item handle on the snapshot and
    /// the delta; without it the handle is never sent.
    #[test]
    fn an_object_carries_its_item_handle_only_with_capability_4() {
        let corpse = |handle: Option<u64>| WorldSpatialEntity {
            detail: EntityDetail::Object {
                item_definition_ref: 4240,
                quantity: 1,
                item_handle: handle.and_then(oteryn_protocol_oteryn::item_view::ItemHandle::new),
            },
            entity: EntityRef {
                identity: [9; ENTITY_IDENTITY_BYTES],
                generation: 0,
            },
            ..entity(9, EntityKind::Corpse)
        };
        let mut handled = snapshot();
        handled.entities.push(corpse(Some(5)));
        let with = [
            CAPABILITY_WORLD_SPATIAL_ENTITIES,
            CAPABILITY_ITEM_VIEW_MOVE_V1,
        ];
        let (kind, payload) = encode_visibility_snapshot(&with, &handled).expect("handles");
        assert_eq!(
            decode_world_spatial_snapshot_view(&with, kind, &payload),
            Ok(WorldSpatialSnapshotView::Entities(handled.clone()))
        );
        // Without capability 4 the handle is not sent.
        let without = [CAPABILITY_WORLD_SPATIAL_ENTITIES];
        let (kind, payload) = encode_visibility_snapshot(&without, &handled).expect("no handles");
        let mut unhandled = handled.clone();
        unhandled.entities[2] = corpse(None);
        assert_eq!(
            decode_world_spatial_snapshot_view(&without, kind, &payload),
            Ok(WorldSpatialSnapshotView::Entities(unhandled.clone()))
        );
        // With capability 4 an object without its handle fails closed.
        assert!(encode_visibility_snapshot(&with, &unhandled).is_err());
        let delta = WorldSpatialEntitiesDelta {
            content_generation: [7; 32],
            actor_position: handled.actor_position,
            enter: vec![corpse(Some(5))],
            update: Vec::new(),
            leave: Vec::new(),
        };
        let (kind, payload) = encode_visibility_delta(&with, &delta).expect("handles");
        assert_eq!(
            decode_world_spatial_delta_view(&with, kind, &payload),
            Ok(WorldSpatialDeltaView::Entities(delta))
        );
    }

    // VIS-3: the session's view composed from the interest set.

    fn id(n: u32) -> [u8; ENTITY_IDENTITY_BYTES] {
        let mut identity = [0_u8; ENTITY_IDENTITY_BYTES];
        identity[12..].copy_from_slice(&n.to_be_bytes());
        identity
    }

    fn at(n: u32, kind: VisibleKind, x: i32, y: i32, floor: i16) -> ChannelEntity {
        ChannelEntity {
            source_icons:
                oteryn_protocol_oteryn::world_spatial_entities::NativeCreatureIcons::default(),
            motion: None,
            display_name: None,
            health_percent: 100,
            direction: oteryn_protocol_oteryn::world_spatial::StepDirection::South,
            kind,
            identity: id(n),
            generation: 1,
            position: ActorPosition { x, y, floor },
            revision: 0,
        }
    }

    /// The observer, `id(0)`, stands at (100, 100, 7).
    fn channel(others: impl IntoIterator<Item = ChannelEntity>) -> ChannelEntities {
        let mut entities = vec![at(0, VisibleKind::Player, 100, 100, 7)];
        entities.extend(others);
        ChannelEntities {
            content_generation: [7; 32],
            observer: id(0),
            entities,
            lights: EntityLights::new(),
            observed_at_ms: 0,
        }
    }

    fn lit(mut channel: ChannelEntities, at_ms: u64, lights: &[(u32, u8)]) -> ChannelEntities {
        channel.observed_at_ms = at_ms;
        channel.lights = lights
            .iter()
            .map(|(n, level)| {
                (
                    id(*n),
                    EntityLight {
                        level: *level,
                        color: 215,
                    },
                )
            })
            .collect();
        channel
    }

    #[test]
    fn qualification_world_spatial_frames_roundtrip() -> Result<(), WorldSpatialError> {
        use crate::gameplay_transport::capabilities::{
            BUNDLE_WORLD_OFFERED_CAPABILITIES, SelectedCapabilities,
        };
        use oteryn_protocol_oteryn::{
            actor_motion::ActorMotion, inventory_capacity::InventoryCapacity,
        };

        let offered = crate::gameplay_transport::appearance_change::offer::offered(
            BUNDLE_WORLD_OFFERED_CAPABILITIES,
            true,
        );
        let negotiation = SelectedCapabilities::select(
            &offered,
            oteryn_dev_client::CLIENT_SUPPORTED_CAPABILITIES,
        )
        .expect("bundle negotiation");
        let selected = negotiation.as_slice();
        let fields = EntityFields::selected(selected);
        assert!(
            fields.actor_motion
                && fields.party_icons
                && fields.inventory_capacity
                && fields.guild_emblems
        );
        for floor in [7, 8] {
            let mut channel = channel([]);
            let player = &mut channel.entities[0];
            player.position.floor = floor;
            player.display_name = Some(EntityDisplayName::new("Qualification One")?);
            let mut view = SessionVisibility::with_objects(fields.item_handles)
                .lit(fields.light)
                .with_motion(fields.actor_motion);
            let snapshot = view.snapshot(&channel, &mut no_handles)?;
            let (kind, bytes) = encode_visibility_snapshot_lit(selected, &snapshot, view.lights())?;
            assert_eq!(
                decode_world_spatial_snapshot_view(selected, kind, &bytes)?,
                WorldSpatialSnapshotView::Entities(snapshot)
            );
            channel.entities[0].motion = Some(ActorMotion {
                translation_revision: 1,
                step_duration_ms: 200,
                prewalk_ms: [200; 8],
                ..ActorMotion::default()
            });
            let VisibilityUpdate::Delta(delta) = view.refresh(&channel, &mut no_handles)? else {
                panic!("motion change should update the actor");
            };
            let (kind, bytes) = encode_visibility_delta_lit(selected, &delta, view.lights())?;
            assert_eq!(
                decode_world_spatial_delta_view(selected, kind, &bytes)?,
                WorldSpatialDeltaView::Entities(delta)
            );
            let legacy = &[CAPABILITY_WORLD_SPATIAL_ENTITIES];
            let mut legacy_view = SessionVisibility::default();
            let snapshot = legacy_view.snapshot(&channel, &mut no_handles)?;
            let (kind, bytes) =
                encode_visibility_snapshot_lit(legacy, &snapshot, legacy_view.lights())?;
            let WorldSpatialSnapshotView::Entities(decoded) =
                decode_world_spatial_snapshot_view(legacy, kind, &bytes)?
            else {
                panic!("expected legacy entity snapshot");
            };
            assert_eq!(decoded.entities[0].motion, None);
            channel.entities[0].motion = None;
            assert_eq!(
                legacy_view.refresh(&channel, &mut no_handles)?,
                VisibilityUpdate::Unchanged
            );
            let (generation, position) = view.published().expect("published header");
            for sidecar in [
                DeltaSidecar::PartyIcons(Vec::new()),
                DeltaSidecar::InventoryCapacity(InventoryCapacity {
                    capacity: 60_000,
                    free: 58_750,
                }),
                DeltaSidecar::GuildEmblems(Vec::new()),
            ] {
                let bytes =
                    encode_world_spatial_entities_sidecar_delta(generation, position, &sidecar)?;
                let (header, _, decoded) =
                    decode_world_spatial_entities_delta_with_sidecar(&bytes, fields)?;
                assert_eq!(decoded, Some(sidecar.clone()));
                assert_eq!(header.actor_position, position);
                assert_eq!(
                    decode_world_spatial_delta_view(
                        legacy,
                        DELTA_TYPE_WORLD_SPATIAL_ENTITIES_V2,
                        &bytes
                    ),
                    Err(WorldSpatialError::Malformed)
                );
                assert_eq!(
                    decode_world_spatial_delta_view(
                        selected,
                        DELTA_TYPE_WORLD_SPATIAL_ENTITIES_V2,
                        &bytes
                    ),
                    Ok(WorldSpatialDeltaView::Entities(header)),
                    "{sidecar:?}"
                );
            }
        }
        Ok(())
    }

    fn update_ids(update: &VisibilityUpdate) -> Vec<[u8; ENTITY_IDENTITY_BYTES]> {
        match update {
            VisibilityUpdate::Delta(delta) => identities(&delta.update),
            _ => panic!("expected a delta"),
        }
    }

    #[test]
    fn light_reaches_only_a_session_with_capability_19_and_changes_at_most_once_a_second() {
        let others = || [at(1, VisibleKind::Player, 101, 100, 7)];
        let mut unlit = SessionVisibility::default();
        unlit
            .snapshot(&lit(channel(others()), 0, &[(1, 100)]), &mut no_handles)
            .expect("snapshot");
        assert!(unlit.lights().is_empty());

        let mut view = SessionVisibility::default().lit(true);
        let snapshot = view
            .snapshot(&lit(channel(others()), 0, &[(1, 100)]), &mut no_handles)
            .expect("snapshot");
        let expected = EntityLight {
            level: 100,
            color: 215,
        };
        assert_eq!(view.lights().get(&id(1)), Some(&expected));
        let selected = [CAPABILITY_WORLD_SPATIAL_ENTITIES, CAPABILITY_WORLD_LIGHT_V1];
        let (_, payload) =
            encode_visibility_snapshot_lit(&selected, &snapshot, view.lights()).expect("lit");
        let (_, lights) = decode_world_spatial_entities_snapshot_with_fields(
            &payload,
            EntityFields::selected(&selected),
        )
        .expect("decode");
        assert_eq!(lights.get(&id(1)), Some(&expected));
        let (_, unlit_payload) =
            encode_visibility_snapshot_lit(&selected[..1], &snapshot, view.lights())
                .expect("unlit");
        assert_eq!(
            unlit_payload,
            encode_visibility_snapshot(&selected[..1], &snapshot)
                .expect("plain")
                .1
        );

        // A change within 1,000 ms of the last one waits; once due it is one update entry.
        let changed = view
            .refresh(&lit(channel(others()), 999, &[(1, 50)]), &mut no_handles)
            .expect("refresh");
        assert!(matches!(changed, VisibilityUpdate::Unchanged));
        assert_eq!(view.lights().get(&id(1)), Some(&expected));
        let changed = view
            .refresh(&lit(channel(others()), 1_000, &[(1, 50)]), &mut no_handles)
            .expect("refresh");
        assert_eq!(update_ids(&changed), [id(1)]);
        assert_eq!(view.lights().get(&id(1)).map(|light| light.level), Some(50));

        // A light that goes out is omitted; an unchanged one sends nothing.
        let changed = view
            .refresh(&lit(channel(others()), 2_000, &[]), &mut no_handles)
            .expect("refresh");
        assert_eq!(update_ids(&changed), [id(1)]);
        assert!(view.lights().is_empty());
        let same = view
            .refresh(&lit(channel(others()), 5_000, &[]), &mut no_handles)
            .expect("refresh");
        assert!(matches!(same, VisibilityUpdate::Unchanged));
    }

    #[test]
    fn a_move_within_the_interval_keeps_the_light_last_sent_and_a_leaver_forgets_it() {
        let mut view = SessionVisibility::default().lit(true);
        view.snapshot(
            &lit(
                channel([at(1, VisibleKind::Creature, 101, 100, 7)]),
                0,
                &[(1, 30)],
            ),
            &mut no_handles,
        )
        .expect("snapshot");
        let mut moved = at(1, VisibleKind::Creature, 102, 100, 7);
        moved.revision += 1;
        let changed = view
            .refresh(&lit(channel([moved]), 500, &[(1, 90)]), &mut no_handles)
            .expect("refresh");
        assert_eq!(update_ids(&changed), [id(1)]);
        assert_eq!(view.lights().get(&id(1)).map(|light| light.level), Some(30));
        view.refresh(&lit(channel([]), 600, &[]), &mut no_handles)
            .expect("leave");
        assert!(view.lights().is_empty());
    }

    #[test]
    fn an_entity_shown_unlit_gains_a_light_only_once_due() {
        let others = || [at(1, VisibleKind::Player, 101, 100, 7)];
        let mut view = SessionVisibility::default().lit(true);
        view.snapshot(&lit(channel(others()), 0, &[]), &mut no_handles)
            .expect("snapshot");
        assert!(view.lights().is_empty());
        let early = view
            .refresh(&lit(channel(others()), 250, &[(1, 40)]), &mut no_handles)
            .expect("refresh");
        assert!(matches!(early, VisibilityUpdate::Unchanged));
        assert!(view.lights().is_empty());
        let due = view
            .refresh(&lit(channel(others()), 1_000, &[(1, 40)]), &mut no_handles)
            .expect("refresh");
        assert_eq!(update_ids(&due), [id(1)]);
        assert_eq!(view.lights().get(&id(1)).map(|light| light.level), Some(40));

        // An entity entering unlit starts its interval at the enter as well.
        let mut view = SessionVisibility::default().lit(true);
        view.snapshot(&lit(channel([]), 0, &[]), &mut no_handles)
            .expect("snapshot");
        view.refresh(&lit(channel(others()), 2_000, &[]), &mut no_handles)
            .expect("enter");
        let early = view
            .refresh(&lit(channel(others()), 2_250, &[(1, 40)]), &mut no_handles)
            .expect("refresh");
        assert!(matches!(early, VisibilityUpdate::Unchanged));
        let due = view
            .refresh(&lit(channel(others()), 3_000, &[(1, 40)]), &mut no_handles)
            .expect("refresh");
        assert_eq!(update_ids(&due), [id(1)]);
    }

    fn no_handles(_: &mut [WorldSpatialEntity]) -> Result<(), WorldSpatialError> {
        Ok(())
    }

    #[test]
    fn forge_creature_stationary_health_is_sent_once_without_a_position_revision() {
        let mut view = SessionVisibility::default();
        let mut creature = at(1, VisibleKind::Creature, 101, 100, 7);
        view.snapshot(&channel([creature]), &mut no_handles)
            .expect("snapshot");
        creature.health_percent = 37;
        let changed = view
            .refresh(&channel([creature]), &mut no_handles)
            .expect("health update");
        assert_eq!(update_ids(&changed), [id(1)]);
        let VisibilityUpdate::Delta(delta) = changed else {
            panic!("health delta")
        };
        assert!(matches!(
            delta.update[0].detail,
            EntityDetail::Actor {
                health_percent: 37,
                ..
            }
        ));
        assert_eq!(creature.revision, 0);
        assert_eq!(
            view.refresh(&channel([creature]), &mut no_handles)
                .expect("unchanged"),
            VisibilityUpdate::Unchanged
        );
    }

    #[test]
    fn skinning_stationary_corpse_definition_is_sent_once_without_a_position_revision()
    -> Result<(), Box<dyn std::error::Error>> {
        let mut view = SessionVisibility::with_objects(true);
        let mut corpse = at(
            1,
            VisibleKind::Corpse {
                native_appearance_id: None,
                item_definition_ref: std::num::NonZeroU32::MIN,
            },
            101,
            100,
            7,
        );
        corpse.generation = 0;
        let mut items = super::super::item_view::SessionItemView::resume(Default::default());
        let mut attach = |entities: &mut [WorldSpatialEntity]| {
            items
                .attach_spatial_handles(entities)
                .map_err(|_| WorldSpatialError::Malformed)
        };
        let initial = view
            .snapshot(&channel([corpse]), &mut attach)
            .map_err(|error| format!("corpse snapshot: {error:?}"))?;
        let EntityDetail::Object {
            item_handle: Some(initial_handle),
            ..
        } = initial.entities[1].detail
        else {
            return Err("snapshot corpse has no handle".into());
        };
        corpse.kind = VisibleKind::Corpse {
            native_appearance_id: None,
            item_definition_ref: std::num::NonZeroU32::new(2).ok_or("spent Item ref")?,
        };
        let changed = view
            .refresh(&channel([corpse]), &mut attach)
            .map_err(|error| format!("corpse update: {error:?}"))?;
        assert_eq!(update_ids(&changed), [id(1)]);
        let VisibilityUpdate::Delta(delta) = changed else {
            return Err("missing corpse delta".into());
        };
        let (_, bytes) = encode_visibility_delta(&[4, 6], &delta)
            .map_err(|error| format!("encode corpse delta: {error:?}"))?;
        let decoded = oteryn_protocol_oteryn::world_spatial_entities::decode_world_spatial_entities_delta_with_item_handles(&bytes)
            .map_err(|error| format!("decode corpse delta: {error:?}"))?;
        assert_eq!(
            decoded.update[0].detail,
            EntityDetail::Object {
                item_definition_ref: 2,
                quantity: 1,
                item_handle: Some(initial_handle),
            }
        );
        assert_eq!(corpse.revision, 0);
        assert_eq!(
            view.refresh(&channel([corpse]), &mut attach)
                .map_err(|error| format!("refresh corpse: {error:?}"))?,
            VisibilityUpdate::Unchanged
        );
        Ok(())
    }

    #[test]
    fn forge_creature_health_updates_resync_at_the_existing_delta_ceiling() {
        let mut view = SessionVisibility::default();
        let mut creatures: Vec<_> = (1..MAX_DELTA_ENTRIES as u32)
            .map(|id| at(id, VisibleKind::Creature, 101, 100, 7))
            .collect();
        view.snapshot(&channel(creatures.clone()), &mut no_handles)
            .expect("snapshot");
        // A full view: half its creatures leave/enter while the retained half loses HP.
        // Membership alone fits the ceiling; including the HP changes needs a snapshot.
        for (index, creature) in creatures.iter_mut().enumerate() {
            creature.health_percent = 50;
            if index < MAX_DELTA_ENTRIES / 2 {
                creature.identity = id(1_000 + index as u32);
            }
        }
        let update = view
            .refresh(&channel(creatures.clone()), &mut no_handles)
            .expect("resync");
        let VisibilityUpdate::Snapshot(snapshot) = update else {
            panic!("health resync")
        };
        assert_eq!(snapshot.entities.len(), MAX_DELTA_ENTRIES);
        assert_eq!(
            view.refresh(&channel(creatures), &mut no_handles)
                .expect("unchanged"),
            VisibilityUpdate::Unchanged
        );
    }

    fn identities(entities: &[WorldSpatialEntity]) -> Vec<[u8; ENTITY_IDENTITY_BYTES]> {
        entities
            .iter()
            .map(|entity| entity.entity.identity)
            .collect()
    }

    #[test]
    fn the_snapshot_is_the_interest_set_own_actor_first_in_canonical_order() {
        let channel = channel([
            at(5, VisibleKind::Creature, 102, 100, 7),
            at(4, VisibleKind::Player, 99, 101, 7),
            at(3, VisibleKind::Player, 101, 100, 7),
            // Outside the 18 x 14 area, and on a floor a ground observer does not see.
            at(6, VisibleKind::Creature, 120, 100, 7),
            at(7, VisibleKind::Creature, 100, 100, 8),
            // Above ground: floor 6 is offset by one tile, so (101, 101, 6) is at ring 0.
            at(8, VisibleKind::Player, 101, 101, 6),
        ]);
        let mut view = SessionVisibility::default();
        let snapshot = view.snapshot(&channel, &mut no_handles).expect("snapshot");
        assert_eq!(
            identities(&snapshot.entities),
            [id(0), id(3), id(4), id(5), id(8)]
        );
        assert_eq!(snapshot.own_identity, id(0));
        assert_eq!(snapshot.actor_position, channel.entities[0].position);
        assert_eq!(snapshot.content_generation, [7; 32]);
        assert_eq!(snapshot.entities[0].kind, EntityKind::Player);
        assert_eq!(snapshot.entities[2].kind, EntityKind::Player);
        assert_eq!(snapshot.entities[3].kind, EntityKind::Creature);
        assert_eq!(
            snapshot.entities[3].detail,
            EntityDetail::Actor {
                direction: PLACEHOLDER_ACTOR_DIRECTION,
                appearance_ref: PLACEHOLDER_APPEARANCE_REF,
                health_percent: PLACEHOLDER_HEALTH_PERCENT,
            }
        );
        // It is a valid type 2 snapshot, and a v1 session still gets its own actor only.
        let selected = [CAPABILITY_WORLD_SPATIAL_ENTITIES];
        let (kind, payload) = encode_visibility_snapshot(&selected, &snapshot).expect("v2");
        assert_eq!(
            decode_world_spatial_snapshot_view(&selected, kind, &payload),
            Ok(WorldSpatialSnapshotView::Entities(snapshot.clone()))
        );
        assert_eq!(
            encode_visibility_snapshot(&[], &snapshot).expect("v1").0,
            SNAPSHOT_TYPE_WORLD_SPATIAL_V1
        );
    }

    #[test]
    fn an_npc_is_an_npc_actor_entity_with_full_health() {
        let channel = channel([at(1, VisibleKind::Npc, 101, 100, 7)]);
        let snapshot = SessionVisibility::default()
            .snapshot(&channel, &mut no_handles)
            .expect("snapshot");
        assert_eq!(identities(&snapshot.entities), [id(0), id(1)]);
        assert_eq!(snapshot.entities[1].kind, EntityKind::Npc);
        assert_eq!(
            snapshot.entities[1].detail,
            EntityDetail::Actor {
                direction: PLACEHOLDER_ACTOR_DIRECTION,
                appearance_ref: PLACEHOLDER_APPEARANCE_REF,
                health_percent: 100,
            }
        );
        let selected = [CAPABILITY_WORLD_SPATIAL_ENTITIES];
        let (kind, payload) = encode_visibility_snapshot(&selected, &snapshot).expect("v2");
        assert_eq!(
            decode_world_spatial_snapshot_view(&selected, kind, &payload),
            Ok(WorldSpatialSnapshotView::Entities(snapshot))
        );
    }

    #[test]
    fn an_observer_outside_its_channel_fails_closed() {
        let mut lost = channel([at(1, VisibleKind::Creature, 101, 100, 7)]);
        lost.observer = id(9);
        assert!(
            SessionVisibility::default()
                .snapshot(&lost, &mut no_handles)
                .is_err()
        );
        // The observer must be a player.
        let mut creature = channel([]);
        creature.entities[0].kind = VisibleKind::Creature;
        assert!(
            SessionVisibility::default()
                .refresh(&creature, &mut no_handles)
                .is_err()
        );
    }

    /// `count` others in the cell east of the observer, then one entity five tiles west.
    fn crowd(count: u32) -> ChannelEntities {
        channel(
            (1..=count)
                .map(|n| at(n, VisibleKind::Creature, 101, 100, 7))
                .chain([at(9_999, VisibleKind::Creature, 95, 100, 7)]),
        )
    }

    #[test]
    fn the_256_ceiling_keeps_the_nearest_and_the_rest_enter_as_others_leave() {
        // 256 entities, own actor included: all of them.
        let mut view = SessionVisibility::default();
        let all = view.snapshot(&crowd(254), &mut no_handles).expect("256");
        assert_eq!(all.entities.len(), MAX_SNAPSHOT_ENTITIES);
        assert_eq!(
            all.entities.last().map(|e| e.entity.identity),
            Some(id(9_999))
        );
        // 257: the farthest is cut (degrade), never an error.
        let mut view = SessionVisibility::default();
        let cut = view.snapshot(&crowd(255), &mut no_handles).expect("257");
        assert_eq!(cut.entities.len(), MAX_SNAPSHOT_ENTITIES);
        assert!(!identities(&cut.entities).contains(&id(9_999)));
        assert!(encode_visibility_snapshot(&[CAPABILITY_WORLD_SPATIAL_ENTITIES], &cut).is_ok());
        // One near entity leaves: the farthest enters in the same delta.
        let mut fewer = crowd(255);
        fewer.entities.retain(|entity| entity.identity != id(7));
        let VisibilityUpdate::Delta(delta) = view.refresh(&fewer, &mut no_handles).expect("delta")
        else {
            panic!("expected a delta");
        };
        assert_eq!(identities(&delta.enter), [id(9_999)]);
        assert_eq!(
            delta.leave.iter().map(|e| e.identity).collect::<Vec<_>>(),
            [id(7)]
        );
        assert!(delta.update.is_empty());
    }

    /// The observer and `count` creatures from `first`, east of it in the area.
    fn line(first: u32, count: u32) -> ChannelEntities {
        channel((0..count).map(|n| {
            let x = 101 + i32::try_from(n % 9).expect("x");
            at(first + n, VisibleKind::Creature, x, 100, 7)
        }))
    }

    #[test]
    fn a_change_of_up_to_256_entries_is_a_delta_and_a_larger_one_a_snapshot() {
        // 128 leave and 128 enter: 256 entries, one delta.
        let mut view = SessionVisibility::default();
        view.snapshot(&line(1, 128), &mut no_handles)
            .expect("snapshot");
        let VisibilityUpdate::Delta(delta) = view
            .refresh(&line(1_001, 128), &mut no_handles)
            .expect("refresh")
        else {
            panic!("expected a delta");
        };
        assert_eq!((delta.enter.len(), delta.leave.len()), (128, 128));
        let selected = [CAPABILITY_WORLD_SPATIAL_ENTITIES];
        let (kind, payload) = encode_visibility_delta(&selected, &delta).expect("bounded");
        assert_eq!(
            decode_world_spatial_delta_view(&selected, kind, &payload),
            Ok(WorldSpatialDeltaView::Entities(delta))
        );
        // 129 leave and 129 enter: 258 entries, a new snapshot of the current view (resync).
        let mut view = SessionVisibility::default();
        view.snapshot(&line(1, 129), &mut no_handles)
            .expect("snapshot");
        let next = line(1_001, 129);
        let VisibilityUpdate::Snapshot(snapshot) =
            view.refresh(&next, &mut no_handles).expect("refresh")
        else {
            panic!("expected a snapshot");
        };
        assert_eq!(snapshot.entities.len(), 130);
        assert_eq!(snapshot.entities[0].entity.identity, id(0));
        // The view now shows the snapshot: nothing changed since.
        assert_eq!(
            view.refresh(&next, &mut no_handles),
            Ok(VisibilityUpdate::Unchanged)
        );
    }

    #[test]
    fn a_moved_or_restamped_entity_is_an_update_and_the_own_step_moves_the_header() {
        let mut view = SessionVisibility::default();
        let first = channel([at(1, VisibleKind::Creature, 101, 100, 7)]);
        view.snapshot(&first, &mut no_handles).expect("snapshot");
        assert_eq!(
            view.refresh(&first, &mut no_handles),
            Ok(VisibilityUpdate::Unchanged)
        );
        let mut stepped = first.clone();
        stepped.entities[0].position.x = 101;
        stepped.entities[0].revision = 1;
        stepped.entities[1].revision = 4;
        let VisibilityUpdate::Delta(delta) =
            view.refresh(&stepped, &mut no_handles).expect("delta")
        else {
            panic!("expected a delta");
        };
        assert_eq!(delta.actor_position, stepped.entities[0].position);
        assert_eq!(identities(&delta.update), [id(0), id(1)]);
        assert!(delta.enter.is_empty() && delta.leave.is_empty());
    }

    #[test]
    fn a_pending_death_replaces_only_an_observed_creature_with_its_corpse() {
        let live = at(1, VisibleKind::Creature, 101, 100, 7);
        let pending = ChannelEntity {
            kind: VisibleKind::PendingDeath,
            ..live
        };
        let corpse = ChannelEntity {
            generation: 0,
            ..at(
                2,
                VisibleKind::Corpse {
                    native_appearance_id: None,
                    item_definition_ref: std::num::NonZeroU32::MIN,
                },
                101,
                100,
                7,
            )
        };
        let mut view = SessionVisibility::with_objects(true);
        let mut items = super::super::item_view::SessionItemView::resume(Default::default());
        let mut attach = |entities: &mut [WorldSpatialEntity]| {
            items
                .attach_spatial_handles(entities)
                .map_err(|_| WorldSpatialError::Malformed)
        };
        let snapshot = view.snapshot(&channel([live]), &mut attach).expect("live");
        let VisibilityUpdate::Delta(died) = view
            .refresh(&channel([pending]), &mut attach)
            .expect("pending delta")
        else {
            panic!("expected the retained creature at no health");
        };
        assert!(died.enter.is_empty() && died.leave.is_empty());
        assert_eq!(died.update, [dead(snapshot.entities[1])]);
        assert!(matches!(
            died.update[0].detail,
            EntityDetail::Actor {
                health_percent: 0,
                ..
            }
        ));
        assert_eq!(
            view.refresh(&channel([pending]), &mut attach),
            Ok(VisibilityUpdate::Unchanged)
        );
        let late = SessionVisibility::with_objects(true)
            .snapshot(&channel([pending]), &mut attach)
            .expect("late observer");
        assert_eq!(identities(&late.entities), [id(0)]);
        let VisibilityUpdate::Delta(delta) = view
            .refresh(&channel([corpse]), &mut attach)
            .expect("corpse delta")
        else {
            panic!("expected one creature leave and one corpse enter");
        };
        assert_eq!(delta.leave, [snapshot.entities[1].entity]);
        assert_eq!(identities(&delta.enter), [id(2)]);
        assert!(matches!(
            delta.enter[0].detail,
            EntityDetail::Object {
                item_handle: Some(_),
                ..
            }
        ));
    }

    /// MAP-ITEM-REF-1 (CP D885): a session without capability 4 is sent no object; with it, the
    /// corpse is an entry carrying its item handle.
    #[test]
    fn objects_are_shown_only_to_a_session_with_capability_4() {
        let corpse = VisibleKind::Corpse {
            native_appearance_id: None,
            item_definition_ref: std::num::NonZeroU32::new(4240).expect("ref"),
        };
        let mut corpse_at = at(2, corpse, 101, 100, 7);
        corpse_at.generation = 0;
        let channel = channel([at(1, VisibleKind::Creature, 101, 100, 7), corpse_at]);
        let mut handles = |entities: &mut [WorldSpatialEntity]| {
            for entity in entities {
                if let EntityDetail::Object { item_handle, .. } = &mut entity.detail {
                    *item_handle = oteryn_protocol_oteryn::item_view::ItemHandle::new(5);
                }
            }
            Ok(())
        };
        let without = SessionVisibility::default()
            .snapshot(&channel, &mut handles)
            .expect("without 4");
        assert_eq!(identities(&without.entities), [id(0), id(1)]);
        assert!(
            without
                .entities
                .iter()
                .all(|entity| !matches!(entity.detail, EntityDetail::Object { .. }))
        );
        assert_eq!(
            SessionVisibility::with_objects(false)
                .refresh(&channel, &mut handles)
                .map(|update| match update {
                    VisibilityUpdate::Snapshot(snapshot) => snapshot.entities.len(),
                    _ => usize::MAX,
                }),
            Ok(2)
        );
        let with = SessionVisibility::with_objects(true)
            .snapshot(&channel, &mut handles)
            .expect("with 4");
        assert_eq!(identities(&with.entities), [id(0), id(1), id(2)]);
        assert_eq!(with.entities[2].kind, EntityKind::Corpse);
        assert_eq!(with.entities[2].entity.generation, 0);
        assert_eq!(
            with.entities[2].detail,
            EntityDetail::Object {
                item_definition_ref: 4240,
                quantity: 1,
                item_handle: oteryn_protocol_oteryn::item_view::ItemHandle::new(5),
            }
        );
        let selected = [
            CAPABILITY_WORLD_SPATIAL_ENTITIES,
            CAPABILITY_ITEM_VIEW_MOVE_V1,
        ];
        assert!(encode_visibility_snapshot(&selected, &with).is_ok());
    }

    mod floor_change_visibility_tests;
}

#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
mod soulpit_icon_projection_tests {
    use super::*;
    #[test]
    fn srx3_soulpit_actual_entity_projection_retains_native_source_icon() -> Result<(), String> {
        let entity = ChannelEntity {
            motion: None,
            source_icons: NativeCreatureIcons::new(&[NativeCreatureIcon {
                category: 1,
                id: 6,
                count: 15,
            }])
            .map_err(|error| format!("source Powerful badge: {error:?}"))?,
            display_name: None,
            health_percent: 100,
            direction: StepDirection::South,
            kind: VisibleKind::Creature,
            identity: [9; 16],
            generation: 1,
            position: ActorPosition {
                x: 32373,
                y: 31151,
                floor: 8,
            },
            revision: 1,
        };
        let EntityDetail::ActorWithIcons { icons, .. } = wire_entity(&entity).detail else {
            return Err("actual entity projection must preserve source icons".into());
        };
        assert_eq!(icons, entity.source_icons);
        let mut hidden = entity;
        hidden.source_icons = NativeCreatureIcons::default().with_health_hidden();
        let EntityDetail::ActorWithIcons { icons, .. } = wire_entity(&hidden).detail else {
            return Err("the health-hidden mark needs no icon beside it".into());
        };
        assert!(icons.health_hidden());
        Ok(())
    }
}
