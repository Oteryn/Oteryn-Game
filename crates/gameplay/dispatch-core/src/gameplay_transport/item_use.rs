//! What a consumable command retains until its receipt settles.
use crate::content::ReferencePotionRestore;
use crate::durability::item_transfer::CurrentCharacterItemFence;
use crate::durability::item_use::ItemUseRequest;
use crate::durability::item_use::fluid::ItemFluidRequest;
use crate::foundation::{ConditionDefinition, DamageSchedule};

/// What a known commit applies.
#[derive(Clone)]
pub enum Effect {
    Food {
        seconds: u16,
        speech: Option<&'static str>,
    },
    Potion {
        restores: Vec<ReferencePotionRestore>,
        percent: u64,
    },
}

#[derive(Debug, Clone)]
pub struct DrinkEffect {
    pub restore: Option<ReferencePotionRestore>,
    pub condition: Option<DrinkCondition>,
}

#[derive(Debug, Clone)]
pub enum DrinkCondition {
    Drunk,
    Poison { dawnport: bool },
}

pub struct RetainedConsumable {
    pub fence: CurrentCharacterItemFence,
    pub receipt: ConsumableReceipt,
}

pub enum ConsumableReceipt {
    Fluid(ItemFluidRequest, Option<DrinkEffect>),
    WealthDuplex(ItemUseRequest),
    KooldownAid,
    ItemUse(ItemUseRequest, Option<Effect>, bool),
    ConditionPotion,
    RottenEssence(
        crate::durability::character_progression::CurrentCharacterGameplayFence,
        crate::durability::quest_state::rotten_essence::RottenEssenceUse,
    ),
}

impl DrinkCondition {
    pub fn definition(&self, health: u32) -> Option<ConditionDefinition> {
        match self {
            Self::Drunk => ConditionDefinition::new(
                "crystal:fluid.drunk",
                1,
                crate::domain::condition::ConditionValues::TimedStatus {
                    kind: crate::domain::condition::StatusKind::Drunk,
                    duration_ms: 60_000,
                },
            ),
            // Crystal 201189f8 data-global/scripts/actions/other/fluids.lua:48-87.
            Self::Poison { dawnport } => {
                let maximum = if *dawnport {
                    health.checked_sub(10)?.min(120)
                } else {
                    120
                };
                if maximum == 0 {
                    return None;
                }
                let initial = if maximum < 15 { maximum.isqrt() } else { 5 };
                ConditionDefinition::new_damage_schedule(
                    "crystal:fluid.poison",
                    1,
                    crate::domain::condition::DotElement::Poison,
                    DamageSchedule::Decreasing {
                        minimum: 50.min(maximum),
                        maximum,
                        initial: Some(initial),
                        interval_ms: 4_000,
                        delayed: true,
                    },
                )
            }
        }
    }
}
