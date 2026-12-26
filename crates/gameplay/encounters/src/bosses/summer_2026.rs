//! Source-qualified Summer callbacks composed with the shared spell and condition owners.
//! Entry, party gates, cooldowns and normal/final transitions remain source-unavailable.
type Key = &'static str;
oteryn_gameplay_world::map::content_constants! {
    "../../../../../content/encounters/bosses/summer-mechanics.json",
    cannon_charge_per_crystal: u16,
    fanatic_count: usize,
    cannon_quotas: [u16; 2],
    plate_quotas: [u16; 2],
    cannon_ms: u32,
    crystal_ms: u32,
    plate_ms: u32,
    rivals_ms: u32,
    disruptive_ms: u32,
    curse_interval_ms: u64,
    curse_tick_ms: u32,
    curse_chance_ppm: u32,
    caster: Key,
    ability: Key,
    condition: Key,
    stations: u8,
}

use super::phase_controller::timed::{ChargeCycle, OrderedCycle, Simultaneous, Window};
use crate::content::ProjectV2AuthoringProfileData;
use crate::content::native_gameplay::CreatureProfileRecord;
use crate::creature_damage_spell::SpellSource;
use oteryn_gameplay_content::content::spell_data::Vocation;
use oteryn_gameplay_domain::domain::condition::{ConditionValues, DotElement};
use oteryn_gameplay_entities::CarrierError;
use oteryn_gameplay_foundation::foundation::condition::DamageSchedule;
use oteryn_gameplay_foundation::foundation::profile_schedule::ScheduleList;

// Difficulty-one windows from the Make Believe walkthrough. The report of
// short-lived crystals gives no numeric lifetime. Use the documented room
// portal cooldown for the provisional lifetime.
pub const CANNON_CHARGE_PER_CRYSTAL: u16 = FACTS.cannon_charge_per_crystal;
pub const FANATIC_COUNT: usize = FACTS.fanatic_count;

pub fn mimar_cannons() -> Result<ChargeCycle<2>, CarrierError> {
    ChargeCycle::new(FACTS.cannon_quotas, 0, FACTS.cannon_ms)
}

pub fn mimar_crystal(created_ms: u64) -> Result<Window, CarrierError> {
    Window::new(created_ms, FACTS.crystal_ms)
}

pub fn maior_plates() -> Result<ChargeCycle<2>, CarrierError> {
    ChargeCycle::new(FACTS.plate_quotas, FACTS.stations, FACTS.plate_ms)
}

/// The damage owner selects the top contributor before crediting a guardian.
pub fn credit_maior_guardian(
    plates: &mut ChargeCycle<2>,
    now_ms: u64,
    top_vocation: Vocation,
) -> Result<bool, CarrierError> {
    use Vocation::{
        Druid, ElderDruid, EliteKnight, ExaltedMonk, Knight, MasterSorcerer, Monk, Paladin,
        RoyalPaladin, Sorcerer,
    };
    let bucket = match top_vocation {
        Knight | EliteKnight | Monk | ExaltedMonk => 0,
        Sorcerer | MasterSorcerer | Druid | ElderDruid | Paladin | RoyalPaladin => 1,
        Vocation::None => return Ok(false),
    };
    plates.charge(now_ms, bucket, 1, None)
}

pub fn fanatic_formation() -> Simultaneous<FANATIC_COUNT> {
    Simultaneous::default()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Deserialize)]
pub enum Rival {
    Knight,
    Paladin,
    Sorcerer,
    Druid,
    Monk,
}

pub fn phosphorus_rivals() -> Result<OrderedCycle<Rival, 5>, CarrierError> {
    OrderedCycle::new(DATA.rivals, FACTS.rivals_ms)
}

pub fn phosphorus_disruptive_energy(created_ms: u64) -> Result<Window, CarrierError> {
    Window::new(created_ms, FACTS.disruptive_ms)
}

/// Contact damage scales with current HP and cannot overflow at large values.
pub fn phosphorus_rift_damage(current_hp: u64) -> u64 {
    let (quotient, remainder) = (current_hp / 5, current_hp % 5);
    quotient * 2 + remainder * 2 / 5
}

