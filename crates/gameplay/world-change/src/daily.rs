//! W05b: the daily world changes the server save rolls for the next day.
//!
//! Donor: zimbadev/crystalserver@201189f871d23597b82caf88fd611454a2ddefb8, whose world changes
//! are `onStartup` global events that run once per daily server save. Each rule below cites the
//! donor script; [`DailyWorldChanges::npcs`] lists the effects this repository applies to the
//! live map. Thawing is applied through the Channel callback item layer. The chance draws come
//! from the existing reset/event owner, keyed on the committed World/reset epoch. It stores
//! the selected day atomically with reset and loads it unchanged on restart.
//!
//! Not applied (no live-map owner yet; the roll is still taken so the day is fixed):
//! - Flower Month dryad waves (`raids/world_changes/flower_month.lua:28-55`).
//!
//! SP02 projects fungus and trader tiles before map boot and adds Grimvale activation sources.

use crate::variants::NomadCamp;

/// The donor `math.random(100) <= percent`, from one uniform 64-bit draw.
fn percent_roll(draw: u64, percent: u64) -> bool {
    (u128::from(draw) * 100) >> 64 < u128::from(percent)
}

/// One of `count` choices, from one uniform 64-bit draw (the donor `math.random(count)`).
fn choice(draw: u64, count: u64) -> u64 {
    u64::try_from((u128::from(draw) * u128::from(count)) >> 64).unwrap_or(0)
}

/// `thawing.lua:2`: 10%.
const THAWING_PERCENT: u8 = 10;
/// `their_masters_voice.lua:4`: 20%.
const THEIR_MASTERS_VOICE_PERCENT: u8 = 20;
/// `oriental_trader.lua:3`: 33%.
const ORIENTAL_TRADER_PERCENT: u8 = 33;
/// `grimvale_respawn_event.lua:3`: the 13th of each month.
const GRIMVALE_DAY: u8 = 13;
/// `raids/world_changes/flower_month.lua:63`: June.
const FLOWER_MONTH: crate::owner::SeasonalWindow = crate::owner::SeasonalWindow {
    start: (6, 1),
    end: (7, 1),
};
/// `raids/world_changes/flower_month.lua:3,64`.
const ROSEMARIE: (&str, (u16, u16, i8)) = ("oteryn:npc.rosemarie", (32_534, 32_827, 7));
/// `thawing.lua:1`: the ice flower Item placed by Thawing.
pub const ICE_FLOWER: u16 = 13_842;
/// `thawing.lua:4-19`, in donor order, then the fifteenth flower the donor omits:
/// TibiaWiki Thawing Mini World Change (rev 890265) lists 15 Ice Flowers, the last
/// "south of the immovable Mammoth" (Mapper 125.152|121.55). `(x, y, z)`.
pub const THAWING_ICE_FLOWERS: [(u16, u16, i8); 15] = [
    (32_255, 31_079, 5),
    (32_255, 31_066, 5),
    (32_204, 31_054, 5),
    (32_192, 31_048, 5),
    (32_163, 31_030, 5),
    (32_145, 31_036, 5),
    (32_136, 31_049, 5),
    (32_122, 31_060, 5),
    (32_112, 31_071, 5),
    (32_120, 31_082, 5),
    (32_149, 31_061, 5),
    (32_155, 31_085, 5),
    (32_183, 31_091, 5),
    (32_217, 31_091, 5),
    (32_152, 31_031, 5),
];

/// Where Yasir would arrive (`oriental_trader.lua:4-24`, picked at :44).
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum OrientalTraderTown {
    Ankrahmun,
    Carlin,
    LibertyBay,
}

impl OrientalTraderTown {
    pub fn layer(self) -> &'static str {
        match self {
            Self::Ankrahmun => "oriental_trader/ankrahmun",
            Self::Carlin => "oriental_trader/carlin",
            Self::LibertyBay => "oriental_trader/libertybay",
        }
    }

    /// `oriental_trader.lua:13,17,21`: Yasir's deck position, in source coordinates.
    pub fn yasir_position(self) -> (u16, u16, i8) {
        match self {
            Self::Ankrahmun => (33102, 32884, 6),
            Self::Carlin => (32400, 31815, 6),
            Self::LibertyBay => (32314, 32895, 6),
        }
    }
}

