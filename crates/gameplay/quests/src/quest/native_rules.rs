//! Closed adapters for source-specific rules inside the fenced quest writer.
//!
//! A rule consumes exactly its declared locked tracks and returns their complete
//! next snapshot. It never obtains values from a session cache or writes state.

use super::{
    QuestEffect, QuestEffectKind, QuestRefusal, barbarian_mead, cults_of_tibia, ice_islands_seals,
    sea_serpent, shards_laboratory, unnatural_selection,
};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum NativeRule {
    BarbarianMead,
    CultsSymbol {
        symbol: u8,
    },
    LionTrial {
        trial: u8,
    },
    UnnaturalDance {
        tile: u8,
    },
    IceSealPaint {
        seal: u16,
    },
    SeaSerpentTelescope,
    SoulWarRemorse,
    SoulWarEnergy,
    MakeBelieveGong {
        interaction: super::make_believe::gong::Interaction,
    },
    CitadelCrystals {
        interaction: shards_laboratory::Interaction,
    },
}

impl NativeRule {
    pub const fn quest(self) -> &'static str {
        match self {
            Self::LionTrial { .. } => super::lions_rock::QUEST,
            Self::BarbarianMead => barbarian_mead::QUEST,
            Self::SeaSerpentTelescope => sea_serpent::QUEST,
            Self::CultsSymbol { .. } => cults_of_tibia::QUEST,
            Self::UnnaturalDance { .. } => unnatural_selection::QUEST,
            Self::IceSealPaint { .. } => ice_islands_seals::QUEST,
            Self::SoulWarRemorse | Self::SoulWarEnergy => super::soul_war::source_items::QUEST,
            Self::MakeBelieveGong { .. } => super::make_believe::QUEST,
            Self::CitadelCrystals { .. } => shards_laboratory::QUEST,
        }
    }

    pub fn tracks(self) -> Vec<&'static str> {
        match self {
            Self::BarbarianMead => barbarian_mead::NATIVE_TRACKS.to_vec(),
            Self::SeaSerpentTelescope => sea_serpent::TRACKS.to_vec(),
            Self::LionTrial { trial } => super::lions_rock::tracks(trial),
            Self::CultsSymbol { .. } => vec![
                cults_of_tibia::MISSION,
                cults_of_tibia::TEMP,
                cults_of_tibia::OBJECTS,
            ],
            Self::UnnaturalDance { .. } => unnatural_selection::TRACKS.to_vec(),
            Self::SoulWarRemorse => vec![super::soul_war::source_items::REMORSE],
            Self::SoulWarEnergy => super::soul_war::source_items::ENERGY_TRACKS.to_vec(),
            Self::IceSealPaint { .. } => ice_islands_seals::TRACKS.to_vec(),
            Self::MakeBelieveGong { .. } => super::make_believe::gong::TRACKS.to_vec(),
            Self::CitadelCrystals { .. } => shards_laboratory::TRACKS.to_vec(),
        }
    }

    /// Stable definition-hash encoding. Tags are append-only and never reused.
    pub fn encode(self, out: &mut Vec<u8>) {
        match self {
            Self::BarbarianMead => out.push(3),
            Self::LionTrial { trial } => out.extend_from_slice(&[4, trial]),
            Self::CultsSymbol { symbol } => out.extend_from_slice(&[1, symbol]),
            Self::UnnaturalDance { tile } => out.extend_from_slice(&[2, tile]),
            Self::IceSealPaint { seal } => {
                out.push(5);
                out.extend_from_slice(&seal.to_be_bytes());
            }
            Self::SeaSerpentTelescope => out.push(7),
            Self::SoulWarRemorse => out.push(6),
            Self::SoulWarEnergy => out.push(4),
            Self::CitadelCrystals { interaction } => {
                out.extend_from_slice(&6479_u16.to_be_bytes());
                out.push(interaction.action_code());
            }
            Self::MakeBelieveGong { interaction } => {
                out.extend_from_slice(&6479_u16.to_be_bytes());
                out.push(interaction.action_code());
            }
        }
    }

    fn valid_id(self) -> bool {
        match self {
            Self::BarbarianMead | Self::SeaSerpentTelescope => true,
            Self::LionTrial { trial } => {
                usize::from(trial) < super::mechanic_tables::get().lion_trials.len()
            }
            Self::CultsSymbol { symbol } => symbol < cults_of_tibia::SYMBOL_COUNT,
            Self::UnnaturalDance { tile } => {
                tile >= 1 && usize::from(tile) <= unnatural_selection::TILES.len()
            }
            Self::IceSealPaint { seal } => seal < ice_islands_seals::targets::TARGET_COUNT,
            Self::SoulWarRemorse | Self::SoulWarEnergy => true,
            Self::CitadelCrystals { .. } | Self::MakeBelieveGong { .. } => true,
        }
    }

    /// Only one closed rule may own all declared effects of this transition.
    pub fn valid_effects(self, quest: &str, effects: &[QuestEffect]) -> bool {
        self.valid_id()
            && quest == self.quest()
            && effects.len() == self.tracks().len()
            && effects
                .iter()
                .all(|effect| effect.effect == QuestEffectKind::Native(self))
            && self.tracks().iter().all(|track| {
                effects
                    .iter()
                    .filter(|effect| effect.track == **track)
                    .count()
                    == 1
            })
    }

    /// The writer requests entropy after receipt lookup from the locked source snapshot.
    pub fn roll_sides(self, values: &BTreeMap<String, i64>) -> Option<u8> {
        let value = |key: &str, initial| values.get(key).copied().unwrap_or(initial);
        match self {
            Self::BarbarianMead => barbarian_mead::needs_draw(
                value(barbarian_mead::TRACKS[0], -1),
                value(barbarian_mead::TRACKS[3], 0),
            )
            .then_some(5),
            Self::SeaSerpentTelescope => sea_serpent::roll_sides(
                value(sea_serpent::TRACKS[0], -1),
                value(sea_serpent::TRACKS[1], 0),
                value(sea_serpent::TRACKS[2], 0),
                value(sea_serpent::TRACKS[3], 0),
            ),
            _ => None,
        }
    }

    /// Evaluate once from a complete locked snapshot; missing and extra tracks
    /// are refused, including tracks of the same quest outside this rule.
    pub fn evaluate(
        self,
        values: &BTreeMap<String, i64>,
    ) -> Result<BTreeMap<String, i64>, QuestRefusal> {
        self.evaluate_with_roll(values, None)
    }

    pub fn evaluate_with_roll(
        self,
        values: &BTreeMap<String, i64>,
        roll: Option<u8>,
    ) -> Result<BTreeMap<String, i64>, QuestRefusal> {
        self.evaluate_at(values, 0, roll)
    }

    pub(super) fn evaluate_at(
        self,
        values: &BTreeMap<String, i64>,
        now: i64,
        roll: Option<u8>,
    ) -> Result<BTreeMap<String, i64>, QuestRefusal> {
        let tracks = self.tracks();
        if !self.valid_id() || values.len() != tracks.len() {
            return Err(QuestRefusal::NotSupported);
        }
        let read = |key: &str| values.get(key).copied().ok_or(QuestRefusal::NotSupported);
        let next = match self {
            Self::MakeBelieveGong { interaction } => interaction
                .apply(
                    [
                        read(tracks[0])?,
                        read(tracks[1])?,
                        read(tracks[2])?,
                        read(tracks[3])?,
                        read(tracks[4])?,
                    ],
                    now,
                )?
                .to_vec(),
            Self::CitadelCrystals { interaction } => interaction
                .apply(
                    [
                        read(shards_laboratory::STORY)?,
                        read(shards_laboratory::DAY)?,
                        read(shards_laboratory::INPUT)?,
                        read(shards_laboratory::ENTERED)?,
                    ],
                    now,
                )?
                .to_vec(),
            Self::LionTrial { .. } => {
                super::lions_rock::apply(read(tracks[0])?, read(tracks[1])?)?.to_vec()
            }
            Self::BarbarianMead => {
                let before = [
                    read(barbarian_mead::TRACKS[0])?,
                    read(barbarian_mead::TRACKS[1])?,
                    read(barbarian_mead::TRACKS[2])?,
                    read(barbarian_mead::TRACKS[3])?,
                ];
                let random = barbarian_mead::needs_draw(before[0], before[3]);
                let roll = if random {
                    roll.ok_or(QuestRefusal::NotSupported)?
                } else {
                    1
                };
                let mut after = barbarian_mead::apply(before, roll)?.to_vec();
                after.push(if random { i64::from(roll) } else { 0 });
                after
            }
            Self::SeaSerpentTelescope => sea_serpent::evaluate(
                [
                    read(tracks[0])?,
                    read(tracks[1])?,
                    read(tracks[2])?,
                    read(tracks[3])?,
                    read(tracks[4])?,
                    read(tracks[5])?,
                ],
                roll,
            )?
            .to_vec(),
            Self::CultsSymbol { symbol } => {
                let snapshot = cults_of_tibia::apply_symbol(
                    symbol,
                    cults_of_tibia::Snapshot {
                        mission: read(cults_of_tibia::MISSION)?,
                        temp: read(cults_of_tibia::TEMP)?,
                        objects: read(cults_of_tibia::OBJECTS)?,
                    },
                )?;
                vec![snapshot.mission, snapshot.temp, snapshot.objects]
            }
            Self::IceSealPaint { seal } => {
                let snapshot = ice_islands_seals::paint(
                    seal,
                    ice_islands_seals::Snapshot {
                        questline: read(ice_islands_seals::QUESTLINE)?,
                        targets: read(ice_islands_seals::TARGETS)?,
                        mission04: read(ice_islands_seals::MISSION04)?,
                    },
                )?;
                vec![snapshot.questline, snapshot.targets, snapshot.mission04]
            }
            Self::UnnaturalDance { tile } => {
                let snapshot = unnatural_selection::apply_dance(
                    tile,
                    unnatural_selection::Snapshot {
                        dance_status: read(unnatural_selection::DANCE_STATUS_TRACK)?,
                        mission03: read(unnatural_selection::MISSION03_TRACK)?,
                        questline: read(unnatural_selection::QUESTLINE_TRACK)?,
                    },
                )?;
                vec![
                    snapshot.dance_status,
                    snapshot.mission03,
                    snapshot.questline,
                ]
            }
            Self::SoulWarRemorse => {
                use super::soul_war::source_items::{Kind, REMORSE, SourceItemState};
                let before = u8::try_from(read(REMORSE)?).map_err(|_| QuestRefusal::OutOfRange)?;
                let plan = SourceItemState {
                    remorse: before,
                    ..Default::default()
                }
                .apply(Kind::Remorse, 0, true)
                .ok_or(QuestRefusal::OutOfRange)?;
                vec![i64::from(plan.after.remorse)]
            }
            Self::SoulWarEnergy => {
                use super::soul_war::source_items::{ENERGY_TRACKS, Kind, SourceItemState};
                let mut floors = 0;
                for (index, track) in ENERGY_TRACKS.iter().skip(1).enumerate() {
                    match read(track)? {
                        0 => {}
                        1 => floors |= 1 << index,
                        _ => return Err(QuestRefusal::OutOfRange),
                    }
                }
                let plan = SourceItemState {
                    energy: read(ENERGY_TRACKS[0])?,
                    floors,
                    ..Default::default()
                }
                .apply(Kind::Energy, 0, true)
                .ok_or(QuestRefusal::OutOfRange)?;
                vec![
                    plan.after.energy,
                    i64::from(plan.after.floors & 1 != 0),
                    i64::from(plan.after.floors & 2 != 0),
                    i64::from(plan.after.floors & 4 != 0),
                ]
            }
        };
        Ok(tracks
            .iter()
            .copied()
            .zip(next)
            .map(|(track, value)| (track.to_owned(), value))
            .collect())
    }
}

#[cfg(test)]
#[path = "native_rules_tests.rs"]
mod tests;
