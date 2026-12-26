//! What a consumable command retains until its receipt settles.
use crate::content::native_gameplay::{ItemProfileRecord, NativeGameplayState};
use crate::content::{
    ReferenceBaseVocation, ReferenceItemField, ReferenceItemUseRequirements, ReferencePotionRestore,
};
use crate::durability::item_mint::TypedDefinitionRef;
use crate::durability::item_transfer::CurrentCharacterItemFence;
use crate::durability::item_use::ItemUseRequest;
use crate::durability::item_use::fluid::ItemFluidRequest;
use crate::foundation::{ConditionDefinition, DamageSchedule};
use crate::spell::Vocation;
use std::time::Duration;

/// How long a command that needs the stored items waits for the save of the actions before it.
/// It leaves the command time of its own window (`COMMAND_HOLDER_WINDOW`), and a save that is due
/// takes far less.
pub const SAVED_BEFORE_COMMAND: Duration = Duration::from_millis(600);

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

/// The content record of exactly `definition`, as `generation_item_facts` resolves it.
pub fn record<'n>(
    native: &'n NativeGameplayState,
    definition: &TypedDefinitionRef,
) -> Option<&'n ItemProfileRecord> {
    native
        .item_policy(&definition.production_key, &definition.revision_ref)
        .map(|policy| policy.record())
        .filter(|record| production_ref(record) == *definition)
}

pub fn production_ref(record: &ItemProfileRecord) -> TypedDefinitionRef {
    let production = &record.production_definition;
    TypedDefinitionRef {
        family: production.family.clone(),
        production_key: production.production_key.clone(),
        revision_ref: production.revision_ref.clone(),
    }
}

/// Whether a character of `vocation` can ever use this item. A level it has yet to reach does not
/// count, and an item without a stated vocation is for everyone.
pub fn usable_by_vocation(
    native: &NativeGameplayState,
    definition: &TypedDefinitionRef,
    vocation: Vocation,
) -> bool {
    let Some(record) = record(native, definition) else {
        return true;
    };
    match &record.semantics.use_requirements {
        ReferenceItemField::Known(ReferenceItemUseRequirements {
            vocations: ReferenceItemField::Known(vocations),
            ..
        }) => vocations.contains(&base_vocation(vocation)),
        _ => true,
    }
}

pub const fn base_vocation(vocation: Vocation) -> ReferenceBaseVocation {
    match vocation {
        Vocation::None => ReferenceBaseVocation::None,
        Vocation::Druid | Vocation::ElderDruid => ReferenceBaseVocation::Druid,
        Vocation::Sorcerer | Vocation::MasterSorcerer => ReferenceBaseVocation::Sorcerer,
        Vocation::Knight | Vocation::EliteKnight => ReferenceBaseVocation::Knight,
        Vocation::Paladin | Vocation::RoyalPaladin => ReferenceBaseVocation::Paladin,
        Vocation::Monk | Vocation::ExaltedMonk => ReferenceBaseVocation::Monk,
    }
}
