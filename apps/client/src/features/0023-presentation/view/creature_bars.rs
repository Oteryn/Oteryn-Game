//! Exact-colour Bevy bars over the same confirmed actors as the retained scene.
use crate::play::PlayView;
use oteryn_renderer::TileCoord;
use oteryn_session::EntityDetail;

pub(crate) struct CreatureHealthBar {
    pub at: [f32; 2],
    pub width: f32,
    pub health: u8,
    pub own: bool,
    pub covered: bool,
}

impl PlayView {
    pub(crate) fn creature_health_bars(&self) -> Vec<CreatureHealthBar> {
        let mut bars = Vec::new();
        let view = self.scene.view();
        let scale = f32::from(self.preferences().interface_scale) / 100.;
        // Gauges follow the interface scale independently of map zoom.
        let (left, width) = super::actor_hud::gauge_span(view.tile_px() as f32, scale);
        let mut push = |tile: TileCoord, health: u8, offset: [f32; 3], own: bool| {
            if view.contains(tile) {
                let [x, y] = view.tile_to_screen(tile);
                bars.push(CreatureHealthBar {
                    at: [
                        x + offset[0] + left,
                        (y + offset[1] - 4. * scale).max(10. * scale) + offset[2],
                    ],
                    width,
                    health: health.min(100),
                    own,
                    covered: self.scene.actor_covered(tile),
                });
            }
        };
        let own_identity = self.scene.own_identity();
        let mut own_shown = false;
        for entity in
            self.entities
                .iter()
                .chain(
                    self.appearances
                        .iter()
                        .map(|entry| &entry.entity)
                        .filter(|entity| {
                            !self
                                .entities
                                .iter()
                                .any(|held| held.entity.identity == entity.entity.identity)
                        }),
                )
        {
            let (EntityDetail::Actor { health_percent, .. }
            | EntityDetail::ActorWithIcons { health_percent, .. }) = entity.detail
            else {
                continue;
            };
            let is_own = own_identity == Some(entity.entity.identity);
            if is_own {
                push(self.own, health_percent, [0.; 3], true);
                own_shown = true;
            } else if entity.kind != oteryn_session::EntityKind::Npc
                && entity.position.floor == self.floor
                && !(entity.kind == oteryn_session::EntityKind::Creature && health_percent == 0)
            {
                push(
                    TileCoord::new(entity.position.x, entity.position.y),
                    health_percent,
                    {
                        let [dx, dy] = self.scene.actor_offset(entity.entity);
                        let [cx, cy] = self
                            .camera_offset(std::time::Instant::now())
                            .unwrap_or([0.; 2]);
                        [dx + cx, dy + cy, 0.]
                    },
                    false,
                );
            }
        }
        if !own_shown && let Some(vitals) = self.vitals.as_ref().filter(|v| v.max_health > 0) {
            push(
                self.own,
                (u64::from(vitals.health.min(vitals.max_health)) * 100
                    / u64::from(vitals.max_health)) as u8,
                [0.; 3],
                true,
            );
        }
        // The Bevy sprite pool follows display order. Keep the player's gauges
        // in stable slots when a preceding monster despawns or leaves the view.
        if let Some(index) = bars.iter().position(|bar| bar.own) {
            bars[..=index].rotate_right(1);
        }
        bars
    }
}
