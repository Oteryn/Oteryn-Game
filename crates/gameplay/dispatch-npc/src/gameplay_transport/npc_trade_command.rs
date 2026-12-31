//! `NPC_TRADE_INTENT` (command 8) as one durable NPC trade (NPC-TRADE-2, NPC-0 §4/§5).
//!
//! The command's occurrence, TransactionId, EventId and output identities are derived from its
//! CommandRef, so every retry of one command reuses them and the occurrence is bound 1:1 to the
//! CommandRef; the occurrence also binds the intent's NPC actor. Replay comes first and reads the
//! stored trade, never the live NPC: a trade the command committed answers `OK` when it is the
//! occurrence of this actor and the intent names what it committed, before any conversation or
//! window check, because a reconnect closes both. Otherwise [`NpcConversations::trade_in`](super::npc_command::NpcConversations)
//! resolves the offer from the server catalogue under the runtime lock, and the trade commits under
//! the session's Character item fence. Packed buys report retryable refusals before mutation
//! and reconcile a possibly committed write before sequencing its result.

pub use oteryn_gameplay_dispatch_core::gameplay_transport::npc_trade_command::{
    Mode, derived, occurrence, unix_ms_now,
};
use oteryn_protocol_oteryn::npc_service::{NpcIntentDisposition, NpcTradeIntent, NpcTradeSide};

use super::npc_command::NpcTradeRefusal;
use super::npc_command::host::UseCommand;
use super::npc_command::host::{NpcCommands, NpcHost, NpcOwner};
use super::npc_command::host::{generation_item_facts, pinned_index};
use crate::content::ActiveGeneration;
use crate::content::item_ref::ITEM_FAMILY;
use crate::domain::currency::{COIN_DEFINITION_FAMILY, Coin};
use crate::durability::item_mint::TypedDefinitionRef;
use crate::durability::item_transfer::ItemTransferError;
use crate::durability::npc_trade::{
    self, NpcTradeCause, NpcTradeCoins, NpcTradeError, NpcTradeReceipt, NpcTradeRequest,
};
use crate::foundation::{CommandId, CommandRef, ExactActorRef, GameSessionId};

/// What the connection does with one command 8.
pub enum NpcTradeStep {
    /// The trade committed now or by replay: `OK`, then the inventory delta.
    Traded,
    /// Nothing committed: the disposition and the domain 7 and 8 payloads.
    Refused(NpcTradeRefusal),
    /// Storage is temporarily unavailable and the packed trade did not commit.
    Retryable,
    /// The outcome is unknown. End the connection with the ordinal still pending.
    Unknown,
}

impl NpcTradeStep {
    const fn unavailable(mode: Mode) -> Self {
        if matches!(mode, Mode::Packed) {
            Self::Retryable
        } else {
            Self::Unknown
        }
    }

    fn rejected() -> Self {
        Self::Refused(NpcTradeRefusal::only(NpcIntentDisposition::Rejected))
    }
}

const fn side_of(side: NpcTradeSide) -> npc_trade::NpcTradeSide {
    match side {
        NpcTradeSide::Buy => npc_trade::NpcTradeSide::Buy,
        NpcTradeSide::Sell => npc_trade::NpcTradeSide::Sell,
    }
}

/// Whether the committed trade answered this intent: the same kind, offer, side, quantity and price
/// (the occurrence already binds the NPC actor). A sell-all's stored quantity is the units it sold.
pub fn answers(receipt: &NpcTradeReceipt, intent: &NpcTradeIntent, mode: Mode) -> bool {
    let sell_all = matches!(mode, Mode::SellAll { .. });
    !receipt.item_currency
        && receipt.sell_all == sell_all
        && receipt.packed == matches!(mode, Mode::Packed)
        && receipt.include_equipped
            == matches!(
                mode,
                Mode::SellAll {
                    include_equipped: true
                }
            )
        && receipt.catalogue_revision == intent.catalogue_revision
        && receipt.offer_index == intent.offer_index
        && receipt.side == side_of(intent.side)
        && (sell_all || receipt.quantity == intent.quantity)
        && receipt.unit_price == u64::from(intent.expected_unit_price)
}

/// What a sell-all sold: the units and the gold paid for them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SoldUnits {
    pub units: u32,
    pub gold: u64,
}

