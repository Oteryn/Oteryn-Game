//! Potions, food and fluids answered from memory (channel memory save design 8.3, step 3).
//!
//! The use is planned from the copy of what the Character carries, checked against the live
//! actor, and put into the list of the Channel as one entry. The player sees the result at once;
//! the ordinary transaction with all its guards is written behind the game. No statement runs
//! while the player waits, except the one read that fills the copy after a login or after an
//! action that committed by itself.
//!
//! Only a use whose result is fully known here is answered. Every other use is left to its owner
//! and its transaction: condition potions, concoctions, scrolls, quest items, a poisonous drink,
//! a splash on the ground, and every potion in the Tibiadrome, which keeps the potion.

use crate::content::native_gameplay::ItemProfileRecord;
use crate::content::{ReferenceItemConsumption, ReferenceItemField};
use crate::durability::character_authority::SERVER_BUILD_ID;
use crate::durability::item_mint::TypedDefinitionRef;
use crate::durability::item_queue::{QueuedItem, QueuedItemWrite};
use crate::durability::item_transfer::{CurrentCharacterItemFence, InventoryItem};
use crate::durability::item_use::fluid::{ItemFluidChange, ItemFluidRequest};
use crate::durability::item_use::premium_scroll::is_premium_scroll;
use crate::durability::item_use::queued::{QueuedFluid, QueuedUse};
use crate::durability::item_use::{
    ItemUseFlaskPlan, ItemUseInventory, ItemUseKind, ItemUseRequest, promotion_scroll,
};
use crate::foundation::ExactActorRef;
use crate::gameplay_transport::host::{ItemsHost, ItemsOwner};
use crate::gameplay_transport::item_use::{
    crystal_food, drink_effect, original_consumable_wire, unix_ms,
};
use crate::interaction_chest_use::entry_chest;
use oteryn_gameplay_dispatch_core::gameplay_transport::connection::{
    EarnedNotice, UseCommand, UseOutcome,
};
use oteryn_gameplay_dispatch_core::gameplay_transport::item_use::from_memory::{
    Bonus, PLANS, SAVED_WITHIN,
};
use oteryn_gameplay_dispatch_core::gameplay_transport::item_use::{DrinkEffect, Effect};
use oteryn_gameplay_dispatch_core::gameplay_transport::item_view::ItemKey;
use oteryn_gameplay_dispatch_core::gameplay_transport::{COMMAND_HOLDER_WINDOW, flag_busy};
use oteryn_gameplay_items::concoctions::Concoction;
use oteryn_gameplay_items::food_words::food_words;
use oteryn_protocol_oteryn::world_object::{PotionUtterance, UseDisposition};
use std::num::NonZeroU32;
use std::sync::Arc;
use tokio::time::Instant;

/// How often a use looks again whether the player's last cast is saved.
const CAST_RECHECK: std::time::Duration = std::time::Duration::from_millis(20);

/// A USE of something carried, as the route resolved it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CarriedUse {
    /// The item that a handle names.
    Item(ItemKey),
    /// The first item of a kind.
    Definition(NonZeroU32),
    /// From one carried vessel into another.
    Pour(ItemKey, ItemKey),
    /// The handle names nothing any more. Only a repeated command is answered.
    Gone,
}

pub type Answer = (UseDisposition, Option<PotionUtterance>);

/// One look at a use.
pub enum Turn {
    Answered(Answer),
    /// This use needs its owner and its transaction.
    NotFromMemory,
    /// The carried items moved. Plan again.
    Again,
    /// A commit-first action has the Character.
    Frozen,
    /// The player's last cast is still being saved. Nothing was counted or changed.
    Casting,
}

pub const fn refused(disposition: UseDisposition) -> Turn {
    Turn::Answered((disposition, None))
}

/// What a planned use does when it is in the list.
pub enum Outcome {
    Use {
        kind: ItemUseKind,
        effect: Effect,
        vintage: bool,
        supply: Option<TypedDefinitionRef>,
    },
    Drink(TypedDefinitionRef, DrinkEffect),
    Pour,
}

pub struct Planned {
    pub id: [u8; 16],
    pub touches: Vec<[u8; 16]>,
    /// The item is worn, so its use moves the equipment as well.
    pub worn: bool,
    pub write: Arc<dyn QueuedItemWrite>,
    pub after: ItemUseInventory,
    pub outcome: Outcome,
}

/// The kinds that this module may answer.
pub enum Class<'a> {
    Food(Effect),
    Potion(&'a crate::content::ReferenceItemPotion),
    Fluid(u8),
}

