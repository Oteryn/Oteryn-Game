//! NPC-TRADE-SELLALL-1 `NPC_SHOP` (command 97) over the open NPC trade window of capability 3.
//!
//! The intent names one projected offer exactly as command 8 does, and
//! [`NpcConversations::trade_in`](super::npc_command::NpcConversations) resolves it under the same
//! conversation, range, window and stale checks. LOOK answers the offer item's description from the
//! active generation's Item policy and writes nothing (Canary 47dfd51 game.cpp:6328-6354
//! `playerLookInShop`: "You see " plus the near description of one item of the offer's count).
//! SELL_ALL commits one durable NPC trade through the command 8 owner that sells every carried
//! stack of a count-1 SELL offer, replay first, and answers the exact units and gold (Canary
//! npc.cpp:910-1017 `onPlayerSellItem`: every carried unit of the type up to the amount, paid
//! `sellPrice * soldAmount`; the loot-pouch sweep of npc.cpp:798-908 is not this command).

use super::npc_command::NpcTradeRefusal;
use super::npc_command::host::UseCommand;
use super::npc_command::host::{NpcHost, NpcOwner, pinned_index};
use super::npc_trade_command::{self, NpcTradeStep};
use crate::content::ActiveGeneration;
use crate::foundation::ExactActorRef;
pub use oteryn_gameplay_dispatch_core::gameplay_transport::npc_shop::receipt_query_selected;
use oteryn_protocol_oteryn::npc_service::{NpcIntentDisposition, NpcTradeIntent, NpcTradeSide};
use oteryn_protocol_oteryn::npc_shop::{
    MAX_NPC_SHOP_LOOK_TEXT_BYTES, NpcShopAction, NpcShopIntent, NpcShopResult,
};

/// Canary game.cpp:6352 `Item::getDescription(it, 1, ...)`: the shop look is a near look.
const SHOP_LOOK_DISTANCE: i32 = 1;

/// What the connection does with one command 97.
pub enum NpcShopStep {
    /// LOOK answered; nothing changed.
    Looked(String),
    /// SELL_ALL committed now or by replay: `OK`, then the inventory delta.
    Sold { units: u32, gold: u64 },
    /// Nothing committed: the disposition and the domain 7 and 8 payloads.
    Refused(NpcTradeRefusal),
    /// The outcome is unknown: end the connection without sequencing the CommandId.
    Unknown,
}

impl NpcShopStep {
    pub fn rejected() -> Self {
        Self::Refused(NpcTradeRefusal::only(NpcIntentDisposition::Rejected))
    }

    /// The command result: the encoded `NpcShopResultV1`.
    pub fn result(&self) -> NpcShopResult {
        match self {
            Self::Looked(text) => NpcShopResult {
                disposition: NpcIntentDisposition::Ok,
                look_text: text.clone(),
                sold_units: 0,
                total_gold_units: 0,
            },
            Self::Sold { units, gold } => NpcShopResult {
                disposition: NpcIntentDisposition::Ok,
                look_text: String::new(),
                sold_units: *units,
                total_gold_units: *gold,
            },
            Self::Refused(refusal) => NpcShopResult::refused(refusal.disposition),
            Self::Unknown => NpcShopResult::refused(NpcIntentDisposition::Rejected),
        }
    }
}

/// The command 8 intent the shop intent names: one unit of the same offer.
const fn trade_intent(intent: &NpcShopIntent) -> NpcTradeIntent {
    NpcTradeIntent {
        npc_actor: intent.npc_actor,
        catalogue_revision: intent.catalogue_revision,
        offer_index: intent.offer_index,
        side: intent.side,
        quantity: 1,
        expected_unit_price: intent.expected_unit_price,
    }
}

/// `text` cut at a character boundary to the look text bound.
fn bounded(mut text: String) -> String {
    let mut end = text.len().min(MAX_NPC_SHOP_LOOK_TEXT_BYTES);
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    text.truncate(end);
    text
}