// The occurrence lock makes an absent receipt definitive. Errors from the read
// leave the original ordinal pending, including errors reading a known-issued write.
fn packed_receipt_disposition(
    result: Result<Option<NpcTradeReceipt>, NpcTradeError>,
    intent: &NpcTradeIntent,
) -> Option<NpcIntentDisposition> {
    match result {
        Ok(Some(receipt)) if answers(&receipt, intent, Mode::Packed) => {
            Some(NpcIntentDisposition::Ok)
        }
        Ok(None) => Some(NpcIntentDisposition::RateLimited),
        Ok(Some(_)) | Err(NpcTradeError::ConflictingOccurrence) => {
            Some(NpcIntentDisposition::Rejected)
        }
        Err(_) => None,
    }
}

#[cfg(any(test, feature = "test-support"))]
tokio::task_local! {
    /// Inject a failed in-place receipt probe after the real writer returns an ambiguous result.
    pub static FAIL_PACKED_RECONCILIATION: ();
}

pub async fn recover_packed_trade<H: NpcHost>(
    admission: &NpcOwner<'_, '_, '_, '_, H>,
    lost: &super::npc_command::host::AdmittedSession,
) -> Option<()> {
    reconcile_packed_trade(
        admission.host.commands(),
        lost.game_session_id,
        lost.item_fence,
        async |reference, occurrence| {
            let fence = lost.item_fence.ok_or(NpcTradeError::AuthorityRejected)?;
            admission
                .root
                .read_npc_trade(
                    admission.character,
                    fence.character_id,
                    reference,
                    occurrence,
                )
                .await
        },
    )
    .await
}

pub async fn reconcile_packed_trade(
    ingress: &impl NpcCommands,
    session: GameSessionId,
    original_fence: Option<crate::durability::item_transfer::CurrentCharacterItemFence>,
    read_owner: impl AsyncFnOnce(CommandRef, [u8; 16]) -> Result<Option<NpcTradeReceipt>, NpcTradeError>,
) -> Option<()> {
    use super::npc_command::host::UseReceipt;
    use oteryn_protocol_oteryn::npc_service::decode_npc_trade_intent_for;

    let Some((reference, wire, UseReceipt::PackedNpcTrade)) =
        ingress.pending_use_receipt(session, original_fence)?
    else {
        return Some(());
    };
    let (intent, true) = decode_npc_trade_intent_for(&wire, true).ok()? else {
        return None;
    };
    let occurrence = occurrence(session, reference.command_id().get(), intent.npc_actor);
    let result = read_owner(reference, occurrence).await;
    ingress.complete_packed_npc_trade(reference, packed_receipt_disposition(result, &intent)?)
}

/// Command 8 of the admitted `actor`: replay first, then the offer the server catalogue holds,
/// committed as one NPC trade.
pub async fn npc_trade<H: NpcHost>(
    admission: &NpcOwner<'_, '_, '_, '_, H>,
    actor: ExactActorRef,
    command: UseCommand,
    intent: NpcTradeIntent,
    packed: bool,
) -> NpcTradeStep {
    match trade(
        admission,
        actor,
        command,
        intent,
        if packed { Mode::Packed } else { Mode::Direct },
    )
    .await
    {
        Ok(_) => NpcTradeStep::Traded,
        Err(step) => *step,
    }
}

/// Read the exact original trade before any shop, equipment or placement check.
pub async fn resume_trade<H: NpcHost>(
    admission: &NpcOwner<'_, '_, '_, '_, H>,
    fence: crate::durability::item_transfer::CurrentCharacterItemFence,
    command: CommandRef,
    intent: &NpcTradeIntent,
    mode: Mode,
) -> Result<Option<SoldUnits>, NpcTradeError> {
    let Some(receipt) = admission
        .root
        .read_npc_trade(
            admission.character,
            fence.character_id,
            command,
            occurrence(
                command.game_session_id(),
                command.command_id().get(),
                intent.npc_actor,
            ),
        )
        .await?
    else {
        return Ok(None);
    };
    if !answers(&receipt, intent, mode) {
        return Err(NpcTradeError::ConflictingOccurrence);
    }
    Ok(Some(SoldUnits {
        units: receipt.quantity,
        gold: u64::from(receipt.quantity).saturating_mul(receipt.unit_price),
    }))
}

