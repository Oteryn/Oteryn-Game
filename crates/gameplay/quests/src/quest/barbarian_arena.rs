//! Source rules for credited Barbarian Arena deaths and pit geometry.
//! Crystal 201189f, data-global/scripts/quests/svargrond_arena/
//! creaturescripts_arena_kill.lua:2-38; data-global/lib/quests/svargrond_arena.lua:
//! 7-22,25-115,118-172,193-256,285-313.
//!
//! These are proposals, not write authority. The production owner must separately
//! retain the current exclusive pit lease and native most-damage attribution.

crate::quest::const_facts::facts!(include_str!("../../../../../content/quests/barbarian-arena.json"),
    source: Key,
    kick_position: [i32;3],
    reward_position: [i32;3],
    greenhorn: [Key;10],
    scrapper: [Key;10],
    warlord: [Key;10],
    protected_items: [u16;5],
    remove_item: u16,
    portal_item: u16,
    portal_action: u16,
    pits: [[[i32;3];5];10],
);
const _: &str = DATA.source;

pub const KICK_POSITION: [i32; 3] = DATA.kick_position;
pub const REWARD_POSITION: [i32; 3] = DATA.reward_position;

mod settings {
    use crate::quest::native_facts::facts;
    facts! {
        "../../../../../content/quests/native-facts/arena-victory.json",
        pub KICK_AFTER_SECONDS: u64,
        pub(super) RADIUS: u32,
        pub(super) VICTORY: text,
    }
}
pub use settings::KICK_AFTER_SECONDS;
use settings::{RADIUS, VICTORY};