/// Command 97 of the admitted `actor`.
pub async fn npc_shop<H: NpcHost>(
    admission: &NpcOwner<'_, '_, '_, '_, H>,
    actor: ExactActorRef,
    command: UseCommand,
    intent: NpcShopIntent,
    include_equipped: bool,
) -> NpcShopStep {
    let trade = trade_intent(&intent);
    match intent.action {
        NpcShopAction::Look => look(admission, actor, command, &trade).await,
        NpcShopAction::SellAll => {
            if intent.side != NpcTradeSide::Sell {
                return NpcShopStep::rejected();
            }
            match npc_trade_command::trade(
                admission,
                actor,
                command,
                trade,
                npc_trade_command::Mode::SellAll { include_equipped },
            )
            .await
            .map_err(|step| *step)
            {
                Ok(sold) => NpcShopStep::Sold {
                    units: sold.units,
                    gold: sold.gold,
                },
                Err(NpcTradeStep::Refused(refusal)) => NpcShopStep::Refused(refusal),
                Err(NpcTradeStep::Unknown | NpcTradeStep::Retryable) => NpcShopStep::Unknown,
                Err(NpcTradeStep::Traded) => NpcShopStep::rejected(),
            }
        }
    }
}

async fn look<H: NpcHost>(
    admission: &NpcOwner<'_, '_, '_, '_, H>,
    actor: ExactActorRef,
    command: UseCommand,
    trade: &NpcTradeIntent,
) -> NpcShopStep {
    let offer = {
        let runtime = admission.runtime.lock().await;
        let index = pinned_index(&runtime, admission.active_generation);
        match admission.host.npc_conversations().trade_in(
            admission.host.chat(),
            &runtime,
            actor,
            command.game_session_id,
            trade,
            index,
        ) {
            Ok(offer) => offer,
            Err(refusal) => return NpcShopStep::Refused(*refusal),
        }
    };
    let Some(native) = admission
        .active_generation
        .and_then(ActiveGeneration::native_gameplay)
    else {
        return NpcShopStep::rejected();
    };
    let Some(policy) = native.item_policy(&offer.item_key, &offer.item_revision) else {
        return NpcShopStep::rejected();
    };
    match std::num::NonZeroU32::new(offer.count).and_then(|count| {
        oteryn_gameplay_items::look::item_text(
            &policy.record().semantics,
            count,
            SHOP_LOOK_DISTANCE,
        )
    }) {
        Some(mut text) => {
            if crate::content::npc_catalogue::subtype_trades::fluid_container(&offer.item_key) {
                let subtype = offer.sub_type.unwrap_or(0);
                let Some(name) = crate::content::npc_catalogue::subtype_trades::fluid_name(subtype)
                else {
                    return NpcShopStep::rejected();
                };
                if subtype == 0 {
                    text.push_str(" It is empty.");
                } else {
                    text.push_str(&format!(" It contains {name}."));
                }
            }
            NpcShopStep::Looked(bounded(text))
        }
        None => NpcShopStep::rejected(),
    }
}

/// The item lines one unpacked trade may carry. The audit guard of the trade allows no more,
/// so the reference's 100 single items and 10,000 stackable units do not fit one trade.
const PLAIN_TRADE_STACKS_MAX: u32 = 20;

/// The largest quantity of one unpacked trade: `stacks` whole stacks or as many single items.
const fn plain_maximum(stack_maximum: u32, stackable: bool, count: u32, stacks: u32) -> u32 {
    let units = if stackable {
        stack_maximum.saturating_mul(stacks)
    } else if stack_maximum != 0 && count == 1 {
        stacks
    } else {
        0
    };
    let quantity = match units.checked_div(count) {
        Some(quantity) => quantity,
        None => 0,
    };
    let bulk = oteryn_gameplay_economy::npc_trade::NPC_TRADE_BULK_QUANTITY_MAX;
    if quantity > bulk { bulk } else { quantity }
}

