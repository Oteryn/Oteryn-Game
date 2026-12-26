//! Core part of `gameplay_transport::quest_callbacks::fireworks`, moved unchanged from `oteryn-gameplay-dispatch`.

use super::*;
use oteryn_gameplay_items::novelty_items::SpecialFirework;

/// Rockets of one Channel at a time; a further one stays on its tile unused.
const MAX_FIREWORKS: usize = 64;

pub struct Firework {
    pub at: TilePos,
    pub rocket: &'static SpecialFirework,
    /// The burning rocket on the map.
    pub item: Option<u64>,
    pub due_us: u64,
}

pub struct Effect {
    pub due_us: u64,
    pub at: TilePos,
    pub id: u16,
}

#[derive(Default)]
pub struct Fireworks {
    pub burning: Vec<Firework>,
    pub effects: Vec<Effect>,
}

impl Fireworks {
    pub fn next_due_us(&self) -> Option<u64> {
        self.burning
            .iter()
            .map(|firework| firework.due_us)
            .chain(self.effects.iter().map(|effect| effect.due_us))
            .min()
    }

    /// Opens the rockets that burnt down and hands them out.
    pub fn open(&mut self, now_us: u64, mut draw: impl FnMut() -> u8) -> Vec<Firework> {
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

    pub fn due_effects(&mut self, now_us: u64) -> Vec<Effect> {
        let (due, later) = std::mem::take(&mut self.effects)
            .into_iter()
            .partition(|effect| effect.due_us <= now_us);
        self.effects = later;
        due
    }
}

impl PendingCallbacks {
    pub fn accepts_firework(&self) -> bool {
        self.fireworks
            .lock()
            .is_ok_and(|fireworks| fireworks.burning.len() < MAX_FIREWORKS)
    }

    pub fn next_firework_due_us(&self) -> Option<u64> {
        self.fireworks.lock().ok()?.next_due_us()
    }
}