/// The draws a day takes, in this order, each its own purpose.
pub const DRAW_PURPOSES: [&str; 16] = [
    "thawing",
    "their-masters-voice",
    "oriental-trader",
    "oriental-trader-town",
    "stampede",
    "fire-from-the-earth",
    "fury-gates-active",
    "fury-gates-town",
    "nightmare-isles",
    "river-runs-deep",
    "nomads-active",
    "nomads-camp",
    "spirit-grounds-gate",
    "spirit-grounds-population",
    "noodles",
    "noodles-location",
];

// Crystal `fury_gates.lua:5-16` and `nightmare_isles.lua:5-9` source order.
pub(crate) const FURY_LAYERS: [&str; 10] = [
    "fury_gates/abdendriel",
    "fury_gates/ankrahmun",
    "fury_gates/carlin",
    "fury_gates/darashia",
    "fury_gates/edron",
    "fury_gates/kazordoon",
    "fury_gates/libertybay",
    "fury_gates/porthope",
    "fury_gates/thais",
    "fury_gates/venore",
];
pub(crate) const NIGHTMARE_LAYERS: [&str; 3] = [
    "nightmare_isle/ankrahmun-north",
    "nightmare_isle/darashia-north",
    "nightmare_isle/darashia-west",
];

// Persist only admitted layer identities; deserialization must not borrow JSON storage.
fn default_fury_exit() -> &'static str {
    FURY_LAYERS[0]
}
fn default_nightmare() -> &'static str {
    NIGHTMARE_LAYERS[0]
}
fn admitted_layer<E: serde::de::Error>(value: &str) -> Result<&'static str, E> {
    FURY_LAYERS
        .into_iter()
        .chain(NIGHTMARE_LAYERS)
        .find(|layer| *layer == value)
        .ok_or_else(|| E::custom("unknown daily world-change layer"))
}
fn deserialize_layer<'de, D: serde::Deserializer<'de>>(de: D) -> Result<&'static str, D::Error> {
    let value = <String as serde::Deserialize>::deserialize(de)?;
    admitted_layer(&value)
}
fn deserialize_fury_gate<'de, D: serde::Deserializer<'de>>(
    de: D,
) -> Result<Option<&'static str>, D::Error> {
    let value = <Option<String> as serde::Deserialize>::deserialize(de)?;
    value.map(|v| admitted_layer(&v)).transpose()
}

/// Authored daily candidate probabilities. Native effect identities and variant
/// bindings remain closed to the existing admitted daily map implementation.
#[derive(Debug, Clone, Copy)]
pub struct DailyCandidates {
    pub thawing_percent: u8,
    pub voice_percent: u8,
    pub trader_percent: u8,
    pub stampede_permille: u16,
    pub noodles_permille: u16,
    pub fire_earth_permille: u16,
    pub river_permille: u16,
    pub nomads_permille: u16,
    pub down_the_drain_permille: u16,
}

/// An admitted static layer identity, reconstructed from its owned persisted name.
pub type DailyLayer = &'static str;

