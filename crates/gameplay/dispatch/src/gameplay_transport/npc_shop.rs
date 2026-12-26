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
use super::npc_command::host::{ComposedFreshAdmission, pinned_index};
use super::npc_trade_command::{self, NpcTradeStep};
use crate::content::ActiveGeneration;
use crate::foundation::ExactActorRef;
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
pub(super) async fn npc_shop(
    admission: &ComposedFreshAdmission<'_, '_, '_>,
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
            match npc_trade_command::trade(admission, actor, command, trade, npc_trade_command::Mode::SellAll { include_equipped })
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

async fn look(
    admission: &ComposedFreshAdmission<'_, '_, '_>,
    actor: ExactActorRef,
    command: UseCommand,
    trade: &NpcTradeIntent,
) -> NpcShopStep {
    let offer = {
        let runtime = admission.runtime.lock().await;
        let index = pinned_index(&runtime, admission.active_generation);
        match admission.states.npc_conversations.trade_in(
            &admission.states.chat,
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

/// Enrich only references from this authority's pinned native Item catalogue.
pub(super) fn quote_window(
    admission: &ComposedFreshAdmission<'_, '_, '_>,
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
            .states
            .npc_conversations
            .hireling_quote(session, npc)
    });
    let packed_limits = admission
        .states
        .npc_conversations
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
                    Some((std::num::NonZeroU32::new(stack_maximum)?, (*limits.get(position)?)?))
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
                let fee = quote.bags(u64::from(quote.maximum_quantity) * u64::from(offer.count))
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
        enriched.details.push(NpcQuoteDetails {
            name,
            packed,
            maximum_quantity: ((if stack_maximum == 0 {
                0
            } else if stackable {
                stack_maximum.saturating_mul(if hireling { 1 } else { 20 })
            } else {
                1
            }) / offer.count)
                .min(price_maximum)
                .min(oteryn_gameplay_economy::npc_trade::NPC_TRADE_BULK_QUANTITY_MAX),
        });
    }
    Some(enriched)
}

pub(super) fn offer_receipt(
    offered: Vec<super::npc_command::host::OfferedCapability>,
) -> Vec<super::npc_command::host::OfferedCapability> {
    use oteryn_protocol_oteryn::npc_shop::{CAPABILITY_NPC_SHOP_RECEIPT_V1, CAPABILITY_NPC_SHOP_V1};

    super::npc_command::host::retain_receipt_offer(
        offered, CAPABILITY_NPC_SHOP_RECEIPT_V1, CAPABILITY_NPC_SHOP_V1,
    )
}

pub(super) fn receipt_query_selected(
    selected: super::npc_command::host::SelectedCapabilities,
    payload: &[u8],
) -> bool {
    use oteryn_protocol_oteryn::npc_shop as wire;
    selected.contains(wire::CAPABILITY_NPC_SHOP_RECEIPT_V1)
        && payload.first() == Some(&wire::SHOP_RECEIPT_QUERY_TAG)
}

pub(super) async fn read_receipt(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: super::npc_command::host::AdmittedSession,
    key: oteryn_protocol_oteryn::command_receipt::ReceiptKey,
) -> Option<oteryn_protocol_oteryn::npc_shop::ReceiptReply> {
    use super::npc_command::host::{house_origin, receipt_controller_current};
    use crate::foundation::{CommandId, CommandRef, GameSessionId};
    use oteryn_protocol_oteryn::npc_shop::ReceiptReply;

    let fence = admitted.item_fence?;
    let transport = admitted.controller?.transport;
    if !receipt_controller_current(owner, admitted).await {
        return None;
    }
    let original = CommandRef::new(
        GameSessionId::decode(key.original_session.as_bytes()).ok()?,
        CommandId::new(key.original_command_id.get()).ok()?,
    );
    let result = owner.root.read_npc_sell_all_receipt(
        owner.character, owner.holder, fence, house_origin(admitted, &fence), transport, original,
    ).await.ok()?;
    if !receipt_controller_current(owner, admitted).await {
        return None;
    }
    Some(match result {
        Some((units, gold)) => ReceiptReply::Sold { units, gold },
        None => ReceiptReply::NotFound,
    })
}

macro_rules! authority_methods {
    () => {
        fn npc_shop_receipt(
            &self,
            _admitted: $crate::gameplay_transport::AdmittedSession,
            _key: oteryn_protocol_oteryn::command_receipt::ReceiptKey,
        ) -> impl std::future::Future<Output = Option<oteryn_protocol_oteryn::npc_shop::ReceiptReply>> {
            async { None }
        }

        fn npc_quote_window(
            &self,
            session: crate::foundation::GameSessionId,
            window: &oteryn_protocol_oteryn::npc_service::NpcTradeWindow,
        ) -> Option<oteryn_protocol_oteryn::npc_service::NpcTradeWindow> {
            let _ = session;
            Some(window.clone())
        }

        /// NPC-TRADE-SELLALL-1: one `NPC_SHOP` (command 97) of the admitted actor.
        fn npc_shop(
            &self,
            actor: $crate::foundation::ExactActorRef,
            command: $crate::gameplay_transport::connection::UseCommand,
            intent: oteryn_protocol_oteryn::npc_shop::NpcShopIntent,
        ) -> impl std::future::Future<Output = $crate::gameplay_transport::npc_shop::NpcShopStep> {
            self.npc_shop_with_scope(actor, command, intent, false)
        }

        fn npc_shop_with_scope(
            &self,
            _actor: $crate::foundation::ExactActorRef,
            _command: $crate::gameplay_transport::connection::UseCommand,
            _intent: oteryn_protocol_oteryn::npc_shop::NpcShopIntent,
            _include_equipped: bool,
        ) -> impl std::future::Future<Output = $crate::gameplay_transport::npc_shop::NpcShopStep> {
            async { $crate::gameplay_transport::npc_shop::NpcShopStep::rejected() }
        }
    };
}
pub(super) use authority_methods;
macro_rules! composed_methods {
    () => {
        async fn npc_shop_receipt(
            &self,
            admitted: $crate::gameplay_transport::AdmittedSession,
            key: oteryn_protocol_oteryn::command_receipt::ReceiptKey,
        ) -> Option<oteryn_protocol_oteryn::npc_shop::ReceiptReply> {
            $crate::gameplay_transport::npc_shop::read_receipt(self, admitted, key).await
        }

        fn npc_quote_window(
            &self,
            session: crate::foundation::GameSessionId,
            window: &oteryn_protocol_oteryn::npc_service::NpcTradeWindow,
        ) -> Option<oteryn_protocol_oteryn::npc_service::NpcTradeWindow> {
            npc_shop::quote_window(self, session, window)
        }

        async fn npc_shop_with_scope(
            &self,
            actor: crate::foundation::ExactActorRef,
            command: connection::UseCommand,
            intent: oteryn_protocol_oteryn::npc_shop::NpcShopIntent,
            include_equipped: bool,
        ) -> npc_shop::NpcShopStep {
            npc_shop::npc_shop(self, actor, command, intent, include_equipped).await
        }
    };
}
pub(super) use composed_methods;

#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
#[allow(clippy::expect_used, reason = "test fixtures")]
#[path = "npc_shop_tests.rs"]
mod tests;