/// Enrich only references from this authority's pinned native Item catalogue.
pub fn quote_window<H: NpcHost>(
    admission: &NpcOwner<'_, '_, '_, '_, H>,
    session: crate::foundation::GameSessionId,
    window: &oteryn_protocol_oteryn::npc_service::NpcTradeWindow,
) -> Option<oteryn_protocol_oteryn::npc_service::NpcTradeWindow> {
    use crate::content::ReferenceItemField::Known;
    use oteryn_protocol_oteryn::trade_details::{
        NPC_SHOPPING_BAG_PRICE, NpcPackedQuote, NpcQuoteDetails,
    };
    let mut enriched = window.clone();
    enriched.details.clear();
    if window.offers.is_empty() {
        return Some(enriched);
    }
    let native = admission.active_generation?.native_gameplay()?;
    let index = native.item_index()?;
    let hireling = window.open.is_some_and(|(npc, _)| {
        admission
            .host
            .npc_conversations()
            .hireling_quote(session, npc)
    });
    let packed_limits = admission
        .host
        .npc_conversations()
        .packed_quote_limits(session, window, index);
    for (position, offer) in window.offers.iter().enumerate() {
        let identity = std::num::NonZeroU32::new(offer.item_definition_ref)
            .and_then(|reference| index.definition_at(reference));
        let Some(((key, revision), name)) = identity.and_then(|(key, revision)| {
            let policy = native.item_policy(key, revision)?;
            let Known(presentation) = &policy.record().semantics.presentation else {
                return None;
            };
            let Known(name) = &presentation.name else {
                return None;
            };
            Some(((key, revision), name.clone()))
        }) else {
            // Quote details are positional on the wire and must cover every offer.
            enriched.details.clear();
            return Some(enriched);
        };
        let definition = crate::durability::item_mint::TypedDefinitionRef {
            family: "Item".into(),
            production_key: key.into(),
            revision_ref: revision.into(),
        };
        // The player carries away kits, not the furniture, so the kit bounds the quantity.
        let kit = if hireling {
            None
        } else {
            super::npc_trade_command::shop_kit(offer.side, &definition)
        };
        let definition = kit.unwrap_or(definition);
        let (stack_maximum, stackable) =
            super::npc_command::host::generation_item_facts(native, &definition)
                .ok()
                .and_then(|facts| crate::durability::item_transfer::stack_maximum(facts.stack).ok())
                .unwrap_or((0, false));
        let total_maximum = match offer.side {
            NpcTradeSide::Buy => oteryn_gameplay_economy::npc_trade::NPC_TRADE_BUY_GOLD_UNITS_MAX,
            NpcTradeSide::Sell if hireling => {
                oteryn_protocol_oteryn::npc_shop::MAX_SELL_ALL_GOLD_UNITS
            }
            NpcTradeSide::Sell => oteryn_gameplay_economy::npc_trade::NPC_TRADE_SELL_GOLD_UNITS_MAX,
        };
        let price_maximum = if offer.unit_price == 0 {
            u32::MAX
        } else {
            u32::try_from(total_maximum / u64::from(offer.unit_price)).unwrap_or(u32::MAX)
        };
        let packed = if offer.side == NpcTradeSide::Buy && !hireling {
            packed_limits
                .as_ref()
                .and_then(|limits| {
                    Some((
                        std::num::NonZeroU32::new(stack_maximum)?,
                        (*limits.get(position)?)?,
                    ))
                })
                .map(|(stack_maximum, single_purchase)| {
                    use oteryn_gameplay_economy::npc_trade::NPC_PACKED_STACKS_MAX;
                    let max_stacks = u32::try_from(NPC_PACKED_STACKS_MAX).unwrap_or_default();
                    let mut quote = NpcPackedQuote {
                        maximum_quantity: if stackable || offer.count == 1 {
                            (stack_maximum.get() * max_stacks / offer.count).min(price_maximum)
                        } else {
                            0
                        },
                        stack_maximum,
                    };
                    if single_purchase {
                        quote.maximum_quantity = quote.maximum_quantity.min(1);
                    }
                    let price = u64::from(offer.unit_price) * u64::from(quote.maximum_quantity);
                    let fee = quote
                        .bags(u64::from(quote.maximum_quantity) * u64::from(offer.count))
                        * NPC_SHOPPING_BAG_PRICE;
                    // At the gold ceiling the per-offer price exceeds the maximum fee.
                    if price + fee > total_maximum {
                        quote.maximum_quantity -= 1;
                    }
                    quote
                })
        } else {
            None
        };
        let single = packed_limits
            .as_ref()
            .and_then(|limits| *limits.get(position)?)
            .unwrap_or(true);
        let stacks = if hireling || (single && !stackable) {
            1
        } else {
            PLAIN_TRADE_STACKS_MAX
        };
        enriched.details.push(NpcQuoteDetails {
            nested_sell_units: 0,
            name,
            packed,
            maximum_quantity: plain_maximum(stack_maximum, stackable, offer.count, stacks)
                .min(price_maximum),
        });
    }
    Some(enriched)
}