/// `None` leaves the item to its own owner. As `use_backpack_consumable_impl`, which goes
/// directly to the item writer for the same kinds.
pub fn class_of<'a>(
    record: &'a ItemProfileRecord,
    definition: &TypedDefinitionRef,
    fluid: Option<u8>,
) -> Option<Class<'a>> {
    let key = definition.production_key.as_str();
    if crate::durability::item_use::gourmet::is_gourmet_key(key)
        || Concoction::from_production_key(key).is_some()
        || promotion_scroll::points(&definition.family, key).is_some()
        || is_premium_scroll(&definition.family, key)
        || oteryn_gameplay_progression::condition_potions::PotionCondition::from_key(key).is_some()
    {
        return None;
    }
    match &record.semantics.consumption {
        ReferenceItemField::Known(ReferenceItemConsumption::Food(food))
            if food.regeneration_seconds > 0 =>
        {
            let effect = crystal_food(definition).unwrap_or(Effect::Food {
                seconds: food.regeneration_seconds,
                speech: food_words(key),
            });
            Some(Class::Food(effect))
        }
        ReferenceItemField::Known(ReferenceItemConsumption::Potion(potion)) => {
            Some(Class::Potion(potion))
        }
        _ => match (&record.semantics.fluid, fluid) {
            // The poison of a drink asks for the home town.
            (ReferenceItemField::Known(_), Some(6)) => None,
            (ReferenceItemField::Known(_), fluid) if crystal_food(definition).is_none() => {
                Some(Class::Fluid(fluid.unwrap_or(0)))
            }
            _ => None,
        },
    }
}

impl<H: ItemsHost> ItemsOwner<'_, '_, '_, '_, H> {
    /// One USE of a carried item, answered from memory. `None` leaves it to the owners that read
    /// and write the database; nothing has happened then.
    pub async fn use_carried_from_memory(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        source: CarriedUse,
    ) -> Option<UseOutcome> {
        let session = command.game_session_id;
        let fence = command
            .item_fence
            .filter(|fence| fence.game_session_id == session)?;
        let (journal, saved) = self.journal_of(&fence)?;
        let deadline = Instant::now() + SAVED_WITHIN;
        let mut admitted = false;
        // `None` until this use is answered: then the server was busy, and the command is repeated.
        let mut answer = None;
        let cast_saved = Instant::now() + COMMAND_HOLDER_WINDOW;
        let mut plans = 0;
        while plans < PLANS {
            plans += 1;
            // A repeated command is answered without the copy: its item may be used up.
            if let Some(known) = self.repeated_use(actor, command).await {
                answer = Some(known);
                break;
            }
            if source == CarriedUse::Gone {
                return None;
            }
            let copy = self.carried_copy(journal, saved, fence).await;
            let turn = match copy {
                Some(copy) => {
                    self.host
                        .use_turn(
                            actor,
                            command,
                            (fence, source),
                            (journal, &copy),
                            &mut admitted,
                        )
                        .await
                }
                None => Turn::NotFromMemory,
            };
            match turn {
                Turn::Answered(known) => {
                    answer = Some(known);
                    break;
                }
                // The rate limit counted this attempt already, so it is not handed on.
                Turn::NotFromMemory if admitted => break,
                Turn::NotFromMemory => return None,
                Turn::Again => {}
                Turn::Frozen => {
                    let thawed = tokio::time::timeout_at(deadline, journal.thawed(&[saved])).await;
                    if thawed.is_err() {
                        break;
                    }
                }
                // Waiting for the cast is no new plan. A save that takes longer is the server's
                // delay, not a refusal of this use: the command is repeated.
                Turn::Casting if Instant::now() < cast_saved => {
                    plans -= 1;
                    tokio::time::sleep(CAST_RECHECK).await;
                }
                Turn::Casting => break,
            }
        }
        let (disposition, potion_utterance) = answer.unwrap_or_else(|| {
            flag_busy(crate::durability::HolderBusy::deadline());
            (UseDisposition::Rejected, None)
        });
        if disposition == UseDisposition::Committed {
            self.complete_consumable(command, disposition);
        }
        Some(UseOutcome {
            disposition,
            committed: None,
            earned: EarnedNotice::NoneEarned,
            reward_granted: None,
            gate_message_id: None,
            potion_utterance,
            refusal_detail: None,
        })
    }

    /// Read the world bonuses of potions again when they are due. Called by the vitals cadence,
    /// so no potion waits for them.
    pub async fn refresh_potion_bonuses(&self) {
        if !self
            .states
            .journal
            .get()
            .is_some_and(|journal| journal.is_on())
            || !self.states.potion_bonuses.claim(Instant::now())
        {
            return;
        }
        let read = Instant::now();
        let Ok(at) = unix_ms() else {
            return;
        };
        let (Ok(vintage), Ok(colours)) = (
            self.root
                .with_background_operation(self.root.vintage_potion_bonus_until_ms(self.world_id))
                .await,
            self.root
                .with_background_operation(
                    self.root.colours_potion_bonus_until_ms(self.world_id, at),
                )
                .await,
        ) else {
            return;
        };
        self.states.potion_bonuses.keep(Bonus {
            read,
            vintage_until_ms: vintage,
            colours_until_ms: colours,
        });
    }
}

