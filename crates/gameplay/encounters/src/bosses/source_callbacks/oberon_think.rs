//! Crystal grand_master_oberon.lua:125-136 and grand_master_oberon_functions.lua:43-60.

type Key = &'static str;
oteryn_gameplay_world::map::content_constants! {
    "../../../../../../content/encounters/bosses/oberon.json",
    oberon_key: Key,
    oberon_lives: u8,
    oberon_heal_threshold_percent: u64,
    oberon_asking: [Key; 9],
    responses: [Key; 9],
    oberon_summons: [Key; 2],
}

pub const OBERON_KEY: &str = FACTS.oberon_key;
pub const OBERON_LIVES: u8 = FACTS.oberon_lives;
pub const OBERON_HEAL_THRESHOLD_PERCENT: u64 = FACTS.oberon_heal_threshold_percent;
pub const OBERON_ASKING: [&str; 9] = FACTS.oberon_asking;
const RESPONSES: [&str; 9] = FACTS.responses;
pub const OBERON_SUMMONS: [&str; 2] = FACTS.oberon_summons;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum OberonEffect {
    /// Register the OberonImmunity health-change visual (HOLYAREA) until a correct reply.
    RegisterImmunityEvent,
    /// Monster speech (TALKTYPE_MONSTER_SAY).
    Say {
        text: &'static str,
    },
    HealToFull,
    /// Created on Oberon's tile with extended, forced placement.
    Summon {
        creature_key: &'static str,
    },
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum OberonRefusal {
    InvalidDraw,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct OberonThinkOwner {
    lives_used: u8,
    asking: Option<u8>,
}

impl OberonThinkOwner {
    /// One think. `draw(n)` returns a value in `0..n` (refused otherwise); it is called first
    /// with 9 (taunt) and then with 2 (summon), only when the asking fires.
    pub fn think(
        &mut self,
        health: u64,
        max_health: u64,
        mut draw: impl FnMut(u32) -> u32,
    ) -> Result<Vec<OberonEffect>, OberonRefusal> {
        if self.lives_used >= OBERON_LIVES
            || max_health == 0
            || u128::from(health) * 100
                > u128::from(OBERON_HEAL_THRESHOLD_PERCENT) * u128::from(max_health)
        {
            return Ok(vec![]);
        }

        let taunt = draw(OBERON_ASKING.len() as u32);
        if taunt >= OBERON_ASKING.len() as u32 {
            return Err(OberonRefusal::InvalidDraw);
        }
        let summon = draw(OBERON_SUMMONS.len() as u32);
        if summon >= OBERON_SUMMONS.len() as u32 {
            return Err(OberonRefusal::InvalidDraw);
        }

        self.asking = Some(taunt as u8 + 1);
        self.lives_used += 1;

        Ok(vec![
            OberonEffect::RegisterImmunityEvent,
            OberonEffect::Say {
                text: OBERON_ASKING[taunt as usize],
            },
            OberonEffect::HealToFull,
            OberonEffect::Summon {
                creature_key: OBERON_SUMMONS[summon as usize],
            },
        ])
    }

    #[must_use]
    pub const fn lives_used(&self) -> u8 {
        self.lives_used
    }

    /// Only the reply to the current challenge releases the immunity.
    pub fn answer(&mut self, words: &str) -> bool {
        let Some(response) = self
            .asking
            .and_then(|index| RESPONSES.get(usize::from(index - 1)))
        else {
            return false;
        };
        if !words.trim().eq_ignore_ascii_case(response) {
            return false;
        }
        self.asking = None;
        true
    }

    /// The donor `Asking` storage: 1-based index into OBERON_ASKING of the last taunt.
    #[must_use]
    pub const fn asking(&self) -> Option<u8> {
        self.asking
    }
}

#[cfg(test)]
#[path = "oberon_think_tests.rs"]
mod tests;
