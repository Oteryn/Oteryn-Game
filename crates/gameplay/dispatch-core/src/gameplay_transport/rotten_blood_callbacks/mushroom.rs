//! Core part of `gameplay_transport::rotten_blood_callbacks::mushroom`, moved unchanged from `oteryn-gameplay-dispatch`.

use super::*;
use crate::creature_damage_spell::native_event::MushroomThinkSource;
use crate::creature_damage_spell::native_event::NativeCreatureEventDamagePlan;
use crate::map::boot::BundleCollisionIndexExt;
use oteryn_gameplay_encounters::bosses::rotten_blood::mushroom_think as rule;

#[derive(Debug)]
pub struct Tracked {
    pub actor: ExactActorRef,
    pub source: MushroomThinkSource,
    pub owner: rule::MushroomThinkOwner,
    pub last: Option<u64>,
    pub pending: Option<PreparedExplosion>,
}

impl Tracked {
    pub fn fresh_draft(&self) -> Result<Self, ()> {
        if self.pending.is_some() {
            return Err(());
        }
        Ok(Self {
            actor: self.actor,
            source: self.source.clone(),
            owner: self.owner.clone(),
            last: self.last,
            pending: None,
        })
    }
}

#[derive(Debug)]
pub enum Hit {
    SelfVisual(Option<crate::map::facts::CreatureVisualCue>),
    Player(
        Box<NativeCreatureEventDamagePlan>,
        Option<crate::map::facts::CreatureVisualCue>,
    ),
    Creature {
        target: ExactActorRef,
        amount: u32,
        target_atom: String,
        occurrence: String,
        binding: Vec<u8>,
        cue: Option<crate::map::facts::CreatureVisualCue>,
    },
}

#[derive(Debug)]
pub struct PreparedExplosion {
    pub cues: Vec<crate::map::facts::CreatureVisualCue>,
    pub hits: Vec<Hit>,
    pub cursor: usize,
}

#[derive(Debug, Default)]
pub struct Mushrooms {
    pub tracked: Vec<Tracked>,
    #[cfg(any(test, feature = "test-support"))]
    pub pause_after_player_commit: bool,
}

impl Mushrooms {
    #[cfg(any(test, feature = "test-support"))]
    pub(super) fn pause_after_player_commit_for_test(&mut self) {
        self.pause_after_player_commit = true;
    }
    #[cfg(any(test, feature = "test-support"))]
    pub(super) fn progress_for_test(&self) -> Option<super::MushroomProgressForTest> {
        self.tracked.iter().find_map(|tracked| {
            let pending = tracked.pending.as_ref()?;
            Some(super::MushroomProgressForTest {
                actor: tracked.actor,
                original_due: tracked.owner.explode_at(1)?.checked_mul(1000)?,
                cursor: pending.cursor,
                total: pending.hits.len(),
                players: pending
                    .hits
                    .iter()
                    .filter_map(|hit| match hit {
                        Hit::Player(plan, _) => Some(plan.target()),
                        _ => None,
                    })
                    .collect(),
            })
        })
    }
    pub fn next_due_time(&self) -> Option<u64> {
        self.tracked
            .iter()
            .filter_map(|m| m.owner.explode_at(1))
            .map(|ms| ms.saturating_mul(1000))
            .min()
    }
}