/// The world changes of one day.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DailyWorldChanges {
    pub reset_epoch: u64,
    /// Two bits per admitted encounter. Zero preserves snapshots predating this binding.
    #[serde(default, skip_serializing_if = "crate::owner::encounters::empty")]
    pub encounters: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub nomads: Option<NomadCamp>,
    #[serde(default, deserialize_with = "deserialize_fury_gate")]
    pub fury_gates: Option<DailyLayer>,
    #[serde(default = "default_fury_exit", deserialize_with = "deserialize_layer")]
    pub fury_exit: DailyLayer,
    #[serde(default = "default_nightmare", deserialize_with = "deserialize_layer")]
    pub nightmare_isles: DailyLayer,
    /// Projected from the occurrence catalogue in the same reset snapshot.
    #[serde(skip)]
    pub lumberjack: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub spirit_grounds: Option<crate::rotating_passage::Selection>,
    pub thawing: bool,
    pub their_masters_voice: bool,
    pub oriental_trader: Option<OrientalTraderTown>,
    /// Wereboars and werebadgers instead of bandits, badgers and butterflies.
    pub grimvale_full_moon: bool,
    pub flower_month: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub seasonal_hatch_date: Option<(u8, u8)>,
    /// W15: 62/498 observed days, accepted as 125 per thousand per reset.
    /// Old immutable decisions stay inactive until their next server save.
    #[serde(default)]
    pub stampede: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub noodles_anchor: Option<u8>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub dog_lady: bool,
    #[serde(skip)]
    pub noodles_state: Option<crate::escort::EscortState>,
    #[serde(default)]
    pub lake_state: crate::contribution::LakeState,
    #[serde(default)]
    pub fire_from_the_earth: bool,
    #[serde(default)]
    pub world_counters: bool,
    /// Committed reset selection. Zero is the legacy inactive decision.
    #[serde(default, skip_serializing_if = "thornfire_inactive")]
    pub thornfire_stage: u8,
    /// Admitted by a server save. Legacy immutable decisions omit this field.
    #[serde(default, skip_serializing_if = "is_false")]
    pub poacher_caves: bool,
    /// New reset decisions seal the Roshamuul counter policy in their binding document.
    #[serde(default, skip_serializing_if = "is_false")]
    pub roshamuul: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub river_flowing: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub swamp_fever: Option<crate::owner::ContributionPhase>,
    /// Absent on days committed before the variant was introduced.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub down_the_drain: Option<bool>,
    /// Current counter projection, loaded through the owner; not an immutable daily draw.
    #[serde(skip)]
    pub counter_stages: [u8; crate::counter::COUNTER_COUNT],
    #[serde(skip)]
    pub counter_generations: [u64; crate::counter::COUNTER_COUNT],
    /// Live personal-quest occurrence IDs for qualified counter lifecycles; zero is unbound.
    /// This projection never changes the immutable daily draw.
    #[serde(skip)]
    pub counter_quest_occurrences: [u64; crate::counter::COUNTER_COUNT],
    #[serde(skip)]
    pub counter_progress: [[u64; 3]; crate::counter::COUNTER_COUNT],
    #[serde(skip)]
    pub shared_used_sources_mask: u8,
    #[serde(skip)]
    pub lightbearer_active: bool,
    #[serde(skip)]
    pub lightbearer_reward_until_ms: i64,
}

fn is_false(value: &bool) -> bool {
    !value
}

const fn thornfire_inactive(stage: &u8) -> bool {
    *stage == 0
}

impl DailyWorldChanges {
    pub fn counter_enabled(&self, kind: crate::counter::CounterKind) -> bool {
        self.world_counters && self.counter_policy_selected(kind)
    }

    pub(crate) fn counter_policy_selected(&self, kind: crate::counter::CounterKind) -> bool {
        use crate::counter::CounterKind;
        match kind {
            CounterKind::PoacherCaves => self.poacher_caves,
            CounterKind::Roshamuul => self.roshamuul,
            CounterKind::Thornfire => self.thornfire_stage != 0,
            _ => true,
        }
    }

    /// Rolls the day after the reset `reset_epoch`, on the UTC calendar `month` and `day`.
    /// `draw(purpose)` returns the uniform 64-bit draw of that purpose for this epoch.
    pub fn roll(reset_epoch: u64, month: u8, day: u8, draw: impl FnMut(&str) -> u64) -> Self {
        Self::select(
            reset_epoch,
            month,
            day,
            DailyCandidates {
                thawing_percent: THAWING_PERCENT,
                voice_percent: THEIR_MASTERS_VOICE_PERCENT,
                trader_percent: ORIENTAL_TRADER_PERCENT,
                stampede_permille: 125,
                noodles_permille: crate::escort::NOODLES_PERMILLE,
                fire_earth_permille: 199,
                river_permille: 269,
                nomads_permille: 799,
                down_the_drain_permille: 307,
            },
            draw,
        )
    }