pub fn offer_receipt(
    offered: Vec<super::npc_command::host::OfferedCapability>,
) -> Vec<super::npc_command::host::OfferedCapability> {
    use oteryn_protocol_oteryn::npc_shop::{
        CAPABILITY_NPC_SHOP_RECEIPT_V1, CAPABILITY_NPC_SHOP_V1,
    };

    super::npc_command::host::retain_receipt_offer(
        offered,
        CAPABILITY_NPC_SHOP_RECEIPT_V1,
        CAPABILITY_NPC_SHOP_V1,
    )
}

pub async fn read_receipt<H: NpcHost>(
    owner: &NpcOwner<'_, '_, '_, '_, H>,
    admitted: super::npc_command::host::AdmittedSession,
    key: oteryn_protocol_oteryn::command_receipt::ReceiptKey,
) -> Option<oteryn_protocol_oteryn::npc_shop::ReceiptReply> {
    use super::npc_command::host::house_origin;
    use crate::foundation::{CommandId, CommandRef, GameSessionId};
    use oteryn_protocol_oteryn::npc_shop::ReceiptReply;

    let fence = admitted.item_fence?;
    let transport = admitted.controller?.transport;
    if !owner.host.receipt_controller_current(admitted).await {
        return None;
    }
    let original = CommandRef::new(
        GameSessionId::decode(key.original_session.as_bytes()).ok()?,
        CommandId::new(key.original_command_id.get()).ok()?,
    );
    let result = owner
        .root
        .read_npc_sell_all_receipt(
            owner.character,
            owner.holder,
            fence,
            house_origin(admitted, &fence),
            transport,
            original,
        )
        .await
        .ok()?;
    if !owner.host.receipt_controller_current(admitted).await {
        return None;
    }
    Some(match result {
        Some((units, gold)) => ReceiptReply::Sold { units, gold },
        None => ReceiptReply::NotFound,
    })
}

#[cfg(test)]
#[allow(clippy::expect_used, reason = "test fixtures")]
#[path = "npc_shop_tests.rs"]
mod tests;

/// Enrich only the matching session's sell offers. Opening bags is never required.
pub async fn add_sale_stock<H: NpcHost>(
    owner: &NpcOwner<'_, '_, '_, '_, H>,
    admitted: super::npc_command::host::AdmittedSession,
    window: &mut oteryn_protocol_oteryn::npc_service::NpcTradeWindow,
) -> Option<()> {
    let fence = admitted.item_fence?;
    let index = owner.active_generation?.native_gameplay()?.item_index()?;
    let subtypes = owner.host.npc_conversations().sale_quote_subtypes(
        admitted.game_session_id,
        window,
        index,
    )?;
    if !subtypes.iter().any(Option::is_some) {
        return None;
    }
    let stock = owner
        .root
        .read_npc_nested_sale_stock(
            owner.character,
            owner.holder,
            fence,
            super::npc_command::host::house_origin(admitted, &fence),
        )
        .await
        .ok()?;
    for ((offer, detail), subtype) in window.offers.iter().zip(&mut window.details).zip(subtypes) {
        let Some(subtype) = subtype else { continue };
        let (key, revision) =
            index.definition_at(std::num::NonZeroU32::new(offer.item_definition_ref)?)?;
        detail.nested_sell_units = stock
            .get(&(key.into(), revision.into(), subtype))
            .copied()
            .unwrap_or_default();
    }
    Some(())
}
