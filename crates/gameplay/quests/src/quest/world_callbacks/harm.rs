//! Life and mana a quest object gives or takes, and the drawn outcome of one source.
use super::{ActorKind, Callback, Trigger};
use serde::{Deserialize, Serialize};

const MAX_DAMAGE: u32 = 100_000;
const MAX_BAND: u8 = 100;

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum HarmElement {
    Physical,
    Fire,
    Earth,
    Energy,
    Ice,
    Holy,
    Death,
}

/// One hit, drawn between both bounds. The victim's resistances still apply.
#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Harm {
    pub element: HarmElement,
    pub minimum: u32,
    pub maximum: u32,
    /// The magic effect on the tile of the victim.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub effect: Option<u16>,
}

impl Harm {
    #[must_use]
    pub fn valid(&self) -> bool {
        self.minimum != 0
            && self.minimum <= self.maximum
            && self.maximum <= MAX_DAMAGE
            && self
                .effect
                .is_none_or(|effect| (1..=super::MAX_MAGIC_EFFECT).contains(&effect))
    }
}

/// A part of the life that the victim has at that moment, past every protection. It never kills.
#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct LifeShare {
    pub element: HarmElement,
    pub percent: u8,
    /// The magic effect on the tile of the victim.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub effect: Option<u16>,
}

impl LifeShare {
    #[must_use]
    pub fn valid(&self) -> bool {
        (1..=99).contains(&self.percent)
            && self
                .effect
                .is_none_or(|effect| (1..=super::MAX_MAGIC_EFFECT).contains(&effect))
    }

    /// Rounded down, so the last point of life stays.
    #[must_use]
    pub fn of(&self, life: u32) -> u32 {
        let part = u64::from(life) * u64::from(self.percent) / 100;
        u32::try_from(part).unwrap_or(life)
    }
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum PlayerVitals {
    /// Life and mana to their maximum.
    Refill(bool),
    Harm(Harm),
    HarmCurrent(LifeShare),
}

/// The part of one shared draw `1..=of` in which this row is the outcome.
#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct ChanceBand {
    pub from: u8,
    pub to: u8,
    pub of: u8,
}

impl ChanceBand {
    #[must_use]
    pub fn contains(&self, draw: u8) -> bool {
        (self.from..=self.to).contains(&draw)
    }

    const fn valid(&self) -> bool {
        self.from != 0
            && self.from <= self.to
            && self.to <= self.of
            && 1 < self.of
            && self.of <= MAX_BAND
    }
}

/// Rows of one source share a selector when one draw can never choose both.
pub(in crate::quest) fn separate_bands(left: &Callback, right: &Callback) -> bool {
    left.trigger == Trigger::Use
        && right.trigger == Trigger::Use
        && left
            .effects
            .chance_band
            .zip(right.effects.chance_band)
            .is_some_and(|(a, b)| a.of == b.of && (a.to < b.from || b.to < a.from))
}

pub(super) fn valid(callback: &Callback) -> bool {
    let effects = &callback.effects;
    let player_use = callback.actor_kind == ActorKind::Player && callback.trigger == Trigger::Use;
    effects
        .chance_band
        .is_none_or(|band| player_use && band.valid() && effects.random_outcome.is_none())
        && effects.vitals.is_none_or(|vitals| {
            player_use
                && !callback.reversible
                && effects.encounter.is_none()
                && effects.party_transfer.is_none()
                && effects.scene.is_none()
                && match vitals {
                    PlayerVitals::Refill(refill) => refill,
                    PlayerVitals::Harm(harm) => harm.valid(),
                    PlayerVitals::HarmCurrent(share) => share.valid(),
                }
        })
}