    pub fn select(
        reset_epoch: u64,
        month: u8,
        day: u8,
        candidates: DailyCandidates,
        mut draw: impl FnMut(&str) -> u64,
    ) -> Self {
        let [
            thawing,
            voice,
            trader,
            town,
            stampede,
            fire,
            fury,
            fury_town,
            nightmare,
            river,
            nomads_active,
            nomads_camp,
            spirit_gate,
            spirit_population,
            noodles,
            noodles_location,
        ] = DRAW_PURPOSES;
        let thawing = percent_roll(draw(thawing), u64::from(candidates.thawing_percent));
        let their_masters_voice = percent_roll(draw(voice), u64::from(candidates.voice_percent));
        let oriental_trader = percent_roll(draw(trader), u64::from(candidates.trader_percent))
            .then(|| match choice(draw(town), 3) {
                0 => OrientalTraderTown::Ankrahmun,
                1 => OrientalTraderTown::Carlin,
                _ => OrientalTraderTown::LibertyBay,
            });
        let stampede =
            (u128::from(draw(stampede)) * 1000) >> 64 < u128::from(candidates.stampede_permille);
        let fire_from_the_earth =
            (u128::from(draw(fire)) * 1000) >> 64 < u128::from(candidates.fire_earth_permille);
        // EVENTS-WORLD-1 W10/W15 intentionally replaces donor unconditional availability.
        let fury_active = (u128::from(draw(fury)) * 1000) >> 64 < 343;
        let fury_exit = FURY_LAYERS[choice(draw(fury_town), 10) as usize];
        let fury_gates = fury_active.then_some(fury_exit);
        let nightmare_isles = NIGHTMARE_LAYERS[choice(draw(nightmare), 3) as usize];
        let river_flowing = choice(draw(river), 1000) < u64::from(candidates.river_permille);
        let nomads = (reset_epoch != 0
            && (u128::from(draw(nomads_active)) * 1000) >> 64
                < u128::from(candidates.nomads_permille))
        .then(|| NomadCamp::ALL[choice(draw(nomads_camp), NomadCamp::ALL.len() as u64) as usize]);
        let spirit_grounds = (reset_epoch != 0)
            .then(|| crate::rotating_passage::passage(crate::rotating_passage::SPIRIT_GROUNDS))
            .flatten()
            .and_then(|recipe| recipe.select(draw(spirit_gate), draw(spirit_population)));
        let down_the_drain = (u128::from(draw("down-the-drain")) * 1000) >> 64
            < u128::from(candidates.down_the_drain_permille);
        Self {
            encounters: crate::owner::encounters::select(reset_epoch, &mut draw),
            river_flowing: (reset_epoch != 0).then_some(river_flowing),
            nomads,
            spirit_grounds,
            down_the_drain: Some(down_the_drain),
            stampede,
            noodles_anchor: crate::escort::pick_anchor(
                draw(noodles),
                draw(noodles_location),
                candidates.noodles_permille,
            ),
            dog_lady: false,
            noodles_state: None,
            fire_from_the_earth,
            world_counters: true,
            lumberjack: false,
            lake_state: Default::default(),
            thornfire_stage: 0,
            swamp_fever: None,
            poacher_caves: true,
            roshamuul: reset_epoch != 0,
            counter_stages: [
                1,
                3,
                u8::from(fire_from_the_earth),
                1,
                1,
                1,
                1,
                1,
                0,
                1,
                0,
                1,
            ],
            counter_generations: [1; crate::counter::COUNTER_COUNT],
            counter_quest_occurrences: [0; crate::counter::COUNTER_COUNT],
            counter_progress: [[0; 3]; crate::counter::COUNTER_COUNT],
            shared_used_sources_mask: 0,
            lightbearer_active: false,
            lightbearer_reward_until_ms: 0,
            reset_epoch,
            fury_gates,
            fury_exit,
            nightmare_isles,
            thawing,
            their_masters_voice,
            oriental_trader,
            grimvale_full_moon: day == GRIMVALE_DAY,
            flower_month: FLOWER_MONTH.contains(month, day),
            seasonal_hatch_date: crate::owner::timed_hatch::events()
                .iter()
                .any(|event| event.active((month, day)))
                .then_some((month, day)),
        }
    }