#[test]
fn loads_arena_victory() -> Result<(), serde_json::Error> {
    let parsed: serde_json::Value = serde_json::from_str(include_str!(
        "../../../../../content/quests/native-facts/arena-victory.json"
    ))?;
    assert_eq!(
        parsed,
        serde_json::json!({"KICK_AFTER_SECONDS":KICK_AFTER_SECONDS,"RADIUS":RADIUS,"VICTORY":VICTORY})
    );
    Ok(())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tier {
    Greenhorn,
    Scrapper,
    Warlord,
}

impl Tier {
    pub fn from_storage(value: i64) -> Option<Self> {
        match value {
            1 => Some(Self::Greenhorn),
            2 => Some(Self::Scrapper),
            3 => Some(Self::Warlord),
            _ => None,
        }
    }

    pub fn creatures(self) -> &'static [&'static str; 10] {
        match self {
            Self::Greenhorn => &DATA.greenhorn,
            Self::Scrapper => &DATA.scrapper,
            Self::Warlord => &DATA.warlord,
        }
    }

    pub fn creature_for(self, pit: Pit) -> &'static str {
        self.creatures()[usize::from(pit.0 - 1)]
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Pit(u8);

impl Pit {
    pub fn new(number: u8) -> Option<Self> {
        (1..=10).contains(&number).then_some(Self(number))
    }

    pub fn number(self) -> u8 {
        self.0
    }

    pub fn layout(self) -> PitLayout {
        // The last pit deliberately differs by one Y tile between its reset
        // rectangle and its center/pillar/summon (donor lib:108-114).
        let [reset_from, reset_to, center, pillar, summon] = DATA.pits[usize::from(self.0 - 1)];
        PitLayout {
            reset_from,
            reset_to,
            center,
            pillar,
            summon,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PitLayout {
    pub reset_from: [i32; 3],
    pub reset_to: [i32; 3],
    pub center: [i32; 3],
    pub pillar: [i32; 3],
    pub summon: [i32; 3],
}

/// Original native stack-top observation, captured before removing Monsters.
/// Crystal201189f lib/quests/svargrond_arena.lua:217-232 checks only this Thing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ResetTopThing<T> {
    Empty,
    Creature,
    Item {
        identity: T,
        appearance: u16,
        movable: bool,
    },
}

impl PitLayout {
    /// Read proposal only: the physical Item owner must revalidate this exact
    /// original top Thing and retain its reservation, receipt and audit.
    pub fn item_to_reset<T: Copy>(self, at: [i32; 3], top: ResetTopThing<T>) -> Option<T> {
        if !self.contains_reset(at) {
            return None;
        }
        // Source lib:22,217-225: never search beneath a Creature, an immovable
        // Item or one of the five preserved timer/pillar/basin appearances.
        match top {
            ResetTopThing::Item {
                identity,
                appearance,
                movable: true,
            } if !DATA.protected_items.contains(&appearance) => Some(identity),
            _ => None,
        }
    }

    /// Crystal svargrond_arena.lua:213-216: inclusive source reset rectangle,
    /// deliberately distinct from spectator range and the last pit's center.
    pub fn reset_cells(self) -> impl Iterator<Item = [i32; 3]> {
        (self.reset_from[0]..=self.reset_to[0]).flat_map(move |x| {
            (self.reset_from[1]..=self.reset_to[1]).flat_map(move |y| {
                (self.reset_from[2]..=self.reset_to[2]).map(move |floor| [x, y, floor])
            })
        })
    }

    pub fn contains_reset(self, at: [i32; 3]) -> bool {
        (0..3).all(|axis| (self.reset_from[axis]..=self.reset_to[axis]).contains(&at[axis]))
    }

    /// Source lib:229-232 removes the top Monster, never an NPC or Player.
    /// The native caller supplies only real live Monster observations and keeps
    /// its runtime guard. Duplicate cells/identities are ambiguous, so no plan
    /// is returned; the current native placement owner forbids overlapping mobs.
    /// This read plan grants no removal or durable Item authority.
    pub fn monsters_to_reset<T: Copy + PartialEq>(
        self,
        monsters: impl IntoIterator<Item = (T, [i32; 3])>,
    ) -> Option<Vec<T>> {
        let mut cells = std::collections::BTreeSet::new();
        let mut selected = Vec::new();
        for (actor, at) in monsters {
            if !self.contains_reset(at) {
                continue;
            }
            if selected.len() == 100 || !cells.insert(at) || selected.contains(&actor) {
                return None;
            }
            selected.push(actor);
        }
        Some(selected)
    }

    /// Crystal svargrond_arena.lua:193-205,249-256: every other player in
    /// the spectator rectangle blocks admission, including unregistered players.
    pub fn occupied_by_other<T: PartialEq>(
        self,
        entrant: &T,
        occupants: impl IntoIterator<Item = (T, [i32; 3])>,
    ) -> bool {
        occupants
            .into_iter()
            .any(|(player, at)| &player != entrant && self.contains_occupant(at))
    }

    /// Occupancy uses the source's 5-tile spectator radius, not its smaller reset box.
    pub fn contains_occupant(self, at: [i32; 3]) -> bool {
        at[2] == self.center[2]
            && at[0].abs_diff(self.center[0]) <= RADIUS
            && at[1].abs_diff(self.center[1]) <= RADIUS
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PitOpening {
    pub position: [i32; 3],
    pub remove_item: u16,
    pub portal_item: u16,
    pub portal_action: u16,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DeathPlan {
    pub next_pit: u8,
    pub opening: Option<PitOpening>,
    pub speech: &'static str,
}

/// Preserve donor tier membership: it does not require the creature's array
/// index to equal PitDoor. Last-hit or party membership alone grants no credit.
/// A missing pillar suppresses portal creation but not progress/speech (kill:22-38).
pub fn death_plan(
    tier: Tier,
    pit: Pit,
    creature: &str,
    most_damage_credit: bool,
    pillar_present: bool,
) -> Option<DeathPlan> {
    if !most_damage_credit || !tier.creatures().contains(&creature) {
        return None;
    }
    Some(DeathPlan {
        next_pit: pit.0 + 1,
        opening: pillar_present.then_some(PitOpening {
            position: pit.layout().pillar,
            remove_item: DATA.remove_item,
            portal_item: DATA.portal_item,
            portal_action: DATA.portal_action,
        }),
        speech: VICTORY,
    })
}

#[cfg(test)]
#[test]
fn arena_catalogue_invariants() {
    fn distinct<T: Ord>(rows: &[T]) -> usize {
        rows.iter().collect::<std::collections::BTreeSet<_>>().len()
    }

    assert_eq!(distinct(&DATA.greenhorn), 10);
    assert_eq!(distinct(&DATA.scrapper), 10);
    assert_eq!(distinct(&DATA.warlord), 10);
    assert_eq!(distinct(&DATA.protected_items), 5);
    assert_eq!(distinct(&DATA.pits), 10);
}
