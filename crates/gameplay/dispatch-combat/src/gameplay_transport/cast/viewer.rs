//! Read the existing caster map producer into a private item-view instance.
//! Its handles never leave this function or alter the caster's handle table.

use crate::gameplay_transport::host::{CombatHost, CombatOwner};
use oteryn_gameplay_social::cast::service::{Operation, Reply};
use oteryn_protocol_oteryn::cast::{DisplayTile, PublicMedia};

#[derive(Clone, Copy)]
pub struct Viewport {
    pub origin: oteryn_protocol_oteryn::world_spatial::ActorPosition,
    pub first_visible_floor: i16,
}

pub fn native_position(
    position: oteryn_protocol_oteryn::world_spatial::ActorPosition,
) -> Option<oteryn_protocol_oteryn::world_spatial::ActorPosition> {
    (0..=15).contains(&position.floor).then_some(position)
}

impl Viewport {
    pub fn matches_runtime(
        self,
        origin: oteryn_protocol_oteryn::world_spatial::ActorPosition,
    ) -> bool {
        same_camera(origin, self.origin)
    }
    pub fn visible(self, position: oteryn_protocol_oteryn::world_spatial::ActorPosition) -> bool {
        native_position(position).is_some_and(|p| {
            p.floor >= self.first_visible_floor
                && oteryn_protocol_oteryn::world_map::in_window(self.origin, p)
        })
    }
}

pub fn display_map(
    snapshot: oteryn_protocol_oteryn::world_map::WorldMapViewSnapshot,
) -> Vec<PublicMedia> {
    let tiles: Vec<_> = snapshot
        .tiles
        .into_iter()
        .filter(|t| t.position.floor >= snapshot.header.first_visible_floor)
        .map(|t| DisplayTile {
            x: u16::try_from(t.position.x - snapshot.header.origin.x + 16).unwrap_or(0),
            y: u16::try_from(t.position.y - snapshot.header.origin.y + 16).unwrap_or(0),
            floor: t.position.floor,
            appearances: t.items.into_iter().map(|i| i.appearance_id).collect(),
        })
        .collect();
    if tiles.is_empty() {
        return vec![
            PublicMedia::Camera {
                floor: snapshot.header.origin.floor,
            },
            PublicMedia::Map {
                reset: true,
                last: true,
                tiles: vec![],
            },
        ];
    }
    let count = tiles.len().div_ceil(32);
    std::iter::once(PublicMedia::Camera {
        floor: snapshot.header.origin.floor,
    })
    .chain(
        tiles
            .chunks(32)
            .enumerate()
            .map(|(i, tiles)| PublicMedia::Map {
                reset: i == 0,
                last: i + 1 == count,
                tiles: tiles.to_vec(),
            }),
    )
    .collect()
}

pub fn same_camera(
    runtime: oteryn_protocol_oteryn::world_spatial::ActorPosition,
    map: oteryn_protocol_oteryn::world_spatial::ActorPosition,
) -> bool {
    native_position(runtime) == Some(map)
}

// Handles and camera coordinates are derived only at the public projection boundary.
pub fn project_actor(
    actors: &mut Vec<(u32, u16, u16, u16, u8)>,
    entity: &oteryn_protocol_oteryn::world_spatial_entities::WorldSpatialEntity,
    origin: oteryn_protocol_oteryn::world_spatial::ActorPosition,
    hidden: bool,
) -> Option<bool> {
    if hidden {
        return Some(false);
    }
    let (appearance_ref, health_percent) = match entity.detail {
        oteryn_protocol_oteryn::world_spatial_entities::EntityDetail::Actor {
            appearance_ref,
            health_percent,
            ..
        } => (appearance_ref, health_percent),
        // The public frame has no mark for a hidden health bar, so it shows a full one.
        oteryn_protocol_oteryn::world_spatial_entities::EntityDetail::ActorWithIcons {
            appearance_ref,
            health_percent,
            icons,
            ..
        } => (
            appearance_ref,
            if icons.health_hidden() {
                100
            } else {
                health_percent
            },
        ),
        _ => return Some(false),
    };
    let x = u16::try_from(entity.position.x.checked_sub(origin.x)?.checked_add(16)?).ok()?;
    let y = u16::try_from(
        entity
            .position
            .y
            .checked_sub(origin.y)?
            .checked_add(16)?
            .checked_add(i32::from(15 - native_position(entity.position)?.floor) * 32)?,
    )
    .ok()?;
    let appearance =
        if entity.kind == oteryn_protocol_oteryn::world_spatial_entities::EntityKind::Player {
            1
        } else {
            u16::try_from(appearance_ref).ok()?
        };
    actors.push((
        u32::try_from(actors.len() + 1).ok()?,
        x,
        y,
        appearance,
        health_percent,
    ));
    Some(true)
}