    /// Unbound legacy saves omit the new cohort until their first committed reset.
    pub fn counter_cycles(&self) -> impl Iterator<Item = (&'static str, u64)> + '_ {
        use crate::counter::CounterKind;
        CounterKind::ALL
            .into_iter()
            .filter(|kind| self.counter_policy_selected(*kind))
            .map(|kind| (kind.key(), self.counter_generations[kind.index()]))
    }

    /// Compiled entrance layers selected for this epoch, never paths loaded by the runtime.
    pub fn layers(&self) -> Vec<&'static str> {
        self.fury_gates
            .into_iter()
            .chain([self.nightmare_isles])
            .chain(
                crate::owner::encounters::definitions()
                    .iter()
                    .filter_map(|encounter| encounter.layer(self.encounters)),
            )
            .chain(self.river_flowing.map(crate::fishing::river_layer))
            .chain(
                self.spirit_grounds_binding()
                    .map(|(_, gate, _)| gate.layer.as_str()),
            )
            .chain(self.down_the_drain.map(|active| {
                if active {
                    super::bindings::DRAINED_LAYER
                } else {
                    super::bindings::FLOODED_LAYER
                }
            }))
            .collect()
    }

    /// Historic decisions have no river field. Project the dry geometry at
    /// boot while preserving the native binding bytes recorded for those saves.
    pub fn map_layers(&self) -> Vec<&'static str> {
        let mut layers = self.layers();
        if self.reset_epoch != 0 && self.river_flowing.is_none() {
            layers.push(crate::fishing::river_layer(false));
        }
        layers
    }

    pub fn spirit_grounds_binding(
        &self,
    ) -> Option<(
        &'static crate::rotating_passage::Passage,
        &'static crate::rotating_passage::Gate,
        &'static str,
    )> {
        let passage = crate::rotating_passage::passage(crate::rotating_passage::SPIRIT_GROUNDS)?;
        let (gate, creature) = passage.resolve(self.spirit_grounds?)?;
        Some((passage, gate, creature))
    }

    /// Return choice stays available when the entrance is inactive (W10's343permille).
    pub fn exit_layers(&self) -> [&'static str; 1] {
        [self.fury_exit]
    }

    /// The NPCs this day adds to the live map: `(key, (x, y, z))`.
    pub fn npcs(&self) -> impl Iterator<Item = (&'static str, (u16, u16, i8))> {
        (self.reset_epoch != 0
            && self.flower_month
            && !crate::owner::timed_hatch::events().iter().any(|event| {
                event.hatch.npc == ROSEMARIE.0
                    && self
                        .seasonal_hatch_date
                        .is_some_and(|date| event.active(date))
            }))
        .then_some(ROSEMARIE)
        .into_iter()
        .chain(
            crate::owner::timed_hatch::events()
                .iter()
                .filter_map(|event| {
                    (self.reset_epoch != 0
                        && self
                            .seasonal_hatch_date
                            .is_some_and(|date| event.active(date)))
                    .then_some((event.hatch.npc.as_str(), event.hatch.npc_at))
                }),
        )
    }

    pub fn seasonal_items(&self) -> impl Iterator<Item = (u16, (u16, u16, i8), bool)> {
        crate::owner::timed_hatch::events()
            .iter()
            .flat_map(|event| {
                let active = self.reset_epoch != 0
                    && self
                        .seasonal_hatch_date
                        .is_some_and(|date| event.active(date));
                event
                    .hatch
                    .nests
                    .iter()
                    .map(move |nest| (event.hatch.appearance, nest.position, active))
            })
    }

    /// The Items this day adds to the live map: `(appearance, (x, y, z))`.
    pub fn items(&self) -> impl Iterator<Item = (u16, (u16, u16, i8))> {
        self.thawing
            .then_some(THAWING_ICE_FLOWERS)
            .into_iter()
            .flatten()
            .map(|position| (ICE_FLOWER, position))
    }
}