/// One trade command: command 8 (`sell_all` false) or an NPC-TRADE-SELLALL-1 sell-all of a count-1
/// SELL offer (`intent.quantity` 1). `Ok` carries what a sell-all sold; `Err` is the step of a
/// command that committed nothing now or by replay.
pub async fn trade<H: NpcHost>(
    admission: &NpcOwner<'_, '_, '_, '_, H>,
    actor: ExactActorRef,
    command: UseCommand,
    intent: NpcTradeIntent,
    mode: Mode,
) -> Result<SoldUnits, Box<NpcTradeStep>> {
    let sell_all = matches!(mode, Mode::SellAll { .. });
    let include_equipped = matches!(
        mode,
        Mode::SellAll {
            include_equipped: true
        }
    );
    let session = command.game_session_id;
    // Without an item fence no trade can commit or have committed for the session.
    let (Some(fence), Ok(command_id)) = (command.item_fence, CommandId::new(command.command_id))
    else {
        return Err(Box::new(NpcTradeStep::rejected()));
    };
    let permit = if matches!(mode, Mode::Packed) {
        admission
            .host
            .queued_spell_lane()
            .await
            .map_err(|_| Box::new(NpcTradeStep::Retryable))?
    } else {
        super::npc_command::host::flag_lane_checkout(
            admission
                .host
                .try_spell_lane_permit()
                .await
                .checkout_outcome(),
        )
        .ok_or_else(|| Box::new(NpcTradeStep::Unknown))?
    };
    let command_ref = CommandRef::new(session, command_id);
    use super::npc_command::host::{UseReceipt, WriteState};
    let ingress = admission.host.commands();
    if !matches!(mode, Mode::Packed) {
        ingress.set_use_receipt(command_ref, Some(UseReceipt::NpcTrade(intent, mode)));
    }
    let occurrence = occurrence(session, command.command_id, intent.npc_actor);
    if !matches!(mode, Mode::Packed) {
        admission.host.mark_house_command(
            command_ref,
            fence,
            super::npc_command::host::HouseCommandReceipt::NpcTrade(intent, mode),
        );
    }
    let retry = super::npc_command::host::AdmissionRetryBudget::for_command(admission.root);
    let receipt = retry
        .retry_command_guard(async || {
            match admission
                .root
                .read_npc_trade(
                    admission.character,
                    fence.character_id,
                    command_ref,
                    occurrence,
                )
                .await
            {
                Err(NpcTradeError::Unavailable(error)) => Err(error),
                reply => Ok(reply),
            }
        })
        .await
        .unwrap_or_else(|error| Err(NpcTradeError::Unavailable(error)));
    match receipt {
        Ok(Some(receipt)) if answers(&receipt, &intent, mode) => {
            ingress.record_write(command_ref, WriteState::Committed);
            if include_equipped {
                refresh_sold_equipment(admission, actor, session, fence).await;
            }
            if receipt.npc_key == crate::durability::quest_state::carlos_trade::NPC {
                drop(permit);
                admission.host.refresh_quest_session(session, false).await;
            }
            return Ok(SoldUnits {
                units: receipt.quantity,
                gold: u64::from(receipt.quantity).saturating_mul(receipt.unit_price),
            });
        }
        Ok(None) => {}
        Err(NpcTradeError::Unavailable(error)) => {
            super::npc_command::host::flag_checkout(error);
            return Err(Box::new(NpcTradeStep::unavailable(mode)));
        }
        Ok(Some(_)) | Err(_) => return Err(Box::new(NpcTradeStep::rejected())),
    }

    let mut hireling = match super::npc_command::hireling_services::authorize_trade(
        admission, actor, command, &intent,
    )
    .await
    {
        Ok(selection) => selection,
        Err(NpcTradeError::Unavailable(error)) => {
            super::npc_command::host::flag_checkout(error);
            return Err(Box::new(NpcTradeStep::unavailable(mode)));
        }
        Err(_) => return Err(Box::new(NpcTradeStep::rejected())),
    };
    let Some(native) = admission
        .active_generation
        .and_then(ActiveGeneration::native_gameplay)
    else {
        return Err(Box::new(NpcTradeStep::rejected()));
    };
    // Resolve the offer, reach and schedule after the last backpack read.
    #[cfg(any(test, feature = "test-support"))]
    let checkout_probe = TRADE_BACKPACK_CHECKOUT_PROBE
        .try_with(std::cell::Cell::take)
        .ok()
        .flatten();
    #[cfg(any(test, feature = "test-support"))]
    if let Some(probe) = &checkout_probe {
        probe.pause().await;
    }
    let backpack = retry
        .retry_command_guard(async || {
            match admission
                .root
                .observe_character_backpack(admission.character, fence.character_id)
                .await
            {
                Err(ItemTransferError::Unavailable(error)) => {
                    #[cfg(any(test, feature = "test-support"))]
                    if error.is_holder_unavailable()
                        && let Some(probe) = &checkout_probe
                    {
                        probe.blocked();
                    }
                    Err(error)
                }
                reply => Ok(reply),
            }
        })
        .await
        .unwrap_or_else(|error| Err(ItemTransferError::Unavailable(error)));
    let backpack = match backpack {
        Ok(Some(current)) => match generation_item_facts(native, &current.backpack.definition) {
            Ok(facts) => facts,
            Err(_) => return Err(Box::new(NpcTradeStep::rejected())),
        },
        Ok(None) => return Err(Box::new(NpcTradeStep::rejected())),
        Err(error) => return Err(Box::new(backpack_unread(error, mode))),
    };
    if (hireling.is_some() && (include_equipped || matches!(mode, Mode::Packed)))
        || !admission.host.trade_physical_service(session)
    {
        return Err(Box::new(NpcTradeStep::rejected()));
    }
    let wall_now = unix_ms_now();
    let schedule_now = admission
        .host
        .npc_conversations()
        .schedule_now()
        .unwrap_or(0);
    let (offer, coins, yasir_position) = {
        let runtime = admission.runtime.lock().await;
        let index = pinned_index(&runtime, admission.active_generation);
        super::npc_command::refresh_conditional_prices(admission, session, native);
        let offer = match admission.host.npc_conversations().trade_in_extended(
            admission.host.chat(),
            &runtime,
            actor,
            session,
            &intent,
            index,
        ) {
            Ok(offer) => offer,
            Err(refusal) => return Err(Box::new(NpcTradeStep::Refused(*refusal))),
        };
        let available = hireling.is_some()
            || runtime
                .visible_players_and_npcs()
                .npcs
                .iter()
                .find(|npc| {
                    npc.actor.placement_identity() == intent.npc_actor.identity
                        && npc.generation == intent.npc_actor.generation
                })
                .is_some_and(|npc| {
                    oteryn_gameplay_entities::rashid_schedule::trade_available(
                        &offer.npc_key,
                        npc.position,
                        schedule_now,
                    )
                });
        if !available {
            return Err(Box::new(NpcTradeStep::rejected()));
        }
        let yasir_position = if offer.npc_key == TRADE_EXCEPTIONS.traveller {
            let source = runtime
                .visible_players_and_npcs()
                .npcs
                .iter()
                .find(|npc| {
                    npc.actor.placement_identity() == intent.npc_actor.identity
                        && npc.generation == intent.npc_actor.generation
                })
                .and_then(|npc| {
                    Some((
                        u16::try_from(npc.position.x).ok()?,
                        u16::try_from(npc.position.y).ok()?,
                        i8::try_from(npc.position.floor).ok()?,
                    ))
                });
            let Some(source) = source else {
                return Err(Box::new(NpcTradeStep::rejected()));
            };
            Some(source)
        } else {
            None
        };
        let coin = |coin: Coin| {
            let production_key = coin.production_key();
            index
                .and_then(|index| index.revision(production_key))
                .map(|revision| TypedDefinitionRef {
                    family: COIN_DEFINITION_FAMILY.to_owned(),
                    production_key: production_key.to_owned(),
                    revision_ref: revision.to_owned(),
                })
        };
        let (Some(gold), Some(platinum), Some(crystal)) =
            (coin(Coin::Gold), coin(Coin::Platinum), coin(Coin::Crystal))
        else {
            return Err(Box::new(NpcTradeStep::rejected()));
        };
        (
            offer,
            NpcTradeCoins {
                gold,
                platinum,
                crystal,
            },
            yasir_position,
        )
    };
    // Crystal npc.cpp590-595: source23721 invokes the actual LootPouch sweep.
    // It remains visible/lookable, but may never enter the physical single-item SELL owner.
    if offer.side == NpcTradeSide::Sell
        && hireling.as_ref().is_some_and(|selection| {
            crate::domain::hireling::catalogue::ROWS[selection.source_row].item_id
                == TRADE_EXCEPTIONS.pouch
        })
    {
        return Err(Box::new(NpcTradeStep::rejected()));
    }
    let target = TypedDefinitionRef {
        family: ITEM_FAMILY.to_owned(),
        production_key: offer.item_key.clone(),
        revision_ref: offer.item_revision.clone(),
    };
    let mut kit_target = None;
    let materialized = if let Some(selection) = &mut hireling {
        if offer.side == NpcTradeSide::Buy
            && crate::domain::hireling::catalogue::wrapped_buy(selection.source_row).is_some()
        {
            selection.wrapped_target = Some(target.clone());
            decoration_kit(&target)
        } else {
            target
        }
    } else if let Some(kit) = shop_kit(offer.side, &target) {
        kit_target = Some(target);
        kit
    } else {
        target
    };
    let Ok(item) = generation_item_facts(native, &materialized) else {
        return Err(Box::new(NpcTradeStep::rejected()));
    };
    if let Some(selection) = &mut hireling {
        let row = &crate::domain::hireling::catalogue::ROWS[selection.source_row];
        if row.sub_type != 0 {
            use crate::content::ReferenceItemField::Known;
            selection.full_charges = native
                .item_policy(
                    &item.definition.production_key,
                    &item.definition.revision_ref,
                )
                .and_then(|policy| match &policy.record().semantics.charges {
                    Known(charges) => match charges.count {
                        Known(count) => Some(count),
                        _ => None,
                    },
                    _ => None,
                });
            if selection.full_charges != Some(row.sub_type) {
                return Err(Box::new(NpcTradeStep::rejected()));
            }
        }
    }

    let fluid_container =
        crate::content::npc_catalogue::subtype_trades::fluid_container(&offer.item_key);
    if fluid_container && offer.sub_type.is_some_and(|subtype| subtype > 20) {
        return Err(Box::new(NpcTradeStep::rejected()));
    }
    let full_charges = offer_full_charges(&offer, fluid_container);
    if let Some(charges) = full_charges {
        use crate::content::ReferenceItemField::Known;
        let native_charges = native
            .item_policy(
                &item.definition.production_key,
                &item.definition.revision_ref,
            )
            .and_then(|policy| match &policy.record().semantics.charges {
                Known(facts) => match facts.count {
                    Known(count) => Some(count),
                    _ => None,
                },
                _ => None,
            });
        if native_charges != Some(u32::from(charges)) {
            return Err(Box::new(NpcTradeStep::rejected()));
        }
    }
    let id = |tag: &[u8]| derived(tag, session, command.command_id);
    let shopping_bag = if matches!(mode, Mode::Packed) {
        let key = npc_trade::SHOPPING_BAG_KEY;
        let Some(revision) = native.item_index().and_then(|index| index.revision(key)) else {
            return Err(Box::new(NpcTradeStep::rejected()));
        };
        let definition = TypedDefinitionRef {
            family: ITEM_FAMILY.to_owned(),
            production_key: key.to_owned(),
            revision_ref: revision.to_owned(),
        };
        match generation_item_facts(native, &definition) {
            Ok(facts) => Some(facts),
            Err(_) => return Err(Box::new(NpcTradeStep::rejected())),
        }
    } else {
        None
    };
    let request = NpcTradeRequest {
        shopping_bag,
        include_equipped,
        fluid_subtype: if fluid_container {
            offer
                .sub_type
                .and_then(|subtype| u8::try_from(subtype).ok())
        } else {
            None
        },
        full_charges,
        cause: NpcTradeCause {
            npc_key: offer.npc_key,
            catalogue_revision: offer.catalogue_revision,
            offer_index: offer.offer_index,
            side: side_of(offer.side),
            occurrence,
        },
        command: command_ref,
        quantity: offer.quantity,
        unit_price: u64::from(offer.unit_price),
        offer_count: offer.count,
        item,
        transaction_id: id(b"oteryn:npc-trade-transaction:v1"),
        event_id: id(b"oteryn:npc-trade-event:v1"),
        occurred_at_unix_ms: wall_now,
        output_item_instance_ids: [
            id(b"oteryn:npc-trade-output-1:v1"),
            id(b"oteryn:npc-trade-output-2:v1"),
            id(b"oteryn:npc-trade-output-3:v1"),
        ],
        coins,
        backpack,
    };
    let is_hireling = hireling.is_some();
    if is_hireling {
        let (runtime, spells) = admission.host.runtime_with_spell_states().await;
        if fence.game_session_id != session
            || !super::npc_command::host::current_item_actor(&runtime, &spells, actor, fence)
            || admission
                .host
                .npc_conversations()
                .trade_in_extended(
                    admission.host.chat(),
                    &runtime,
                    actor,
                    session,
                    &intent,
                    pinned_index(&runtime, admission.active_generation),
                )
                .is_err()
        {
            return Err(Box::new(NpcTradeStep::rejected()));
        }
    }
    // The transaction rechecks the selected hireling and House under its own
    // source fence; the runtime guard above ends with its block, so it is
    // released before the transaction waits for inventory locks.
    let carlos_sale = crate::durability::quest_state::carlos_trade::is_food_sale(&request);
    let weights = super::npc_command::host::NativeItemWeights(native).for_admission(&admission.0);
    let result = if let Some(selection) = hireling {
        admission
            .root
            .commit_hireling_trade(
                admission.character,
                admission.holder,
                fence,
                request,
                selection,
                sell_all,
                &weights,
            )
            .await
    } else if request.cause.side == npc_trade::NpcTradeSide::Buy {
        let shop_premium = if request.cause.npc_key
            == crate::content::npc_catalogue::quest_shops::ALBINIUS
            && request.item.definition.production_key
                == crate::content::npc_catalogue::quest_shops::BLANK_IMBUEMENT_SCROLL
        {
            let _ = admission.host.session_premium_gate(session).await;
            admission
                .premium_coordinator
                .map(|gate| gate as &dyn crate::durability::bed_regen::BedPremiumGate)
        } else {
            None
        };
        admission
            .root
            .commit_npc_shop_buy(
                admission.character,
                admission.holder,
                fence,
                request,
                &weights,
                yasir_position,
                shop_premium,
                kit_target,
            )
            .await
    } else if let Some(source) = yasir_position {
        admission
            .root
            .commit_yasir_trade(
                admission.character,
                admission.holder,
                fence,
                request,
                source,
                sell_all,
            )
            .await
    } else if sell_all {
        admission
            .root
            .commit_npc_sell_all(admission.character, admission.holder, fence, request)
            .await
    } else {
        admission
            .root
            .commit_npc_trade(admission.character, admission.holder, fence, request)
            .await
    };
    if result.is_ok() {
        // Keep the durable command outcome recoverable if the transport was replaced.
        ingress.record_write(command_ref, WriteState::Committed);
        if is_hireling {
            let (runtime, spells) = admission.host.runtime_with_spell_states().await;
            if !super::npc_command::host::current_item_actor(&runtime, &spells, actor, fence) {
                return Err(Box::new(NpcTradeStep::Unknown));
            }
        }
    } else if matches!(
        result,
        Err(NpcTradeError::Unavailable(
            crate::durability::DurabilityError::CommitOutcomeUnknown
        ))
    ) {
        ingress.record_write(command_ref, WriteState::IssuedUnknown);
    }
    let outcome = match (mode, result) {
        (Mode::Packed, Err(NpcTradeError::InsufficientFunds)) => {
            Err(Box::new(NpcTradeStep::Refused(NpcTradeRefusal::only(
                NpcIntentDisposition::InsufficientFunds,
            ))))
        }
        (Mode::Packed, Err(NpcTradeError::CapacityExceeded | NpcTradeError::DoesNotFit)) => {
            Err(Box::new(NpcTradeStep::Refused(NpcTradeRefusal::only(
                NpcIntentDisposition::InsufficientCapacity,
            ))))
        }
        (Mode::Packed, Err(NpcTradeError::Unavailable(ref error)))
            if error.is_holder_unavailable() =>
        {
            Err(Box::new(NpcTradeStep::Retryable))
        }
        (Mode::Packed, Err(NpcTradeError::Unavailable(_))) => {
            #[cfg(any(test, feature = "test-support"))]
            if FAIL_PACKED_RECONCILIATION.try_with(|()| ()).is_ok() {
                return Err(Box::new(NpcTradeStep::Unknown));
            }
            // A retired holder can only be replenished outside the spell lane.
            // The receipt read is fenced by the same occurrence lock as the write.
            drop(permit);
            let budget =
                super::npc_command::host::AdmissionRetryBudget::for_initial_read(admission.root);
            return loop {
                let receipt = admission
                    .root
                    .read_npc_trade(
                        admission.character,
                        fence.character_id,
                        command_ref,
                        occurrence,
                    )
                    .await;
                match packed_receipt_disposition(receipt, &intent) {
                    Some(NpcIntentDisposition::Ok) => {
                        break Ok(SoldUnits {
                            units: intent.quantity,
                            gold: u64::from(intent.quantity)
                                * u64::from(intent.expected_unit_price),
                        });
                    }
                    Some(NpcIntentDisposition::RateLimited) => {
                        break Err(Box::new(NpcTradeStep::Retryable));
                    }
                    Some(_) => break Err(Box::new(NpcTradeStep::rejected())),
                    None if budget
                        .retries_unavailable(
                            super::npc_command::host::AdmissionRefusal::Unavailable,
                        )
                        .await => {}
                    None => break Err(Box::new(NpcTradeStep::Unknown)),
                }
            };
        }
        (_, result) => step_of(result),
    };
    if carlos_sale && outcome.is_ok() {
        drop(permit);
        super::npc_command::host::without_command_parking(
            admission.host.refresh_quest_session(session, false),
        )
        .await;
    }
    if include_equipped && outcome.is_ok() {
        admission
            .host
            .attack()
            .lock()
            .await
            .forget_weapon(actor, session);
        refresh_sold_equipment(admission, actor, session, fence).await;
    }
    outcome
}

