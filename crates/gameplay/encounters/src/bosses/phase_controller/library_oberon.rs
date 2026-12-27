//! Grand Master Oberon's three verbal challenges on the shared room owner.
use super::{NativePhaseOwner, Plan, Role, health_floor, secret_library::spawn};
use crate::bosses::source_callbacks::oberon_think::{
    OBERON_HEAL_THRESHOLD_PERCENT, OBERON_KEY, OBERON_LIVES, OBERON_SUMMONS, OberonEffect,
    OberonThinkOwner,
};
use oteryn_gameplay_entities::{
    CarrierError, ChannelRuntimeV1, ExactActorRef, GameSessionId, MovementLocalPosition,
};

const ROLES: &[Role] = &[Role {
    creature: OBERON_KEY,
    after: 0,
}];

#[derive(Debug)]
pub(super) struct Oberon {
    pub boss: ExactActorRef,
    think: OberonThinkOwner,
    summons: Vec<ExactActorRef>,
    cue: Option<&'static str>,
    /// The hits he took until the last look, blocked ones included.
    hits: u64,
}

/// Crystal's OberonImmunity is registered with the question and goes with the right answer.
fn struck(think: &OberonThinkOwner, seen: &mut u64, hits: u64) -> bool {
    hits > std::mem::replace(seen, hits) && think.asking().is_some()
}

impl Oberon {
    pub(super) fn bind(
        runtime: &mut ChannelRuntimeV1,
        players: &[(ExactActorRef, GameSessionId)],
        boss: ExactActorRef,
    ) -> Result<(NativePhaseOwner, Self), CarrierError> {
        let mut phase = NativePhaseOwner::bind(
            runtime,
            Plan {
                roles: ROLES,
                terminal: 1,
            },
            players,
        )?;
        phase.attach(runtime, 0, boss)?;
        for key in OBERON_SUMMONS {
            runtime.companion_policy(key)?;
        }
        let max = runtime.companion_policy(OBERON_KEY)?.maximum_health;
        runtime.set_encounter_damage_floor(
            boss,
            Some(health_floor(max, OBERON_HEAL_THRESHOLD_PERCENT as u8)),
        )?;
        Ok((
            phase,
            Self {
                boss,
                think: OberonThinkOwner::default(),
                summons: Vec::new(),
                cue: None,
                hits: runtime.creature_damage_clock(boss).unwrap_or(0),
            },
        ))
    }

    pub(super) fn take_cue(&mut self) -> Option<(ExactActorRef, &'static str)> {
        self.cue.take().map(|text| (self.boss, text))
    }

    /// Where a hit since the last look glanced off, while his question stands. Several hits
    /// between two looks show once.
    pub(super) fn take_ward(
        &mut self,
        runtime: &ChannelRuntimeV1,
    ) -> Option<MovementLocalPosition> {
        let hits = runtime.creature_damage_clock(self.boss)?;
        if !struck(&self.think, &mut self.hits, hits) {
            return None;
        }
        Some(runtime.read_actor_position(self.boss).ok()?.position())
    }

    pub(super) fn advance(
        &mut self,
        runtime: &mut ChannelRuntimeV1,
        draw: impl FnMut(u32) -> u32,
        map_admits: impl Fn(&ChannelRuntimeV1, MovementLocalPosition) -> bool,
    ) -> Result<(), CarrierError> {
        if self.think.asking().is_some() {
            return Ok(());
        }
        let max = runtime.companion_policy(OBERON_KEY)?.maximum_health;
        let health = runtime
            .live_creature_health(self.boss)
            .ok_or(CarrierError::CreatureTargetMismatch)?;
        let mut next = self.think;
        let effects = next
            .think(health, max as u64, draw)
            .map_err(|_| CarrierError::PlanConflict)?;
        let [
            _,
            OberonEffect::Say { text },
            _,
            OberonEffect::Summon { creature_key },
        ] = effects.as_slice()
        else {
            return Ok(());
        };
        let boss_at = runtime.read_actor_position(self.boss)?.position();
        let at = [(1, 0), (-1, 0), (0, 1), (0, -1)]
            .into_iter()
            .map(|(dx, dy)| MovementLocalPosition {
                x: boss_at.x.saturating_add(dx),
                y: boss_at.y.saturating_add(dy),
                ..boss_at
            })
            .find(|&at| map_admits(runtime, at))
            .ok_or(CarrierError::PlanConflict)?;
        let before = runtime.encounter_parts().0.clone();
        let committed = (|| {
            let summon = spawn(runtime, creature_key, at, &map_admits)?;
            runtime.restore_encounter_creature_health(self.boss)?;
            runtime.set_encounter_damage_floor(self.boss, Some(max))?;
            Ok::<_, CarrierError>(summon)
        })();
        let summon = match committed {
            Ok(summon) => summon,
            Err(error) => {
                *runtime.encounter_parts_mut().0 = before;
                return Err(error);
            }
        };
        self.think = next;
        self.summons.push(summon);
        self.cue = Some(text);
        Ok(())
    }

    pub(super) fn answer(
        &mut self,
        runtime: &mut ChannelRuntimeV1,
        player: ExactActorRef,
        words: &str,
    ) -> Result<bool, CarrierError> {
        let boss = runtime.read_actor_position(self.boss)?.position();
        let at = runtime.read_actor_position(player)?.position();
        if at.floor != boss.floor || at.x.abs_diff(boss.x) > 7 || at.y.abs_diff(boss.y) > 7 {
            return Ok(false);
        }
        let mut next = self.think;
        if !next.answer(words) {
            return Ok(false);
        }
        let max = runtime.companion_policy(OBERON_KEY)?.maximum_health;
        let floor = (next.lives_used() < OBERON_LIVES)
            .then(|| health_floor(max, OBERON_HEAL_THRESHOLD_PERCENT as u8));
        runtime.set_encounter_damage_floor(self.boss, floor)?;
        self.think = next;
        Ok(true)
    }

    pub(super) fn retire(&self, runtime: &mut ChannelRuntimeV1) -> Result<(), CarrierError> {
        for &actor in &self.summons {
            if runtime.contains_live_creature(actor) {
                runtime.remove_encounter_actor(actor)?;
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_hit_shows_the_ward_only_while_he_asks() -> Result<(), String> {
        let mut think = OberonThinkOwner::default();
        let mut seen = 4;
        assert!(!struck(&think, &mut seen, 6), "no question stands");
        think
            .think(20, 100, |_| 0)
            .map_err(|error| format!("{error:?}"))?;
        assert!(think.asking().is_some());
        assert!(!struck(&think, &mut seen, 6), "no hit since the last look");
        assert!(struck(&think, &mut seen, 8));
        assert!(!struck(&think, &mut seen, 8));
        Ok(())
    }
}
