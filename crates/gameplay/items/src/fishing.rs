//! Global fishing rules shared by dispatch and the durable item owner.

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Catalogue<'a> {
    #[serde(rename = "source")]
    _source: &'a str,
    mechanical_fishing_water: [u16; 13],
    mechanical_fishing_spent_water: [u16; 13],
    water: [u16; 27],
    ordinary_water: [(u16, u16); 3],
    skinning: Vec<(u16, u16, u16, u16, u32)>,
    dirty_loot: [(u32, u32, u16); 10],
    ice_loot: [(u32, u32, u16); 4],
    sewer_loot: [(u32, u32, u16); 2],
    marble: [(u32, u32, u16); 3],
    mechanical_corpse: [(u32, u32, u16); 6],
    rare: [u16; 4],
    uncommon: [u16; 5],
    common: [u16; 6],
    trash: [u16; 5],
    inscriptions: [(u16, &'a str); 3],
}

// A malformed embedded catalogue is a build defect.
#[allow(clippy::expect_used)]
static CATALOGUE: std::sync::LazyLock<Catalogue<'static>> = std::sync::LazyLock::new(|| {
    serde_json::from_str(include_str!("../../../../content/items/fishing.json"))
        .expect("invalid embedded fishing catalogue")
});

fn rolled_item(table: &[(u32, u32, u16)], roll: u32) -> Option<u16> {
    table
        .iter()
        .find_map(|&(first, last, item)| (first..=last).contains(&roll).then_some(item))
}

oteryn_gameplay_domain::content_profile!(include_str!("../../../../content/items/angling.json"),
    fishing_rod: Key,
    worm: Key,
    fish: Key,
    nail: Key,
    desert_fishing_water: u16,
    desert_fishing_spent: u16,
    sandfish: u16,
    desert_fishing_recovery_ms: u32,
    dirty_loot_draw: u32,
);

#[test]
fn loads_angling() -> Result<(), serde_json::Error> {
    let json: serde_json::Value =
        serde_json::from_str(include_str!("../../../../content/items/angling.json"))?;
    assert_eq!(
        json,
        serde_json::json!({
            "fishing_rod": PROFILE.fishing_rod,
            "worm": PROFILE.worm,
            "fish": PROFILE.fish,
            "nail": PROFILE.nail,
            "desert_fishing_water": PROFILE.desert_fishing_water,
            "desert_fishing_spent": PROFILE.desert_fishing_spent,
            "sandfish": PROFILE.sandfish,
            "desert_fishing_recovery_ms": PROFILE.desert_fishing_recovery_ms,
            "dirty_loot_draw": PROFILE.dirty_loot_draw,
        })
    );
    Ok(())
}

pub const FISHING_ROD: &str = PROFILE.fishing_rod;
pub const WORM: &str = PROFILE.worm;
pub const FISH: &str = PROFILE.fish;
pub const NAIL: &str = PROFILE.nail;

pub const DESERT_FISHING_WATER: u16 = PROFILE.desert_fishing_water;
pub const DESERT_FISHING_SPENT: u16 = PROFILE.desert_fishing_spent;
pub const SANDFISH: u16 = PROFILE.sandfish;
/// Crystal 201189f data/items/items.xml:32065–32070.
pub const DESERT_FISHING_RECOVERY_MS: u32 = PROFILE.desert_fishing_recovery_ms;
pub static MECHANICAL_FISHING_WATER: std::sync::LazyLock<[u16; 13]> =
    std::sync::LazyLock::new(|| CATALOGUE.mechanical_fishing_water);

pub static MECHANICAL_FISHING_SPENT_WATER: std::sync::LazyLock<[u16; 13]> =
    std::sync::LazyLock::new(|| CATALOGUE.mechanical_fishing_spent_water);

/// Result of the Yalahar-sewer branch in Crystal's mechanical rod action.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum MechanicalSewerAttempt {
    NotHandled,
    SpentWater,
    Miss,
    Shocked,
    Caught { after: u16 },
}

/// Crystal `data-global/scripts/actions/other/mechanical_fishing.lua:203-248`.
/// It classifies every donor branch; the durable gathering caller uses `Caught` to consume
/// one nail, transform the water and mint the mechanical fish atomically.
pub fn mechanical_sewer_attempt(
    target: u16,
    in_sewers: bool,
    has_nail: bool,
    caught: bool,
    shock_roll: u32,
) -> MechanicalSewerAttempt {
    if !in_sewers || !has_nail {
        return MechanicalSewerAttempt::NotHandled;
    }
    if MECHANICAL_FISHING_SPENT_WATER.contains(&target) {
        return MechanicalSewerAttempt::SpentWater;
    }
    let Some(index) = MECHANICAL_FISHING_WATER.iter().position(|id| *id == target) else {
        return MechanicalSewerAttempt::NotHandled;
    };
    if !caught {
        return if (1..=FISHING_SITES.shock).contains(&shock_roll) {
            MechanicalSewerAttempt::Shocked
        } else {
            MechanicalSewerAttempt::Miss
        };
    }
    let after = MECHANICAL_FISHING_SPENT_WATER[index];
    MechanicalSewerAttempt::Caught { after }
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct FishingSites<'a> {
    special_sources: [&'a str; 3],
    ice: u16,
    hole: u16,
    dirty_loot: u16,
    fish: u16,
    mechanical_fish: u16,
    corpse: u16,
    mechanical_key: &'a str,
    ice_key: &'a str,
    sewer_x: [u16; 2],
    sewer_y: [u16; 2],
    sewer_floor: i8,
    shock: u32,
    dirty_water: [u16; 2],
    dirty_spent: [u16; 2],
    ice_decay: (u32, i64),
    recovery_ms: i64,
    desert_fish_max: u32,
    mechanical_sandfish_max: u32,
    rabbit: (u16, u16, u16, u32),
    ice_threshold: u32,
    ice_yield: (u16, u32),
    marble_yield: (u16, u32),
}

// Invalid embedded content is a build defect. Never use a partial catalogue.
#[allow(clippy::expect_used)]
static FISHING_SITES: std::sync::LazyLock<FishingSites<'static>> = std::sync::LazyLock::new(|| {
    let data: FishingSites =
        serde_json::from_str(include_str!("../../../../content/items/fishing-sites.json"))
            .expect("invalid fishing-sites content");
    assert_eq!(format!("oteryn:item.tibia.i{}", data.fish), FISH);
    assert!(
        data.sewer_x[0] <= data.sewer_x[1]
            && data.sewer_y[0] <= data.sewer_y[1]
            && data.dirty_water[0] <= data.dirty_water[1]
            && data.dirty_spent[0] <= data.dirty_spent[1]
            && data.ice_decay.1 > 0
            && data.recovery_ms > 0
            && data.ice_threshold <= 100_000
            && data.desert_fish_max <= 100_000
            && data.mechanical_sandfish_max <= 100_000
    );
    data
});