#[cfg(any(test, feature = "test-support"))]
tokio::task_local! {
    pub static EQUIPMENT_SALE_RECEIPT:
        std::sync::Arc<(tokio::sync::Notify, tokio::sync::Notify)>;
}

async fn refresh_sold_equipment<H: NpcHost>(
    admission: &NpcOwner<'_, '_, '_, '_, H>,
    actor: ExactActorRef,
    session: GameSessionId,
    fence: crate::durability::item_transfer::CurrentCharacterItemFence,
) {
    #[cfg(any(test, feature = "test-support"))]
    if let Ok(barrier) = EQUIPMENT_SALE_RECEIPT.try_with(std::sync::Arc::clone) {
        barrier.0.notify_one();
        barrier.1.notified().await;
    }
    let house = admission
        .runtime
        .lock()
        .await
        .house_actor_state(actor, session)
        .is_ok();
    let refresh = super::npc_command::host::without_command_parking(
        admission
            .host
            .refresh_clock_equipment_effects(actor, session, fence, house),
    )
    .await;
    match super::npc_command::host::ClockCheckpointError::classify(refresh) {
        super::npc_command::host::CheckoutOutcome::Acquired(true) => return,
        super::npc_command::host::CheckoutOutcome::Acquired(false)
        | super::npc_command::host::CheckoutOutcome::Busy(_) => {}
        super::npc_command::host::CheckoutOutcome::Failed(error) => error.report(),
    }
    admission.host.mark_equipment_move_refresh(session).await;
}