impl<H: CombatHost> CombatOwner<'_, '_, '_, '_, H> {
    pub async fn cast_public_line(
        &self,
        admitted: oteryn_gameplay_dispatch_core::gameplay_transport::connection::AdmittedSession,
        line: &oteryn_protocol_oteryn::chat::ChatLine,
    ) {
        let oteryn_protocol_oteryn::chat::ChatLine::Local {
            speaker,
            position,
            mode,
            text,
            ..
        } = line
        else {
            return;
        };
        self.cast_public_media(
            admitted,
            Some(oteryn_protocol_oteryn::world_spatial_entities::EntityRef {
                identity: speaker.identity,
                generation: speaker.generation.get(),
            }),
            vec![PublicMedia::Speech {
                position: *position,
                mode: *mode,
                text: text.clone(),
            }],
        )
        .await;
    }

    pub async fn cast_public_effects(
        &self,
        admitted: oteryn_gameplay_dispatch_core::gameplay_transport::connection::AdmittedSession,
        events: &[oteryn_protocol_oteryn::presentation::PresentationEvent],
    ) {
        use oteryn_protocol_oteryn::presentation::PresentationEventKind;
        let events: Vec<_> = events
            .iter()
            .copied()
            .filter(|e| {
                matches!(
                    e.kind,
                    PresentationEventKind::MagicEffect { .. }
                        | PresentationEventKind::Missile { .. }
                )
            })
            .collect();
        if !events.is_empty() {
            self.cast_public_media(admitted, None, vec![PublicMedia::Effects(events)])
                .await;
        }
    }

    pub async fn cast_public_media(
        &self,
        admitted: oteryn_gameplay_dispatch_core::gameplay_transport::connection::AdmittedSession,
        speaker: Option<oteryn_protocol_oteryn::world_spatial_entities::EntityRef>,
        media: Vec<PublicMedia>,
    ) {
        let Some(node) = self.states.casts.get() else {
            return;
        };
        let Ok(facts) = self.host.cast_facts(admitted).await else {
            return;
        };
        let Ok(Reply::Capture(permit)) = node.service.apply(Operation::Capture(facts)).await else {
            return;
        };
        let Some((viewport, _)) = self.host.cast_map(admitted).await else {
            let _ = node.service.apply(Operation::Slate(facts)).await;
            return;
        };
        let Some((visible, scene, consents, shown)) =
            self.host.cast_projection_value(admitted, viewport).await
        else {
            let _ = node.service.apply(Operation::Slate(facts)).await;
            return;
        };
        if speaker.is_some_and(|id| !shown.contains(&id)) {
            return;
        }
        let media = media
            .into_iter()
            .filter_map(|m| relative_media(m, viewport))
            .collect();
        let Ok(current) = self.host.cast_facts(admitted).await else {
            return;
        };
        if facts.authority != current.authority {
            return;
        }
        let _ = node
            .service
            .apply(Operation::PublishView(
                permit, current, visible, scene, media, consents,
            ))
            .await;
    }
}

pub fn relative_media(mut media: PublicMedia, viewport: Viewport) -> Option<PublicMedia> {
    use oteryn_protocol_oteryn::presentation::PresentationEventKind;
    let project = |p: &mut oteryn_protocol_oteryn::world_spatial::ActorPosition| -> Option<()> {
        p.x = p.x.checked_sub(viewport.origin.x)?.checked_add(16)?;
        p.y = p.y.checked_sub(viewport.origin.y)?.checked_add(16)?;
        u16::try_from(p.x).ok()?;
        u16::try_from(p.y).ok()?;
        Some(())
    };
    match &mut media {
        PublicMedia::Speech { position, .. } => {
            if !viewport.visible(*position) {
                return None;
            }
            project(position)?;
        }
        PublicMedia::Effects(events) => {
            events.retain_mut(|e| match &mut e.kind {
                PresentationEventKind::MagicEffect { position, .. } => {
                    if !viewport.visible(*position) {
                        return false;
                    }
                    project(position).is_some()
                }
                PresentationEventKind::Missile { from, to, .. } => {
                    if !viewport.visible(*from) || !viewport.visible(*to) {
                        return false;
                    }
                    project(from).is_some() && project(to).is_some()
                }
                _ => false,
            });
            if events.is_empty() {
                return None;
            }
        }
        PublicMedia::Map { .. } | PublicMedia::Camera { .. } => {}
    }
    Some(media)
}