#[test]
fn loads_fishing_sites() {
    std::sync::LazyLock::force(&FISHING_SITES);
}

pub(crate) fn fish_id() -> u32 {
    u32::from(FISHING_SITES.fish)
}
pub(crate) fn special_source(key: &str) -> bool {
    FISHING_SITES.special_sources.contains(&key)
}

/// Crystal mechanical_fishing.lua:85-97,203-248.
pub fn is_yalahar_sewer_water(target: u16, x: u16, y: u16, floor: i8) -> bool {
    MECHANICAL_FISHING_WATER.contains(&target)
        && (FISHING_SITES.sewer_x[0]..=FISHING_SITES.sewer_x[1]).contains(&x)
        && (FISHING_SITES.sewer_y[0]..=FISHING_SITES.sewer_y[1]).contains(&y)
        && floor == FISHING_SITES.sewer_floor
}

/// Selects the catch and bait rules for the exact rod and water source.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum WaterFishing {
    Ordinary,
    Ice,
    Dirty,
    Desert,
    MechanicalDesert,
    ProjectedDesert,
    MechanicalSewer,
    MechanicalWater,
    /// Crystal fishing.lua: a plain rod on stinking spent water draws the
    /// baitless weighted table and leaves the water unchanged.
    DirtyLoot,
    Spent,
}

/// The baitless dirty-water table draws out of 600 (CRAFT-1 C4b weights).
pub const DIRTY_LOOT_DRAW: u32 = PROFILE.dirty_loot_draw;

fn dirty_water_loot(roll: u32) -> Option<u16> {
    rolled_item(&CATALOGUE.dirty_loot, roll)
}

impl WaterFishing {
    pub fn classify(
        tool: u16,
        target: u16,
        projected_desert: bool,
        in_sewer_water: bool,
    ) -> Option<Self> {
        use WaterFishing::*;
        Some(match (tool, target) {
            (ROD, DESERT_FISHING_WATER) if projected_desert => ProjectedDesert,
            (ROD | MECHANICAL_ROD, DESERT_FISHING_SPENT | DESERT_FISHING_WATER)
                if projected_desert =>
            {
                Spent
            }
            (ROD, DESERT_FISHING_SPENT) => Desert,
            (MECHANICAL_ROD, DESERT_FISHING_WATER) => MechanicalDesert,
            (ROD | MECHANICAL_ROD, id) if id == FISHING_SITES.ice => Ice,
            (ROD | MECHANICAL_ROD, id)
                if (FISHING_SITES.dirty_water[0]..=FISHING_SITES.dirty_water[1]).contains(&id) =>
            {
                Dirty
            }
            (ROD, id) if id == FISHING_SITES.dirty_loot => DirtyLoot,
            (ROD | MECHANICAL_ROD, id)
                if (FISHING_SITES.dirty_spent[0]..=FISHING_SITES.dirty_spent[1]).contains(&id) =>
            {
                Spent
            }
            (MECHANICAL_ROD, id) if MECHANICAL_FISHING_SPENT_WATER.contains(&id) => Spent,
            (MECHANICAL_ROD, target)
                if in_sewer_water && MECHANICAL_FISHING_WATER.contains(&target) =>
            {
                MechanicalSewer
            }
            (MECHANICAL_ROD, target) if MECHANICAL_FISHING_WATER.contains(&target) => {
                MechanicalWater
            }
            (ROD, id)
                if CATALOGUE
                    .ordinary_water
                    .iter()
                    .any(|&(lo, hi)| (lo..=hi).contains(&id)) =>
            {
                Ordinary
            }
            _ => return None,
        })
    }

    pub fn bait(self) -> &'static str {
        match self {
            Self::MechanicalSewer => NAIL,
            _ => WORM,
        }
    }

    pub fn catch(self, target: u16, loot: u32) -> Option<GatheringAttempt> {
        use WaterFishing::*;
        if !(1..=100_000).contains(&loot) {
            return None;
        }
        let (after, yield_item) = match self {
            Ordinary | Spent => return None,
            DirtyLoot => (FISHING_SITES.dirty_loot, Some(dirty_water_loot(loot)?)),
            Ice => (FISHING_SITES.hole, rolled_item(&CATALOGUE.ice_loot, loot)),
            Dirty => (
                target.checked_sub(3)?,
                rolled_item(&CATALOGUE.sewer_loot, loot),
            ),
            Desert => (
                DESERT_FISHING_WATER,
                Some(if loot > FISHING_SITES.desert_fish_max {
                    SANDFISH
                } else {
                    FISHING_SITES.fish
                }),
            ),
            MechanicalDesert | ProjectedDesert => (
                DESERT_FISHING_SPENT,
                (loot <= FISHING_SITES.mechanical_sandfish_max).then_some(SANDFISH),
            ),
            MechanicalSewer | MechanicalWater => {
                let MechanicalSewerAttempt::Caught { after } =
                    mechanical_sewer_attempt(target, true, true, true, 100)
                else {
                    return None;
                };
                (
                    after,
                    Some(if self == MechanicalSewer {
                        FISHING_SITES.mechanical_fish
                    } else {
                        FISHING_SITES.fish
                    }),
                )
            }
        };
        Some(GatheringAttempt {
            after: Some(after),
            yield_item,
            consumes_bait: self != DirtyLoot,
        })
    }

    pub fn decay(self, target: u16) -> Vec<(u32, i64)> {
        match self {
            Self::Ice => vec![FISHING_SITES.ice_decay],
            Self::MechanicalDesert | Self::ProjectedDesert => vec![(
                u32::from(DESERT_FISHING_WATER),
                i64::from(DESERT_FISHING_RECOVERY_MS),
            )],
            Self::Dirty | Self::MechanicalSewer | Self::MechanicalWater => {
                vec![(u32::from(target), FISHING_SITES.recovery_ms)]
            }
            Self::Ordinary | Self::Desert | Self::DirtyLoot | Self::Spent => Vec::new(),
        }
    }
}