/// The step of a trade whose backpack could not be read, before anything was written. An invalid
/// stored backpack stays invalid on every retry, so the trade is refused and the connection stays
/// open; any other storage failure keeps the outcome of an unavailable owner.
fn backpack_unread(error: ItemTransferError, mode: Mode) -> NpcTradeStep {
    match error {
        ItemTransferError::Unavailable(
            error @ crate::durability::DurabilityError::InvalidStoredState,
        ) => {
            super::npc_command::host::report_checkout_failure(&error);
            NpcTradeStep::rejected()
        }
        ItemTransferError::Unavailable(error) => {
            super::npc_command::host::flag_checkout(error);
            NpcTradeStep::unavailable(mode)
        }
        _ => NpcTradeStep::rejected(),
    }
}

/// The step of a commit result: any committed outcome is `OK`; a storage failure is unknown; every
/// refusal wrote nothing and is `REJECTED`.
fn step_of(
    result: Result<npc_trade::NpcTradeOutcome, NpcTradeError>,
) -> Result<SoldUnits, Box<NpcTradeStep>> {
    match result {
        Ok(
            npc_trade::NpcTradeOutcome::Committed(trade)
            | npc_trade::NpcTradeOutcome::AlreadyCommitted(trade),
        ) => Ok(SoldUnits {
            units: trade
                .lines
                .iter()
                .filter(|line| line.kind == npc_trade::NpcTradeLineKind::ItemBurn)
                .map(|line| line.quantity_before.saturating_sub(line.quantity_after))
                .sum(),
            gold: trade.total_gold_units,
        }),
        Err(NpcTradeError::Unavailable(error)) => {
            super::npc_command::host::flag_checkout(error);
            Err(Box::new(NpcTradeStep::Unknown))
        }
        Err(refusal) => {
            // The client gets no cause here, so the log keeps it.
            super::npc_command::host::operator_event(&format!(
                "event=npc_trade_refused cause={refusal:?}"
            ));
            Err(Box::new(NpcTradeStep::rejected()))
        }
    }
}

