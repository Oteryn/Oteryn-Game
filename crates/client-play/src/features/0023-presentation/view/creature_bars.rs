//! Exact-colour Bevy bars over the same confirmed actors as the retained scene.
use crate::play::{PlayView, ReferencePreferences};
use oteryn_client_runtime::spell::ActorVitals;
use oteryn_renderer::TileCoord;
use oteryn_session::EntityRef;

pub struct CreatureHealthBar {
    pub at: [f32; 2],
    pub width: f32,
    pub health: u8,
    pub own: bool,
    pub covered: bool,
}

/// The bars under the name of the player, in their order from the top.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct OwnBars {
    pub health: bool,
    /// What is left of the mana shield, while there is one.
    pub mana_shield: Option<f32>,
    pub mana: bool,
    /// Only a monk has them.
    pub harmony: bool,
    pub serene: bool,
}

impl OwnBars {
    /// How many bars hang below the first one.
    fn below(self) -> u8 {
        let shield = self.mana_shield.is_some();
        let bars = [self.health, shield, self.mana, self.harmony, self.serene];
        (bars.into_iter().filter(|shown| *shown).count() as u8).saturating_sub(1)
    }
}

impl PlayView {
    pub fn own_bars(&self, prefs: &ReferencePreferences, vitals: Option<&ActorVitals>) -> OwnBars {
        let own = prefs.player_hud_enabled && prefs.hud_bars;
        let monk = own
            && vitals.is_some_and(|vitals| {
                self.resource_hud.monk || vitals.harmony > 0 || vitals.serene
            });
        let mana = own && prefs.hud_mana && vitals.is_some_and(|vitals| vitals.max_mana > 0);
        let [left, size] = self.resource_hud.mana_shield;
        OwnBars {
            health: own && prefs.creature_bars && prefs.hud_health,
            mana_shield: (mana && left > 0).then(|| left as f32 / size.max(1) as f32),
            mana,
            harmony: monk && prefs.show_harmony,
            serene: monk && prefs.show_serene,
        }
    }

    /// The icons of the player hang from the last of the bars.
    pub(super) fn sync_own_bar_rows(&mut self) {
        let bars = self.own_bars(self.preferences(), self.vitals.as_ref());
        self.scene.own_bar_rows = bars.below();
    }

    pub fn creature_health_bars(&self) -> Vec<CreatureHealthBar> {
        let mut bars = Vec::new();
        let view = self.scene.view();
        let scale = f32::from(self.preferences().creature_scale()) / 100.;
        let camera = self.drawn_camera().unwrap_or([0.; 2]);
        let mut push = |tile: TileCoord, health: u8, entity: Option<EntityRef>| {
            if view.contains(tile) {
                let place = self.scene.information(entity, tile, scale, 0.);
                let own = entity.is_none();
                let scroll = if own { [0.; 2] } else { camera };
                bars.push(CreatureHealthBar {
                    at: [place.bar[0] + scroll[0], place.bar[1] + scroll[1]],
                    width: place.width,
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
            let Some(health_percent) = oteryn_client_ui::creature_health_hidden::health(entity)
            else {
                continue;
            };
            let is_own = own_identity == Some(entity.entity.identity);
            if is_own {
                push(self.own, health_percent, None);
                own_shown = true;
            } else if entity.kind != oteryn_session::EntityKind::Npc
                && entity.position.floor == self.floor
                && !(entity.kind == oteryn_session::EntityKind::Creature && health_percent == 0)
            {
                push(
                    TileCoord::new(entity.position.x, entity.position.y),
                    health_percent,
                    Some(entity.entity),
                );
            }
        }
        if !own_shown && let Some(vitals) = self.vitals.as_ref().filter(|v| v.max_health > 0) {
            push(
                self.own,
                (u64::from(vitals.health.min(vitals.max_health)) * 100
                    / u64::from(vitals.max_health)) as u8,
                None,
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