/// Canonical occurrence draws shared by durable decisions and physical projections.
pub fn roll_calendar(world: &[u8; 16], reset_epoch: u64, month: u8, day: u8) -> DailyWorldChanges {
    let (root, occurrence) = decision_context(world, reset_epoch);
    DailyWorldChanges::roll(reset_epoch, month, day, |purpose| {
        draw(&root, occurrence, purpose)
    })
}

/// A purpose-specific world draw shared by all channels until the next reset.
pub fn draw_for_epoch(world: &[u8; 16], epoch: u64, purpose: &str) -> u64 {
    let (root, occurrence) = decision_context(world, epoch);
    draw(&root, occurrence, purpose)
}

fn decision_context(
    world: &[u8; 16],
    epoch: u64,
) -> (
    oteryn_simulation_determinism::GameplayDecisionRoot,
    [u8; 16],
) {
    use sha2::{Digest, Sha256};
    let mut hash = Sha256::new();
    hash.update(b"oteryn.world_change.daily.v1\0");
    hash.update(world);
    let root =
        oteryn_simulation_determinism::GameplayDecisionRoot::from_bytes(hash.finalize().into());
    let mut occurrence = [0; 16];
    occurrence[8..].copy_from_slice(&epoch.to_be_bytes());
    (root, occurrence)
}