/// The donor target kind determines when a target is spent and where its yield belongs.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum GatheringTarget {
    Corpse { spent_item: u16 },
    FishingWater { spent_item: u16 },
    Ice { spent_item: u16 },
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct GatheringYield {
    pub item: u16,
    pub threshold: u32,
}

const TOOL_SOURCE: &str = include_str!("../../../../content/items/skinning-tools.json");

// Both tool predicates are public const functions. Read the fixed numeric
// arrays in declaration order and verify the named schema with Serde.
const fn ids<const N: usize>(source: &mut &str) -> [u16; N] {
    while source.as_bytes()[0] != b'[' {
        *source = source.split_at(1).1;
    }
    let mut out = [0; N];
    let mut i = 0;
    while i < N {
        *source = source.split_at(1).1;
        while source.as_bytes()[0].is_ascii_whitespace() {
            *source = source.split_at(1).1;
        }
        let mut end = 0;
        while source.as_bytes()[end].is_ascii_digit() {
            end += 1;
        }
        let Ok(id) = u16::from_str_radix(source.split_at(end).0, 10) else {
            unreachable!()
        };
        out[i] = id;
        *source = source.split_at(end).1;
        while source.as_bytes()[0].is_ascii_whitespace() {
            *source = source.split_at(1).1;
        }
        i += 1;
        assert!(source.as_bytes()[0] == if i == N { b']' } else { b',' });
    }
    out
}
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct ToolIds<'a> {
    #[serde(rename = "source")]
    _source: &'a str,
    rods: [u16; 2],
    rabbit_knives: [u16; 4],
    sculpture_tools: [u16; 2],
    sculpture_targets: [u16; 5],
    ice_successors: [u16; 4],
}

const TOOLS: ToolIds<'static> = {
    let mut source = TOOL_SOURCE;
    ToolIds {
        _source: TOOL_SOURCE,
        rods: ids(&mut source),
        rabbit_knives: ids(&mut source),
        sculpture_tools: ids(&mut source),
        sculpture_targets: ids(&mut source),
        ice_successors: ids(&mut source),
    }
};
const ROD: u16 = TOOLS.rods[0];
const MECHANICAL_ROD: u16 = TOOLS.rods[1];

/// Crystal's `fishing:allowFarUse(true)`: both rods reach the water without standing at it.
pub fn casts_afar(tool: u16) -> bool {
    matches!(tool, ROD | MECHANICAL_ROD)
}

/// `Actions::canUseFar`: seven columns and five rows; the caller checks floor and sight.
pub fn cast_reaches(columns: u32, rows: u32) -> bool {
    columns <= 7 && rows <= 5
}

const fn includes(ids: &[u16], id: u16) -> bool {
    let mut i = 0;
    while i < ids.len() {
        if ids[i] == id {
            return true;
        }
        i += 1;
    }
    false
}

#[test]
fn skinning_catalogue_invariants() -> Result<(), serde_json::Error> {
    let data: ToolIds = serde_json::from_str(TOOL_SOURCE)?;
    assert_eq!(TOOLS.rods, data.rods);
    assert_eq!(TOOLS.rabbit_knives, data.rabbit_knives);
    assert_eq!(TOOLS.sculpture_tools, data.sculpture_tools);
    assert_eq!(TOOLS.sculpture_targets, data.sculpture_targets);
    assert_eq!(TOOLS.ice_successors, data.ice_successors);
    assert!(data.sculpture_targets.windows(2).all(|w| w[0] < w[1]));
    Ok(())
}

/// Crystal skinning.lua:16 and register_actions.lua:1070–1078.
pub const fn rabbit_skinning_knife(tool: u16) -> bool {
    includes(&TOOLS.rabbit_knives, tool)
}

/// Only provenance-bound corpses may use the quest rabbit recipe.
pub fn corpse_skinning_rule(tool: u16, corpse: u16) -> Option<(GatheringTarget, GatheringYield)> {
    if corpse == FISHING_SITES.rabbit.0 && rabbit_skinning_knife(tool) {
        return Some((
            GatheringTarget::Corpse {
                spent_item: FISHING_SITES.rabbit.1,
            },
            GatheringYield {
                item: FISHING_SITES.rabbit.2,
                threshold: FISHING_SITES.rabbit.3,
            },
        ));
    }
    gathering_rule(tool, corpse)
}