/// The charge count a bought Item is minted with, or `None` when the offer's
/// subtype is not a charge counter of the native Item.
fn decoration_kit(furniture: &TypedDefinitionRef) -> TypedDefinitionRef {
    TypedDefinitionRef {
        family: ITEM_FAMILY.to_owned(),
        production_key: format!(
            "oteryn:item.tibia.i{}",
            crate::domain::hireling::catalogue::DECORATION_KIT_ITEM_ID
        ),
        revision_ref: furniture.revision_ref.clone(),
    }
}

/// The kit that a player gets for each unit of this offer of an ordinary shop. Crystal
/// `201189f8` `src/game/game.cpp:2761-2767` hands over wrappable furniture only as a kit.
pub(super) fn shop_kit(
    side: NpcTradeSide,
    offered: &TypedDefinitionRef,
) -> Option<TypedDefinitionRef> {
    (side == NpcTradeSide::Buy
        && super::npc_command::host::wrappable_furniture(&offered.production_key))
    .then(|| decoration_kit(offered))
}

fn offer_full_charges(
    offer: &super::npc_command::NpcTradeOffer,
    fluid_container: bool,
) -> Option<u16> {
    // The reference catalogue counts the Amulet of Loss's single use as a
    // charge. The death owner consumes the whole item, so the native instance
    // has no mutable charge counter for the shop to initialize or match.
    let death_consumes_item = offer.item_key == TRADE_EXCEPTIONS.death_item
        && offer.sub_type == Some(1)
        && offer.count == 1;
    if fluid_container || death_consumes_item {
        None
    } else {
        offer.sub_type
    }
}

#[cfg(test)]
#[allow(clippy::expect_used, clippy::panic, reason = "test fixtures")]
#[path = "npc_trade_command_tests.rs"]
mod tests;

#[cfg(any(test, feature = "test-support"))]
tokio::task_local! {
    pub static TRADE_BACKPACK_CHECKOUT_PROBE:
        std::cell::Cell<Option<std::sync::Arc<super::npc_command::host::HolderCheckoutProbe>>>;
}
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TradeExceptions<'a> {
    pub traveller: &'a str,
    pub death_item: &'a str,
    pub pouch: u32,
}

// Invalid embedded content is a build defect.
#[allow(clippy::expect_used)]
pub static TRADE_EXCEPTIONS: std::sync::LazyLock<TradeExceptions<'static>> =
    std::sync::LazyLock::new(|| {
        serde_json::from_str(include_str!(
            "../../../../../content/npcs/trade-exceptions.json"
        ))
        .expect("invalid trade-exceptions content")
    });

#[test]
fn loads_trade_exceptions() {
    assert!(TRADE_EXCEPTIONS.pouch > 0);
}
