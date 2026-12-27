//! The show of a special firework after its receipt took the rocket (Crystal 201189f8
//! data-global/scripts/actions/other/special_firework_rocket.lua:149-186). It is a picture
//! only and lives in Channel memory: a restart ends it.
use super::*;
use oteryn_gameplay_items::novelty_items::{
    BURN_MS, BURNING_ROCKET, NoveltyEffects, SpecialFirework, special_firework,
};

/// Rockets of one Channel at a time; a further one stays on its tile unused.
const MAX_FIREWORKS: usize = 64;

struct Firework {
    at: TilePos,
    rocket: &'static SpecialFirework,
    /// The burning rocket on the map.
    item: Option<u64>,
    due_us: u64,
}

struct Effect {
    due_us: u64,
    at: TilePos,
    id: u16,
}

#[derive(Default)]
pub(super) struct Fireworks {
    burning: Vec<Firework>,
    effects: Vec<Effect>,
}

impl Fireworks {
    fn next_due_us(&self) -> Option<u64> {
        self.burning
            .iter()
            .map(|firework| firework.due_us)
            .chain(self.effects.iter().map(|effect| effect.due_us))
            .min()
    }

    /// Opens the rockets that burnt down and hands them out.
    fn open(&mut self, now_us: u64, mut draw: impl FnMut() -> u8) -> Vec<Firework> {
        let (open, burning): (Vec<_>, _) = std::mem::take(&mut self.burning)
            .into_iter()
            .partition(|firework| firework.due_us <= now_us);
        self.burning = burning;
        for firework in &open {
            for spark in firework.rocket.sparks(&mut draw) {
                let (Ok(x), Ok(y)) = (
                    u16::try_from(i32::from(firework.at.x) + spark.dx),
                    u16::try_from(i32::from(firework.at.y) + spark.dy),
                ) else {
                    continue;
                };
                self.effects.push(Effect {
                    due_us: now_us.saturating_add(u64::from(spark.after_ms) * 1_000),
                    at: TilePos {
                        x,
                        y,
                        floor: firework.at.floor,
                    },
                    id: firework.rocket.effect,
                });
            }
        }
        open
    }

    fn due_effects(&mut self, now_us: u64) -> Vec<Effect> {
        let (due, later) = std::mem::take(&mut self.effects)
            .into_iter()
            .partition(|effect| effect.due_us <= now_us);
        self.effects = later;
        due
    }
}

impl PendingCallbacks {
    pub(in crate::gameplay_transport) fn accepts_firework(&self) -> bool {
        self.fireworks
            .lock()
            .is_ok_and(|fireworks| fireworks.burning.len() < MAX_FIREWORKS)
    }

    pub(in crate::gameplay_transport) fn next_firework_due_us(&self) -> Option<u64> {
        self.fireworks.lock().ok()?.next_due_us()
    }
}

impl ComposedFreshAdmission<'_, '_, '_> {
    /// Runs once, after the receipt of the rocket settled; a replay settles nothing.
    pub(in crate::gameplay_transport) fn light_firework(&self, effects: &NoveltyEffects) {
        let (Some(rocket), Some(ground), Some(map)) = (
            special_firework(effects.source_item_id),
            &effects.ground,
            self.bundle_map(),
        ) else {
            return;
        };
        let Some(at) = native(MovementLocalPosition {
            x: ground.x,
            y: ground.y,
            floor: ground.floor,
        }) else {
            return;
        };
        let Ok(mut fireworks) = self.states.quest_callbacks.fireworks.lock() else {
            return;
        };
        fireworks.burning.push(Firework {
            at,
            rocket,
            item: map.facts.place_movement_item(at, BURNING_ROCKET),
            due_us: self
                .owner_now()
                .get()
                .saturating_add(u64::from(BURN_MS) * 1_000),
        });
    }

    /// Called by the source owner cycle; bounded by the lit rockets.
    pub(in crate::gameplay_transport) fn show_fireworks(&self) {
        let now = self.owner_now().get();
        let Some(map) = self.bundle_map() else { return };
        let (open, effects) = {
            let Ok(mut fireworks) = self.states.quest_callbacks.fireworks.lock() else {
                return;
            };
            if fireworks.next_due_us().is_none_or(|due| due > now) {
                return;
            }
            let open = fireworks.open(now, || {
                super::super::SecureIdentifiers::random::<1>().map_or(0, |[byte]| byte)
            });
            (open, fireworks.due_effects(now))
        };
        for firework in open {
            if let Some(item) = firework.item {
                map.facts
                    .remove_movement_item(firework.at, item, BURNING_ROCKET);
            }
        }
        for effect in effects {
            if map
                .overlay
                .base()
                .tile(effect.at.x, effect.at.y, effect.at.floor)
                .is_some()
            {
                map.facts.emit_movement_effect(effect.at, effect.id);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_rocket_burns_ten_seconds_and_then_opens_once() -> Result<(), &'static str> {
        let at = TilePos {
            x: 100,
            y: 100,
            floor: -7,
        };
        let mut fireworks = Fireworks::default();
        fireworks.burning.push(Firework {
            at,
            rocket: special_firework(37_455).ok_or("ghostly fireworks")?,
            item: Some(1),
            due_us: 10_000_000,
        });
        assert!(fireworks.open(9_999_999, || 0).is_empty());
        assert_eq!(fireworks.next_due_us(), Some(10_000_000));
        assert_eq!(fireworks.open(10_000_000, || 0).len(), 1);
        assert!(fireworks.open(10_000_000, || 0).is_empty());
        assert!(fireworks.due_effects(10_199_999).is_empty());
        let first = fireworks.due_effects(10_200_000);
        assert_eq!(first.len(), 1);
        assert!(
            first
                .iter()
                .all(|effect| effect.at == at && effect.id == 206)
        );
        assert_eq!(fireworks.due_effects(10_500_000).len(), 36);
        assert_eq!(fireworks.next_due_us(), None);
        Ok(())
    }
}
