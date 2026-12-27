//! Read the existing caster map producer into a private item-view instance.
//! Its handles never leave this function or alter the caster's handle table.
use super::*;
use oteryn_protocol_oteryn::cast::PublicMedia;
#[cfg(test)]
use oteryn_gameplay_dispatch_combat::gameplay_transport::cast::viewer::relative_media;
pub(in crate::gameplay_transport) use oteryn_gameplay_dispatch_combat::gameplay_transport::cast::viewer::{Viewport};
#[cfg(test)]
pub(super) use oteryn_gameplay_dispatch_combat::gameplay_transport::cast::viewer::same_camera;
pub(super) use oteryn_gameplay_dispatch_combat::gameplay_transport::cast::viewer::{
    display_map, project_actor,
};
impl ComposedFreshAdmission<'_, '_, '_> {
    pub(in crate::gameplay_transport) async fn cast_map(
        &self,
        admitted: connection::AdmittedSession,
    ) -> Option<(Viewport, Vec<PublicMedia>)> {
        let actor = admitted.runtime_actor?;
        let mut view = world_map::SessionMapView::default();
        let mut items =
            item_view::SessionItemView::resume(item_view::ItemViewContinuity::default())
                .with_map_view();
        let house = self
            .runtime
            .lock()
            .await
            .house_observer(actor)
            .ok()?
            .is_some();
        let update = if house {
            self.observe_house_item_map(admitted, &mut view, &mut items)
                .await?
        } else {
            bundle_map_position::observe(self, actor, &mut view, &mut items).await?
        };
        let world_map::MapUpdate::Snapshot(snapshot) = update.ok()?? else {
            return None;
        };
        let snapshot =
            oteryn_protocol_oteryn::world_map::decode_world_map_snapshot(&snapshot.payload).ok()?;
        Some((
            Viewport {
                origin: snapshot.header.origin,
                first_visible_floor: snapshot.header.first_visible_floor,
            },
            display_map(snapshot),
        ))
    }
    pub(in crate::gameplay_transport) async fn cast_public_line(
        &self,
        admitted: connection::AdmittedSession,
        line: &oteryn_protocol_oteryn::chat::ChatLine,
    ) {
        self.combat().cast_public_line(admitted, line).await;
    }
    pub(in crate::gameplay_transport) async fn cast_public_effects(
        &self,
        admitted: connection::AdmittedSession,
        events: &[oteryn_protocol_oteryn::presentation::PresentationEvent],
    ) {
        self.combat().cast_public_effects(admitted, events).await;
    }
}