/// Global/Crystal-compatible, bounded gathering rows used by the item-use dispatcher.
/// Thresholds are out of 100,000, as used by the donor skinning script.
pub fn gathering_rule(tool: u16, target: u16) -> Option<(GatheringTarget, GatheringYield)> {
    // Crystal data-crystal/scripts/actions/tools/skinning.lua:3-351,363,394.
    // Keep every simple corpse row in the donor table.
    let (spent_item, item, threshold) = match (tool, target) {
        _ if includes(&TOOLS.sculpture_tools, tool) && target == TOOLS.sculpture_targets[4] => {
            return Some((
                GatheringTarget::Corpse { spent_item: 0 },
                GatheringYield {
                    item: FISHING_SITES.marble_yield.0,
                    threshold: FISHING_SITES.marble_yield.1,
                },
            ));
        }
        _ if is_sculpture(tool, target) => {
            // Crystal Global skinning.lua:3-8,153-171.
            let next = TOOLS.ice_successors[TOOLS
                .sculpture_targets
                .iter()
                .position(|&id| id == target)?];
            return Some((
                GatheringTarget::Ice { spent_item: next },
                GatheringYield {
                    item: next,
                    threshold: FISHING_SITES.ice_threshold,
                },
            ));
        }
        (ROD, id) if id == FISHING_SITES.ice => {
            return Some((
                GatheringTarget::FishingWater {
                    spent_item: FISHING_SITES.hole,
                },
                GatheringYield {
                    item: FISHING_SITES.ice_yield.0,
                    threshold: FISHING_SITES.ice_yield.1,
                },
            ));
        }
        (MECHANICAL_ROD, id) if id == FISHING_SITES.ice => {
            return Some((
                GatheringTarget::FishingWater {
                    spent_item: FISHING_SITES.hole,
                },
                GatheringYield {
                    item: FISHING_SITES.ice_yield.0,
                    threshold: FISHING_SITES.ice_yield.1,
                },
            ));
        }
        (MECHANICAL_ROD, target) if MECHANICAL_FISHING_WATER.contains(&target) => {
            return Some((
                GatheringTarget::FishingWater { spent_item: target },
                GatheringYield {
                    item: FISHING_SITES.mechanical_fish,
                    threshold: 100_000,
                },
            ));
        }
        _ => CATALOGUE
            .skinning
            .iter()
            .find_map(|&(knife, corpse, spent, item, threshold)| {
                ((tool, target) == (knife, corpse)).then_some((spent, item, threshold))
            })?,
    };
    Some((
        GatheringTarget::Corpse { spent_item },
        GatheringYield { item, threshold },
    ))
}

pub fn gathering_yield(row: GatheringYield, roll: u32) -> Option<u16> {
    ((1..=100_000).contains(&roll) && roll <= row.threshold).then_some(row.item)
}

/// Both tools share the ice and marble recipes. The caller owns target custody.
pub const fn is_sculpture(tool: u16, target: u16) -> bool {
    includes(&TOOLS.sculpture_tools, tool) && includes(&TOOLS.sculpture_targets, target)
}

/// An ice success replaces the target, while marble mints a separate figurine.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct GatheringAttempt {
    pub after: Option<u16>,
    pub yield_item: Option<u16>,
    pub consumes_bait: bool,
}

/// Crystal skinning.lua:158-172,310-339; fishing.lua:52-81.
/// Failed catches leave the hole untouched; corpse attempts always mark the corpse.
pub fn gathering_attempt(
    tool: u16,
    target: u16,
    skill: u16,
    catch_roll: u32,
    yield_roll: u32,
) -> Option<GatheringAttempt> {
    if let Some(mode) = WaterFishing::classify(
        tool,
        target,
        tool == ROD && target == DESERT_FISHING_WATER,
        MECHANICAL_FISHING_WATER.contains(&target),
    ) && matches!(
        mode,
        WaterFishing::ProjectedDesert
            | WaterFishing::Dirty
            | WaterFishing::MechanicalSewer
            | WaterFishing::Ice
    ) {
        return catches(skill, catch_roll)
            .then(|| mode.catch(target, yield_roll))
            .flatten();
    }
    if includes(&TOOLS.sculpture_tools, tool) && target == TOOLS.sculpture_targets[4] {
        if !(1..=100_000).contains(&yield_roll) {
            return None;
        }
        return Some(GatheringAttempt {
            after: None,
            yield_item: rolled_item(&CATALOGUE.marble, yield_roll),
            consumes_bait: false,
        });
    }
    let (kind, row) = gathering_rule(tool, target)?;
    if !(1..=100_000).contains(&yield_roll) {
        return None;
    }
    Some(match kind {
        GatheringTarget::Corpse { spent_item } => GatheringAttempt {
            after: Some(spent_item),
            yield_item: gathering_yield(row, yield_roll),
            consumes_bait: false,
        },
        GatheringTarget::Ice { spent_item } => GatheringAttempt {
            after: (yield_roll <= row.threshold).then_some(spent_item),
            yield_item: None,
            consumes_bait: false,
        },
        GatheringTarget::FishingWater { .. } => return None,
    })
}

/// Crystal 201189f, Global skinning.lua:10-14,176-181.
pub fn marble_inscription(item: u16, sculptor: &str) -> Option<String> {
    let (_, template) = CATALOGUE.inscriptions.iter().find(|(id, _)| *id == item)?;
    Some(template.replace("|PLAYERNAME|", sculptor))
}

pub static WATER: std::sync::LazyLock<[u16; 27]> = std::sync::LazyLock::new(|| CATALOGUE.water);

/// Global's chance, represented in thousandths of one percent to avoid floats.
pub fn catch_threshold(skill: u16) -> u32 {
    let scaled = 10_000_i64 + (i64::from(skill) - 10) * 597;
    scaled.clamp(10_000, 50_000) as u32
}

pub fn catches(skill: u16, roll: u32) -> bool {
    // Each group of 1,000 equiprobable draws maps to one integer percent (CRAFT-1 C4).
    (1..=100_000).contains(&roll) && roll.div_ceil(1_000) * 1_000 <= catch_threshold(skill)
}

/// Rod admission used before dispatch trains fishing or consumes bait.
/// Crystal data-global/scripts/actions/other/mechanical_fishing.lua:334-346,378.
/// Only its ice-hole gathering slice is admitted for the mechanical rod here.
pub fn accepts_fishing_rod(tool_key: &str, water_key: &str) -> bool {
    (tool_key == FISHING_ROD && is_water(water_key))
        || (tool_key == FISHING_SITES.mechanical_key && water_key == FISHING_SITES.ice_key)
}

pub fn is_water(production_key: &str) -> bool {
    production_key
        .strip_prefix("oteryn:item.tibia.i")
        .and_then(|id| id.parse::<u16>().ok())
        .is_some_and(|id| {
            WATER.contains(&id)
                || MECHANICAL_FISHING_WATER.contains(&id)
                || MECHANICAL_FISHING_SPENT_WATER.contains(&id)
        })
}