fn draw(
    root: &oteryn_simulation_determinism::GameplayDecisionRoot,
    occurrence: [u8; 16],
    purpose: &str,
) -> u64 {
    oteryn_simulation_determinism::deterministic_decision_u64(
        root,
        oteryn_simulation_determinism::DecisionOccurrenceId::from_bytes(occurrence),
        purpose,
        0,
    )
    .unwrap_or(u64::MAX)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The smallest draw at or above `numerator / denominator` of the 64-bit range.
    fn at(numerator: u128, denominator: u128) -> u64 {
        u64::try_from(((u128::from(u64::MAX) + 1) * numerator).div_ceil(denominator))
            .unwrap_or(u64::MAX)
    }

    #[test]
    fn w05b_chances_follow_the_donor_percentages() {
        assert!(percent_roll(at(9, 100), 10) && percent_roll(at(10, 100) - 1, 10));
        assert!(!percent_roll(at(10, 100), 10));
        assert!(percent_roll(at(19, 100), 20) && !percent_roll(at(20, 100), 20));
        assert!(percent_roll(at(32, 100), 33) && !percent_roll(at(33, 100), 33));
        assert_eq!(
            [at(0, 3), at(1, 3), at(2, 3), u64::MAX].map(|draw| choice(draw, 3)),
            [0, 1, 2, 2]
        );
    }

    #[test]
    fn merged_daily_layers_survive_owned_json_reload() -> Result<(), serde_json::Error> {
        let day = DailyWorldChanges::roll(9, 6, 13, |_| 0);
        let stored = serde_json::to_value(day)?;
        let loaded: DailyWorldChanges = serde_json::from_value(stored.clone())?;
        assert_eq!(loaded.layers(), day.layers());
        assert_eq!(loaded.exit_layers(), day.exit_layers());
        assert_eq!(loaded.stampede, day.stampede);
        let mut invalid = stored;
        invalid["fury_exit"] = serde_json::json!("unadmitted/layer");
        assert!(serde_json::from_value::<DailyWorldChanges>(invalid).is_err());
        Ok(())
    }

    #[test]
    fn w05b_the_day_takes_each_roll_from_its_own_draw() {
        let draws: [(&str, u64); DRAW_PURPOSES.len()] = [
            ("thawing", 0),
            ("their-masters-voice", 0),
            ("oriental-trader", 0),
            ("oriental-trader-town", at(2, 3)),
            ("stampede", 0),
            ("fire-from-the-earth", u64::MAX),
            ("fury-gates-active", 0),
            ("fury-gates-town", 0),
            ("nightmare-isles", 0),
            ("river-runs-deep", u64::MAX),
            ("nomads-active", u64::MAX),
            ("nomads-camp", 0),
            ("spirit-grounds-gate", u64::MAX),
            ("spirit-grounds-population", u64::MAX),
            ("noodles", 0),
            ("noodles-location", 0),
        ];
        assert_eq!(draws.map(|(purpose, _)| purpose), DRAW_PURPOSES);
        let roll = |month, day| {
            DailyWorldChanges::roll(9, month, day, |purpose| {
                draws
                    .iter()
                    .find(|(name, _)| *name == purpose)
                    .map_or(u64::MAX, |(_, draw)| *draw)
            })
        };
        let all = roll(6, 13);
        assert_eq!(
            all,
            DailyWorldChanges {
                reset_epoch: 9,
                encounters: crate::owner::encounters::select(9, |_| u64::MAX),
                nomads: None,
                fury_gates: Some("fury_gates/abdendriel"),
                fury_exit: "fury_gates/abdendriel",
                nightmare_isles: "nightmare_isle/ankrahmun-north",
                spirit_grounds: crate::rotating_passage::passage(
                    crate::rotating_passage::SPIRIT_GROUNDS
                )
                .and_then(|recipe| recipe.select(u64::MAX, u64::MAX)),
                thawing: true,
                their_masters_voice: true,
                oriental_trader: Some(OrientalTraderTown::LibertyBay),
                grimvale_full_moon: true,
                flower_month: true,
                seasonal_hatch_date: None,
                stampede: true,
                noodles_anchor: Some(0),
                dog_lady: false,
                noodles_state: None,
                fire_from_the_earth: false,
                river_flowing: Some(false),
                down_the_drain: Some(false),
                world_counters: true,
                lumberjack: false,
                lake_state: Default::default(),
                thornfire_stage: 0,
                swamp_fever: None,
                poacher_caves: true,
                roshamuul: true,
                counter_stages: [1, 3, 0, 1, 1, 1, 1, 1, 0, 1, 0, 1],
                counter_generations: [1; crate::counter::COUNTER_COUNT],
                counter_quest_occurrences: [0; crate::counter::COUNTER_COUNT],
                counter_progress: [[0; 3]; crate::counter::COUNTER_COUNT],
                shared_used_sources_mask: 0,
                lightbearer_active: false,
                lightbearer_reward_until_ms: 0,
            }
        );
        let none = DailyWorldChanges::roll(9, 5, 12, |_| u64::MAX);
        assert_eq!(none.fury_gates, None);
        assert_eq!(none.exit_layers(), ["fury_gates/venore"]);
        assert_eq!(
            (
                none.thawing,
                none.their_masters_voice,
                none.oriental_trader,
                none.grimvale_full_moon,
                none.flower_month
            ),
            (false, false, None, false, false)
        );
        // The same epoch and draws roll the same day again.
        assert_eq!(roll(6, 13), all);
    }

    #[test]
    fn w05b_rosemarie_stands_only_in_june() {
        let day = |month| DailyWorldChanges::roll(1, month, 1, |_| u64::MAX);
        assert_eq!(
            day(6).npcs().collect::<Vec<_>>(),
            [("oteryn:npc.rosemarie", (32_534, 32_827, 7))]
        );
        for month in [5, 7] {
            assert_eq!(day(month).npcs().count(), 0);
        }
    }

    #[test]
    fn w05b_thawing_places_fifteen_ice_flowers_only_on_a_thawing_day() {
        let day = |draws: [u64; 4]| {
            let mut draws = draws.into_iter();
            DailyWorldChanges::roll(1, 1, 1, |_| draws.next().unwrap_or(u64::MAX))
        };
        let items = day([0, u64::MAX, u64::MAX, u64::MAX])
            .items()
            .collect::<Vec<_>>();
        assert_eq!(items.len(), 15);
        assert!(
            items
                .iter()
                .all(|(appearance, (_, _, z))| { *appearance == ICE_FLOWER && *z == 5 })
        );
        assert_eq!(items.first(), Some(&(ICE_FLOWER, (32_255, 31_079, 5))));
        assert_eq!(items.last(), Some(&(ICE_FLOWER, (32_152, 31_031, 5))));
        let positions = items
            .iter()
            .map(|(_, position)| position)
            .collect::<std::collections::BTreeSet<_>>();
        assert_eq!(positions.len(), 15);
        assert_eq!(day([u64::MAX; 4]).items().count(), 0);
    }
}