#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
mod tests {
    use super::*;
    #[test]
    fn s17_review_runtime_camera_matches_native_map_floor() {
        let runtime = world_spatial::ActorPosition {
            x: 30000,
            y: 31000,
            floor: 7,
        };
        assert!(same_camera(
            runtime,
            world_spatial::ActorPosition {
                floor: 7,
                ..runtime
            }
        ));
    }
    #[test]
    fn s17_review_actor_floor_matches_native_map_plane() -> Result<(), String> {
        let at = world_spatial::ActorPosition {
            x: 30000,
            y: 31000,
            floor: 7,
        };
        let entity = world_spatial::WorldSpatialEntity {
            motion: None,
            display_name: None,
            kind: world_spatial::EntityKind::Player,
            entity: world_spatial::EntityRef {
                identity: [1; 16],
                generation: 1,
            },
            position: at,
            detail: world_spatial::EntityDetail::Actor {
                direction: world_spatial::StepDirection::South,
                appearance_ref: 0,
                health_percent: 100,
            },
        };
        let mut actors = Vec::new();
        project_actor(&mut actors, &entity, at, false).ok_or("actor")?;
        assert_eq!(actors[0].2, 16 + 8 * 32);
        Ok(())
    }
    #[test]
    fn a_creature_with_a_hidden_health_bar_stays_visible_and_tells_nothing() -> Result<(), String> {
        let at = world_spatial::ActorPosition {
            x: 32369,
            y: 32241,
            floor: 7,
        };
        let shown = oteryn_protocol_oteryn::world_spatial_entities::NativeCreatureIcons::default();
        for (icons, health) in [(shown, 40), (shown.with_health_hidden(), 100)] {
            let entity = world_spatial::WorldSpatialEntity {
                motion: None,
                display_name: None,
                kind: world_spatial::EntityKind::Creature,
                entity: world_spatial::EntityRef {
                    identity: [1; 16],
                    generation: 1,
                },
                position: at,
                detail: world_spatial::EntityDetail::ActorWithIcons {
                    direction: world_spatial::StepDirection::South,
                    appearance_ref: 21,
                    health_percent: 40,
                    icons,
                },
            };
            let mut actors = Vec::new();
            assert_eq!(
                project_actor(&mut actors, &entity, at, false),
                Some(true),
                "{health}"
            );
            assert_eq!((actors[0].3, actors[0].4), (21, health));
        }
        Ok(())
    }
    #[test]
    fn s17_review_runtime_speech_uses_native_floor() {
        let runtime = world_spatial::ActorPosition {
            x: 30000,
            y: 31000,
            floor: 7,
        };
        let media = PublicMedia::Speech {
            position: runtime,
            mode: oteryn_protocol_oteryn::chat::ChatSpeechMode::Say,
            text: "heard".into(),
        };
        assert_eq!(
            relative_media(
                media,
                Viewport {
                    origin: world_spatial::ActorPosition {
                        floor: 7,
                        ..runtime
                    },
                    first_visible_floor: 7
                }
            ),
            Some(PublicMedia::Speech {
                position: world_spatial::ActorPosition {
                    x: 16,
                    y: 16,
                    floor: 7
                },
                mode: oteryn_protocol_oteryn::chat::ChatSpeechMode::Say,
                text: "heard".into()
            })
        );
    }
    #[test]
    fn s17_review_roof_hidden_tiles_are_not_exported() -> Result<(), String> {
        use oteryn_protocol_oteryn::world_map::*;
        let origin = world_spatial::ActorPosition {
            x: 30000,
            y: 31000,
            floor: 7,
        };
        let item = MapItem {
            definition: MapDefinition::Terrain(std::num::NonZeroU32::new(1).ok_or("definition")?),
            count: 1,
            sub_type: 0,
            origin: MapOrigin::BaseOrdinal {
                ordinal: 0,
                object_revision: 0,
            },
            appearance_id: 100,
        };
        let tiles = [7, 6]
            .into_iter()
            .map(|floor| MapTile {
                position: world_spatial::ActorPosition { floor, ..origin },
                items: vec![item],
                more: false,
                ground_speed: 100,
            })
            .collect();
        let snapshot = WorldMapViewSnapshot {
            header: MapViewHeader {
                content_generation: [1; 32],
                bundle_digest: [2; 32],
                reset_epoch: 1,
                origin,
                first_visible_floor: 7,
            },
            tiles,
        };
        let encoded = encode_world_map_snapshot(&snapshot).map_err(|e| format!("{e:?}"))?;
        let snapshot = decode_world_map_snapshot(&encoded).map_err(|e| format!("{e:?}"))?;
        let media = display_map(snapshot);
        let count: usize = media
            .iter()
            .map(|m| {
                if let PublicMedia::Map { tiles, .. } = m {
                    tiles.len()
                } else {
                    0
                }
            })
            .sum();
        assert_eq!(
            count, 1,
            "tile above caster's visible-floor boundary must not enter cast bytes"
        );
        Ok(())
    }
    #[test]
    fn s17_review_roof_hides_actor_speech_and_effect_positions() {
        use oteryn_protocol_oteryn::presentation::{
            PresentationEvent, PresentationEventKind, PresentationSource,
        };
        let origin = world_spatial::ActorPosition {
            x: 30000,
            y: 31000,
            floor: 7,
        };
        let viewport = Viewport {
            origin,
            first_visible_floor: 7,
        };
        let position = world_spatial::ActorPosition { floor: 6, ..origin };
        assert!(!viewport.visible(position));
        assert!(viewport.visible(world_spatial::ActorPosition { floor: 7, ..origin }));
        assert!(
            relative_media(
                PublicMedia::Speech {
                    position,
                    mode: oteryn_protocol_oteryn::chat::ChatSpeechMode::Say,
                    text: "hidden".into()
                },
                viewport
            )
            .is_none()
        );
        let effect = PresentationEvent {
            decision_ordinal: 1,
            emission_ordinal: 1,
            kind: PresentationEventKind::MagicEffect {
                position,
                effect_id: 10,
                source: PresentationSource::Others,
            },
        };
        assert!(relative_media(PublicMedia::Effects(vec![effect]), viewport).is_none());
        let visible = PresentationEvent {
            kind: PresentationEventKind::MagicEffect {
                position: world_spatial::ActorPosition { floor: 7, ..origin },
                effect_id: 10,
                source: PresentationSource::Others,
            },
            ..effect
        };
        assert!(
            relative_media(PublicMedia::Effects(vec![visible]), viewport)
                .is_some_and(|media| media.encode().is_ok())
        );
    }
    #[test]
    fn s17_hidden_actor_does_not_change_public_handles_or_bytes() -> Result<(), String> {
        let origin = world_spatial::ActorPosition {
            x: 30000,
            y: 31000,
            floor: 7,
        };
        let entity = |id: u8| world_spatial::WorldSpatialEntity {
            motion: None,
            display_name: None,
            kind: world_spatial::EntityKind::Player,
            entity: world_spatial::EntityRef {
                identity: [id; 16],
                generation: 1,
            },
            position: origin,
            detail: world_spatial::EntityDetail::Actor {
                direction: world_spatial::StepDirection::South,
                appearance_ref: 0,
                health_percent: 100,
            },
        };
        let bytes =
            |input: &[(world_spatial::WorldSpatialEntity, bool)]| -> Result<Vec<u8>, String> {
                let mut actors = Vec::new();
                for (entity, hidden) in input {
                    project_actor(&mut actors, entity, origin, *hidden).ok_or("projection")?;
                }
                Message::Scene {
                    epoch: 1,
                    sequence: 1,
                    scene: oteryn_protocol_oteryn::cast::Scene {
                        tiles: vec![],
                        actors,
                    },
                }
                .encode()
                .map_err(|e| format!("{e:?}"))
            };
        assert_eq!(
            bytes(&[(entity(1), false), (entity(3), false)])?,
            bytes(&[(entity(1), false), (entity(2), true), (entity(3), false)])?
        );
        Ok(())
    }
    #[test]
    fn s17_public_speech_uses_the_same_relative_camera_as_map() {
        let origin = world_spatial::ActorPosition {
            x: 30000,
            y: 31000,
            floor: 7,
        };
        let media = PublicMedia::Speech {
            position: world_spatial::ActorPosition {
                x: 30001,
                y: 31002,
                floor: 7,
            },
            mode: oteryn_protocol_oteryn::chat::ChatSpeechMode::Say,
            text: "heard".into(),
        };
        assert_eq!(
            relative_media(
                media,
                Viewport {
                    origin,
                    first_visible_floor: origin.floor
                }
            ),
            Some(PublicMedia::Speech {
                position: world_spatial::ActorPosition {
                    x: 17,
                    y: 18,
                    floor: 7
                },
                mode: oteryn_protocol_oteryn::chat::ChatSpeechMode::Say,
                text: "heard".into()
            })
        );
    }
}