/// Crystal 201189f, spells_phosphorus_curse.lua:8-13. The Lua accumulator is
/// multiplied before flooring each emitted tick; flooring the accumulator changes the rule.
pub const PHOSPHORUS_CURSE_TICKS: CurseTicks = CurseTicks;

// Dispatch consumes the schedule by value.
#[derive(Clone, Copy)]
pub struct CurseTicks;
impl std::ops::Deref for CurseTicks {
    type Target = [u32; 21];
    fn deref(&self) -> &Self::Target {
        &DATA.ticks
    }
}
impl IntoIterator for CurseTicks {
    type Item = u32;
    type IntoIter = std::array::IntoIter<u32, 21>;
    fn into_iter(self) -> Self::IntoIter {
        DATA.ticks.into_iter()
    }
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Catalogue {
    #[serde(rename = "source")]
    _source: String,
    ticks: [u32; 21],
    rivals: [Rival; 5],
}

// Malformed embedded data is a build defect.
#[allow(clippy::expect_used)]
static DATA: std::sync::LazyLock<Catalogue> = std::sync::LazyLock::new(|| {
    serde_json::from_str(include_str!(
        "../../../../../content/encounters/bosses/summer-2026.json"
    ))
    .expect("invalid embedded summer-2026")
});

#[test]
fn embedded_rows_preserve_source_invariants() {
    assert_eq!(DATA.rivals.len(), 5);
    assert!(
        DATA.rivals
            .iter()
            .enumerate()
            .all(|(i, row)| !DATA.rivals[..i].iter().any(|other| other == row))
    );
    assert!(DATA.ticks.windows(2).all(|w| w[0] < w[1]));
}

/// Admit exactly the already-authored source body. Other Summer encounters retain the
/// typed missing closure and `W16_ADMISSION_AND_PHASE_SOURCE_MISSING` provenance marker.
pub fn is_phosphorus_curse(record: &CreatureProfileRecord, source: &SpellSource) -> bool {
    if record.profile.target.key != FACTS.caster
        || record.profile.target.revision != "definition-r1"
        || source.creature_key != record.profile.target.key
        || source.ability.key != FACTS.ability
        || source.ability.revision != "definition-r1"
        || source.entry_index != 1
        || source.list != ScheduleList::Attack
        || source.element.as_deref() != Some("death")
        || source.minimum != 0
        || source.maximum != 0
        || !source.needs_target
        || source.needs_direction
        || source.range != 0
        || source.area.is_some()
        || source.chain.is_some()
        || source.windup.is_some()
        || !source.variants.is_empty()
        || !source.appearances.is_empty()
        || source.appearance_cast
        || source.dispel_invisible
        || source.source_none_correction
        || !record
            .source_qualification
            .as_deref()
            .is_some_and(|note| note.contains("201189f871d23597b82caf88fd611454a2ddefb8"))
    {
        return false;
    }
    let Some(ProjectV2AuthoringProfileData::Behavior(behavior)) =
        record.behavior.as_ref().map(|profile| &profile.data)
    else {
        return false;
    };
    // Crystal phosphorus_final.lua:84: native AI scheduling, not a second timer.
    if !behavior.attacks.get(1).is_some_and(|entry| {
        entry.ability == source.ability
            && entry.interval_ms == FACTS.curse_interval_ms
            && entry.chance_ppm == FACTS.curse_chance_ppm
            && entry
                .magnitude
                .as_ref()
                .is_some_and(|value| value.minimum == 0 && value.maximum == 0)
    }) {
        return false;
    }
    let [condition] = source.conditions.as_slice() else {
        return false;
    };
    if condition.key() != FACTS.condition
        || condition.revision() != 1
        || condition.values()
            != (ConditionValues::DamageSchedule {
                element: DotElement::Cursed,
            })
    {
        return false;
    }
    let Some(DamageSchedule::Fixed {
        delayed: true,
        segments,
    }) = condition.source_damage_schedule()
    else {
        return false;
    };
    segments.len() == PHOSPHORUS_CURSE_TICKS.len()
        && segments
            .iter()
            .zip(PHOSPHORUS_CURSE_TICKS)
            .all(|(segment, damage)| {
                segment.count == 1
                    && segment.interval_ms == FACTS.curse_tick_ms
                    && segment.amount == damage
            })
}