#[cfg(test)]
#[test]
fn fishing_catalogue_invariants() {
    fn distinct<T: Ord>(rows: &[T]) -> usize {
        rows.iter().collect::<std::collections::BTreeSet<_>>().len()
    }

    assert_eq!(CATALOGUE.mechanical_fishing_water.len(), 13);
    assert_eq!(CATALOGUE.mechanical_fishing_spent_water.len(), 13);
    assert_eq!(CATALOGUE.water.len(), 27);
    assert_eq!(CATALOGUE.ordinary_water.len(), 3);
    assert_eq!(CATALOGUE.skinning.len(), 55);
    assert_eq!(CATALOGUE.dirty_loot.len(), 10);
    assert_eq!(CATALOGUE.ice_loot.len(), 4);
    assert_eq!(CATALOGUE.sewer_loot.len(), 2);
    assert_eq!(CATALOGUE.marble.len(), 3);
    assert_eq!(CATALOGUE.mechanical_corpse.len(), 6);
    assert_eq!(CATALOGUE.rare.len(), 4);
    assert_eq!(CATALOGUE.uncommon.len(), 5);
    assert_eq!(CATALOGUE.common.len(), 6);
    assert_eq!(CATALOGUE.trash.len(), 5);
    assert_eq!(CATALOGUE.inscriptions.len(), 3);
    assert_eq!(distinct(&CATALOGUE.mechanical_fishing_water), 13);
    assert_eq!(distinct(&CATALOGUE.mechanical_fishing_spent_water), 13);
    assert_eq!(distinct(&CATALOGUE.water), 27);
    assert!(WATER.windows(2).all(|w| w[0] < w[1]));
    assert_eq!(
        CATALOGUE
            .skinning
            .iter()
            .map(|r| (r.0, r.1))
            .collect::<std::collections::BTreeSet<_>>()
            .len(),
        55
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_rods_cast_seven_by_five_tiles_away() {
        assert!(casts_afar(3483) && casts_afar(9306));
        assert!(!casts_afar(3457));
        assert!(cast_reaches(7, 5));
        assert!(!cast_reaches(8, 0) && !cast_reaches(0, 6));
    }

    #[test]
    fn wcontrib_dirty_water_uses_source_yields_and_spent_tiles() {
        for tool in [3483, 9306] {
            for target in 12561..=12563 {
                for (roll, item) in [
                    (1, Some(12557)),
                    (300, Some(12557)),
                    (301, Some(3111)),
                    (30_000, Some(3111)),
                    (30_001, None),
                    (100_000, None),
                ] {
                    assert_eq!(
                        gathering_attempt(tool, target, 10, 10_000, roll),
                        Some(GatheringAttempt {
                            after: Some(target - 3),
                            yield_item: item,
                            consumes_bait: true
                        })
                    );
                }
                assert_eq!(gathering_attempt(tool, target, 10, 10_001, 1), None);
                assert_eq!(gathering_attempt(tool, target - 3, 10, 1, 1), None);
            }
        }
    }

    #[test]
    fn catches_uses_the_craft1_integer_percent_draw() {
        // CRAFT-1 C4: uniform U in 1..=100; 1,000 * U <= the scaled curve.
        for (skill, expected) in [(0, 10_000), (20, 15_000), (77, 49_000), (78, 50_000)] {
            assert_eq!(
                (1..=100_000).filter(|&roll| catches(skill, roll)).count(),
                expected
            );
        }
        assert!(catches(20, 15_000));
        assert!(!catches(20, 15_001));
        assert!(!catches(20, 15_970));
        assert!(!catches(20, 0));
        assert!(!catches(20, 100_001));
    }

    #[test]
    fn m09_mechanical_rod_is_admitted_on_ice_holes() {
        assert!(accepts_fishing_rod(
            "oteryn:item.tibia.i9306",
            "oteryn:item.tibia.i7236"
        ));
        assert!(!accepts_fishing_rod(
            "oteryn:item.tibia.i9306",
            "oteryn:item.tibia.i629"
        ));
        assert!(!accepts_fishing_rod(
            "oteryn:item.tibia.i3456",
            "oteryn:item.tibia.i7236"
        ));
        assert!(accepts_fishing_rod(FISHING_ROD, "oteryn:item.tibia.i629"));
    }

    #[test]
    fn m09_mechanical_rod_ice_hole_catch_and_loot_boundaries() {
        assert_eq!(gathering_attempt(9306, 7236, 10, 10_001, 1), None);
        assert_eq!(gathering_attempt(9306, 7236, 10, 1, 0), None);
        for (roll, item) in [
            (1, 7158),
            (1000, 7158),
            (1001, 3580),
            (4000, 3580),
            (4001, 7159),
            (10000, 7159),
            (10001, 3578),
            (100000, 3578),
        ] {
            assert_eq!(
                gathering_attempt(9306, 7236, 10, 10_000, roll),
                Some(GatheringAttempt {
                    after: Some(7237),
                    yield_item: Some(item),
                    consumes_bait: true,
                })
            );
        }
        assert!(gathering_rule(9306, 7237).is_none());
    }

    #[test]
    fn m09_mechanical_fishing_sewer_bounds_and_fish_are_pinned() {
        // Crystal data-global/scripts/actions/other/mechanical_fishing.lua:85-97,203-248.
        assert!(is_yalahar_sewer_water(4597, 32736, 31142, -8));
        assert!(is_yalahar_sewer_water(21312, 32854, 31260, -8));
        assert!(!is_yalahar_sewer_water(4597, 32735, 31142, -8));
        assert!(!is_yalahar_sewer_water(4597, 32736, 31142, -7));
        assert_eq!(
            gathering_attempt(9306, 4597, 10, 10_000, 1),
            Some(GatheringAttempt {
                after: Some(4609),
                yield_item: Some(9307),
                consumes_bait: true,
            })
        );
        assert_eq!(gathering_attempt(9306, 4597, 10, 10_001, 1), None);
    }

    #[test]
    fn m09_mechanical_fishing_covers_every_sewer_branch() {
        // Crystal data-global/scripts/actions/other/mechanical_fishing.lua:203-248.
        assert_eq!(
            mechanical_sewer_attempt(4597, false, true, true, 1),
            MechanicalSewerAttempt::NotHandled
        );
        assert_eq!(
            mechanical_sewer_attempt(4597, true, false, true, 1),
            MechanicalSewerAttempt::NotHandled
        );
        assert_eq!(
            mechanical_sewer_attempt(4609, true, true, true, 1),
            MechanicalSewerAttempt::SpentWater
        );
        assert_eq!(
            mechanical_sewer_attempt(4597, true, true, false, 11),
            MechanicalSewerAttempt::Miss
        );
        assert_eq!(
            mechanical_sewer_attempt(4597, true, true, false, 10),
            MechanicalSewerAttempt::Shocked
        );
        for (target, after) in [(4597, 4609), (629, 4809), (21312, 21314)] {
            assert_eq!(
                mechanical_sewer_attempt(target, true, true, true, 100),
                MechanicalSewerAttempt::Caught { after }
            );
        }
    }

    #[test]
    fn m09_both_sculpting_tools_reach_the_non_simple_ice_row() {
        // Crystal data-global/scripts/actions/tools/skinning.lua:3-8,153-171.
        for tool in [5908, 5942] {
            assert!(gathering_rule(tool, 7441).is_some());
            assert_eq!(
                gathering_attempt(tool, 7441, 10, 1, 22_344),
                Some(GatheringAttempt {
                    after: Some(7442),
                    yield_item: None,
                    consumes_bait: false,
                })
            );
            assert_eq!(
                gathering_attempt(tool, 7441, 10, 1, 22_345),
                Some(GatheringAttempt {
                    after: None,
                    yield_item: None,
                    consumes_bait: false,
                })
            );
        }
    }

    #[test]
    fn m09_all_corpse_rows_use_donor_thresholds_out_of_100000() {
        // Crystal data-crystal/scripts/actions/tools/skinning.lua:6-350,363,394.
        for (tool, target, spent, item, threshold) in [
            (5908, 4272, 4012, 5878, 7000),
            (5908, 5969, 4012, 5878, 7000),
            (5908, 4052, 4053, 5878, 7000),
            (5908, 5982, 4053, 5878, 7000),
            (5908, 4047, 4048, 5878, 7000),
            (5908, 5981, 4048, 5878, 7000),
            (5908, 4057, 4058, 5878, 7000),
            (5908, 5983, 4058, 5878, 7000),
            (5908, 21092, 21093, 5878, 7000),
            (5908, 21091, 21093, 5878, 7000),
            (5908, 21096, 21097, 5878, 7000),
            (5908, 21095, 21097, 5878, 7000),
            (5908, 21100, 21101, 5878, 7000),
            (5908, 21099, 21101, 5878, 7000),
            (5908, 21000, 21002, 5878, 7000),
            (5908, 21001, 21002, 5878, 7000),
            (5908, 21004, 21006, 5878, 7000),
            (5908, 21005, 21006, 5878, 7000),
            (5908, 20996, 20998, 5878, 7000),
            (5908, 20997, 20998, 5878, 7000),
            (5908, 4324, 4325, 5876, 6000),
            (5908, 6040, 4325, 5876, 6000),
            (5908, 4327, 4328, 5876, 6000),
            (5908, 6041, 4328, 5876, 6000),
            (5908, 4321, 4322, 5876, 6000),
            (5908, 4239, 4322, 5876, 6000),
            (5908, 10368, 10369, 5876, 10000),
            (5908, 10371, 10369, 5876, 10000),
            (5908, 10360, 10361, 5876, 10000),
            (5908, 10363, 10361, 5876, 10000),
            (5908, 10352, 10353, 5876, 10000),
            (5908, 10355, 10353, 5876, 10000),
            (5908, 10364, 10365, 5876, 10000),
            (5908, 10367, 10365, 5876, 10000),
            (5908, 4286, 4287, 5877, 5000),
            (5908, 5973, 4287, 5877, 5000),
            (5908, 4062, 4063, 5948, 5000),
            (5908, 5984, 4063, 5948, 5000),
            (5908, 4112, 4113, 5893, 10000),
            (5908, 5999, 4113, 5893, 10000),
            (5908, 4212, 4213, 5925, 6000),
            (5908, 6030, 4213, 5925, 6000),
            (5908, 22743, 22744, 24842, 50000),
            (5908, 22742, 22744, 24842, 50000),
            (5942, 4097, 4098, 5906, 3000),
            (5942, 5995, 4098, 5906, 3000),
            (5942, 4137, 4138, 5905, 6000),
            (5942, 6006, 4138, 5905, 6000),
            (5942, 8738, 8742, 5905, 6000),
            (5942, 8744, 8742, 5905, 6000),
            (5942, 18958, 18959, 5905, 6000),
            (5942, 18961, 18959, 5905, 6000),
        ] {
            assert_eq!(
                gathering_rule(tool, target),
                Some((
                    GatheringTarget::Corpse { spent_item: spent },
                    GatheringYield { item, threshold }
                ))
            );
            for roll in [1, threshold, threshold + 1, 100_000] {
                assert_eq!(
                    gathering_attempt(tool, target, 10, 1, roll),
                    Some(GatheringAttempt {
                        after: Some(spent),
                        yield_item: (roll <= threshold).then_some(item),
                        consumes_bait: false,
                    })
                );
            }
            for invalid in [0, 100_001] {
                assert_eq!(gathering_attempt(tool, target, 10, 1, invalid), None);
            }
        }
    }

    #[test]
    fn m09_marble_sculpture_uses_ordered_chance_tiers_and_removes_the_rock() {
        // Crystal data-global/scripts/actions/tools/skinning.lua:10-14,174-195.
        for tool in [5908, 5942] {
            for (roll, item) in [
                (1, Some(10429)),
                (10_000, Some(10429)),
                (10_001, Some(10428)),
                (26_764, Some(10428)),
                (26_765, Some(10427)),
                (60_000, Some(10427)),
                (60_001, None),
                (100_000, None),
            ] {
                assert_eq!(
                    gathering_attempt(tool, 10426, 10, 1, roll),
                    Some(GatheringAttempt {
                        after: None,
                        yield_item: item,
                        consumes_bait: false,
                    })
                );
            }
        }
    }

    #[test]
    fn m09_ice_sculpture_chain_uses_each_donor_threshold() {
        // Crystal data-global/scripts/actions/tools/skinning.lua:3-8,153-171.
        for tool in [5908, 5942] {
            for (target, next, threshold) in [
                (7441, 7442, 22_344),
                (7442, 7444, 22_344),
                (7444, 7445, 22_344),
                (7445, 7446, 22_344),
            ] {
                assert_eq!(
                    gathering_attempt(tool, target, 10, 1, threshold),
                    Some(GatheringAttempt {
                        after: Some(next),
                        yield_item: None,
                        consumes_bait: false,
                    })
                );
                assert_eq!(
                    gathering_attempt(tool, target, 10, 1, threshold + 1),
                    Some(GatheringAttempt {
                        after: None,
                        yield_item: None,
                        consumes_bait: false,
                    })
                );
            }
        }
    }

    #[test]
    fn global_curve_is_clamped_and_uses_the_reference_slope() {
        assert_eq!(catch_threshold(10), 10_000);
        assert_eq!(catch_threshold(20), 15_970);
        assert_eq!(catch_threshold(77), 49_999);
        assert_eq!(catch_threshold(78), 50_000);
        assert!(catches(10, 10_000));
        assert!(!catches(10, 10_001));
    }

    #[test]
    fn only_the_global_water_catalogue_is_accepted() {
        assert!(is_water("oteryn:item.tibia.i4597"));
        assert!(is_water("oteryn:item.tibia.i13989"));
        assert!(!is_water("oteryn:item.tibia.i4596"));
    }

    #[test]
    fn rabbit_skinning_requires_the_durable_corpse_route() {
        assert_eq!(gathering_rule(5908, 12172), None);
        assert_eq!(gathering_rule(5908, 4301), None);
        assert_eq!(corpse_skinning_rule(5908, 6017), None);
        assert_eq!(corpse_skinning_rule(5942, 4301), None);
        for tool in [3469, 5908, 9594, 9598] {
            assert_eq!(
                corpse_skinning_rule(tool, 4301),
                Some((
                    GatheringTarget::Corpse { spent_item: 4302 },
                    GatheringYield {
                        item: 12172,
                        threshold: 25_000,
                    }
                )),
            );
        }
    }

    #[test]
    fn seeded_gathering_rows_pin_yields_and_failed_attempts_spend_targets() {
        for (tool, target, spent, item, threshold) in [
            (5908, 5969, 4012, 5878, 7_000),
            (5908, 6040, 4325, 5876, 6_000),
            (5908, 5973, 4287, 5877, 5_000),
            (5908, 5984, 4063, 5948, 5_000),
        ] {
            let row = GatheringYield { item, threshold };
            assert_eq!(
                gathering_rule(tool, target),
                Some((GatheringTarget::Corpse { spent_item: spent }, row))
            );
            assert_eq!(gathering_yield(row, threshold), Some(item));
            assert_eq!(gathering_yield(row, threshold + 1), None);
        }
        let ice_row = GatheringYield {
            item: 7442,
            // Crystal Global skinning.lua:4 pins the first-stage chance.
            threshold: 22_344,
        };
        assert_eq!(
            gathering_rule(5908, 7441),
            Some((GatheringTarget::Ice { spent_item: 7442 }, ice_row))
        );
        assert_eq!(gathering_yield(ice_row, 22_345), None);
        let fishing_row = GatheringYield {
            item: 7158,
            threshold: 1_000,
        };
        assert_eq!(
            gathering_rule(3483, 7236),
            Some((
                GatheringTarget::FishingWater { spent_item: 7237 },
                fishing_row
            ))
        );
        assert_eq!(gathering_yield(fishing_row, 1_000), Some(7158));
    }
    #[test]
    fn m09_dusting_uses_the_blessed_wooden_stake() {
        for (target, spent, item) in [(5995, 4098, 5906), (6006, 4138, 5905)] {
            assert_eq!(
                gathering_rule(5942, target),
                Some((
                    GatheringTarget::Corpse { spent_item: spent },
                    GatheringYield {
                        item,
                        threshold: if item == 5906 { 3_000 } else { 6_000 }
                    },
                ))
            );
            assert!(gathering_rule(3483, target).is_none());
        }
    }

    #[test]
    fn m09_corpse_attempt_marks_success_and_failure() {
        for (tool, target, spent, item, threshold) in [
            (5908, 5969, 4012, 5878, 7_000),
            (5942, 5995, 4098, 5906, 3_000),
        ] {
            assert_eq!(
                gathering_attempt(tool, target, 10, 100_000, threshold),
                Some(GatheringAttempt {
                    after: Some(spent),
                    yield_item: Some(item),
                    consumes_bait: false
                })
            );
            assert_eq!(
                gathering_attempt(tool, target, 10, 1, threshold + 1),
                Some(GatheringAttempt {
                    after: Some(spent),
                    yield_item: None,
                    consumes_bait: false
                })
            );
        }
    }
    #[test]
    fn m09_ice_success_is_map_only_and_failure_removes_block() {
        for tool in [5908, 5942] {
            assert_eq!(
                gathering_attempt(tool, 7441, 10, 1, 22_344),
                Some(GatheringAttempt {
                    after: Some(7442),
                    yield_item: None,
                    consumes_bait: false
                })
            );
            assert_eq!(
                gathering_attempt(tool, 7441, 10, 1, 22_345),
                Some(GatheringAttempt {
                    after: None,
                    yield_item: None,
                    consumes_bait: false
                })
            );
        }
    }
    #[test]
    fn m09_ice_hole_changes_only_after_catch_and_rare_is_one_percent() {
        assert_eq!(gathering_attempt(3483, 7236, 10, 10_001, 1), None);
        for (roll, item) in [
            (1, 7158),
            (1000, 7158),
            (1001, 3580),
            (4000, 3580),
            (4001, 7159),
            (10_000, 7159),
            (10_001, 3578),
            (100_000, 3578),
        ] {
            assert_eq!(
                gathering_attempt(3483, 7236, 10, 10_000, roll),
                Some(GatheringAttempt {
                    after: Some(7237),
                    yield_item: Some(item),
                    consumes_bait: true
                })
            );
        }
    }
}

#[cfg(test)]
mod m41_tests;

#[test]
fn desert_rod_spends_water_and_worm_only_on_success_and_sandfish_is_one_percent() {
    for roll in [1, 1000, 1001, 100000] {
        assert_eq!(
            gathering_attempt(3483, 13989, 100, 1, roll),
            Some(GatheringAttempt {
                after: Some(13988),
                yield_item: (roll <= 1000).then_some(13992),
                consumes_bait: true
            })
        );
    }
    assert_eq!(gathering_attempt(3483, 13989, 10, 100000, 1), None);
    assert_eq!(gathering_attempt(3483, 13988, 100, 1, 1), None);
}
#[test]
fn fishing_sources_corpse_rolls_match_each_rods_donor_tiers() {
    for (rod, total, expected) in [
        (
            3483,
            6_000,
            &[
                (None, 0),
                (Some(281), 15),
                (Some(12557), 15),
                (Some(7158), 24),
                (Some(3052), 70),
                (Some(3578), 1_080),
            ][..],
        ),
        (
            9306,
            10_000,
            &[
                (None, 8_885),
                (Some(3026), 500),
                (Some(3029), 301),
                (Some(3032), 201),
                (Some(281), 51),
                (Some(282), 51),
                (Some(9303), 11),
            ][..],
        ),
    ] {
        for &(item, count) in expected {
            assert_eq!(
                (0..total)
                    .filter(|&draw| corpse_fishing_yield(rod, draw) == item)
                    .count(),
                count,
                "rod {rod} item {item:?}"
            );
        }
    }
}
pub fn is_fishing_corpse(tool: u16, target: u16) -> bool {
    matches!(tool, ROD | MECHANICAL_ROD) && target == FISHING_SITES.corpse
}

/// Tier shares of the ordinary rod. A module, because this file already has a `PROFILE`.
mod corpse_tiers {
    oteryn_gameplay_domain::content_profile!(include_str!("../../../../content/items/corpse-fishing-tiers.json"),
        draws: u64,
        tiers: [(u64, u64); 4],
    );

    pub(super) const DRAWS: u64 = PROFILE.draws;
    /// End of the tier and the draws of each of its items.
    pub(super) const TIERS: [(u64, u64); 4] = PROFILE.tiers;

    #[test]
    fn loads_corpse_fishing_tiers() -> Result<(), serde_json::Error> {
        let json: serde_json::Value = serde_json::from_str(include_str!(
            "../../../../content/items/corpse-fishing-tiers.json"
        ))?;
        assert_eq!(
            json,
            serde_json::json!({
                "draws": PROFILE.draws,
                "tiers": PROFILE.tiers,
            })
        );
        Ok(())
    }
}

/// Crystal data-crystal/scripts/actions/tools/fishing.lua:3-7,17-38 and
/// data-global/scripts/actions/other/mechanical_fishing.lua:62-71,272-295.
pub fn corpse_fishing_yield(tool: u16, draw: u64) -> Option<u16> {
    match tool {
        ROD => {
            // The donor first chooses a rarity, then an equiprobable item from that tier.
            // Each tier is represented exactly on a common 6,000-outcome denominator.
            let roll = draw % corpse_tiers::DRAWS;
            let tables: [&[u16]; 4] = [
                &CATALOGUE.rare,
                &CATALOGUE.uncommon,
                &CATALOGUE.common,
                &CATALOGUE.trash,
            ];
            let mut first = 0;
            for ((end, width), items) in corpse_tiers::TIERS.into_iter().zip(tables) {
                if roll < end {
                    let index = usize::try_from((roll - first) / width).ok()?;
                    return items.get(index).copied();
                }
                first = end;
            }
            None
        }
        MECHANICAL_ROD => rolled_item(&CATALOGUE.mechanical_corpse, (draw % 10_000 + 1) as u32),
        _ => None,
    }
}

#[test]
fn authored_desert_water_uses_four_percent_sandfish_and_separate_spent_tiles() {
    assert_eq!(
        authored_desert_catch(3483, 13988, 10, 1, 96000).and_then(|p| p.yield_item),
        Some(3578)
    );
    assert_eq!(
        authored_desert_catch(3483, 13988, 10, 1, 96001).and_then(|p| p.yield_item),
        Some(SANDFISH)
    );
    assert_eq!(
        authored_desert_catch(9306, 13989, 10, 1, 1000).and_then(|p| p.yield_item),
        Some(SANDFISH)
    );
    assert_eq!(
        authored_desert_catch(9306, 13989, 10, 1, 1001).map(|p| p.yield_item),
        Some(None)
    );
    assert!(authored_desert_catch(9306, 13988, 10, 1, 1).is_none());
    assert!(authored_desert_catch(3483, 13989, 10, 1, 1).is_none());
}

/// Authored water uses the opposite live/spent pair from the reset-projected river.
pub fn authored_desert_catch(
    tool: u16,
    target: u16,
    skill: u16,
    roll: u32,
    loot: u32,
) -> Option<GatheringAttempt> {
    if !catches(skill, roll) || !(1..=100_000).contains(&loot) {
        return None;
    }
    let mode = WaterFishing::classify(tool, target, false, false)?;
    if !matches!(mode, WaterFishing::Desert | WaterFishing::MechanicalDesert) {
        return None;
    }
    mode.catch(target, loot)
}