pub fn plan_use(
    command: UseCommand,
    carried: &ItemUseInventory,
    (item, equipped): (&InventoryItem, bool),
    in_tibiadrome: bool,
    flask: ItemUseFlaskPlan,
    outcome: Outcome,
) -> Result<Planned, UseDisposition> {
    let Outcome::Use { kind, .. } = &outcome else {
        return Err(UseDisposition::Rejected);
    };
    let queued = plan_burn(
        command,
        carried,
        (item, equipped),
        in_tibiadrome,
        (*kind, flask),
    )?;
    Ok(Planned {
        id: queued.transaction_id(),
        touches: queued.touches(),
        worn: equipped,
        after: queued.after(carried).ok_or(UseDisposition::StaleState)?,
        write: Arc::new(queued),
        outcome,
    })
}

/// The transaction of one used unit, with every id and value fixed now.
pub fn plan_burn(
    command: UseCommand,
    carried: &ItemUseInventory,
    (item, equipped): (&InventoryItem, bool),
    in_tibiadrome: bool,
    (kind, flask): (ItemUseKind, ItemUseFlaskPlan),
) -> Result<QueuedUse, UseDisposition> {
    let rejected = |_| UseDisposition::Rejected;
    let id = crate::operator_files::uuid_v7().map_err(rejected)?;
    let request = ItemUseRequest {
        kind,
        command_id: command.command_id,
        content_revision: carried.content_revision.clone(),
        ruleset_revision: carried.ruleset_revision.clone(),
        sim_revision: entry_chest::SIM_REVISION.to_owned(),
        transaction_id: id,
        event_id: crate::operator_files::uuid_v7().map_err(rejected)?,
        occurred_at_unix_ms: unix_ms().map_err(|()| UseDisposition::Rejected)?,
        server_build_id: SERVER_BUILD_ID.to_owned(),
        source_item_instance_id: item.item_instance_id,
        source_definition: item.definition.clone(),
        source_quantity_before: item.quantity,
        flask,
    };
    QueuedUse::new(request, equipped, in_tibiadrome).ok_or(UseDisposition::Rejected)
}

/// One charge of a rune in a carried bag, with what is carried after it.
pub fn rune_charge(
    command: UseCommand,
    fence: &CurrentCharacterItemFence,
    carried: &ItemUseInventory,
    item: &InventoryItem,
) -> Result<(QueuedItem, ItemUseInventory), UseDisposition> {
    let planned = plan_burn(
        command,
        carried,
        (item, false),
        false,
        (ItemUseKind::RuneCharge, ItemUseFlaskPlan::None),
    )?;
    let after = planned.after(carried).ok_or(UseDisposition::StaleState)?;
    let entry = QueuedItem::new(
        planned.transaction_id(),
        fence,
        planned.touches(),
        Arc::new(planned),
    );
    Ok((entry, after))
}

/// A drink, or a pour into `target`. As `drink` and `pour_fluid_between`.
pub fn plan_fluid(
    command: UseCommand,
    fence: CurrentCharacterItemFence,
    carried: &ItemUseInventory,
    (item, fluid): (&InventoryItem, u8),
    target: Option<&InventoryItem>,
) -> Result<Planned, UseDisposition> {
    let change = |item: &InventoryItem, before, after| ItemFluidChange {
        item_instance_id: item.item_instance_id,
        definition: item.definition.clone(),
        fluid_before: before,
        fluid_after: after,
    };
    let (own, other, outcome) = match target {
        None if fluid == 0 => return Err(UseDisposition::NothingToUse),
        None => (
            change(item, fluid, 0),
            None,
            Outcome::Drink(item.definition.clone(), drink_effect(fluid, false)),
        ),
        Some(target) if target.item_instance_id == item.item_instance_id => {
            return Err(UseDisposition::NothingToUse);
        }
        Some(target) => {
            let there = carried
                .fluids
                .get(&target.item_instance_id)
                .copied()
                .unwrap_or(0);
            // Only a whole move between a filled and an empty vessel.
            if fluid == 0 && there == 0 {
                return Err(UseDisposition::NothingToUse);
            }
            if fluid != 0 && there != 0 {
                return Err(UseDisposition::Rejected);
            }
            (
                change(item, fluid, there),
                Some(change(target, there, fluid)),
                Outcome::Pour,
            )
        }
    };
    let id = crate::operator_files::uuid_v7().map_err(|_| UseDisposition::Rejected)?;
    let request = ItemFluidRequest {
        command_id: command.command_id,
        transaction_id: id,
        change: own,
        other,
    };
    let queued = QueuedFluid::new(fence, request, original_consumable_wire(command))
        .ok_or(UseDisposition::Rejected)?;
    Ok(Planned {
        id,
        touches: queued.touches(),
        worn: false,
        after: queued.after(carried).ok_or(UseDisposition::StaleState)?,
        write: Arc::new(queued),
        outcome,
    })
}
