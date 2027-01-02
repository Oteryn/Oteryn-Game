//! Native USE of a carried coin. The retained source distinguishes this from NPC exchange.

use crate::domain::currency::Coin;
use crate::domain::timed_item::TimedValues;
use crate::durability::DurabilityError;
use crate::durability::coin_exchange::{
    CoinConverter, CoinExchangeFailure, CoinExchangeRequest, MAGIC_CONVERTER_ACTIVE,
    MAGIC_CONVERTER_INACTIVE,
};
use crate::durability::item_mint::TypedDefinitionRef;
use crate::durability::item_timed_state::TimedDefinitionFacts;
use crate::durability::item_transfer::CurrentCharacterItemFence;
use crate::durability::item_use::{ItemUseError, ItemUseInventory};
use crate::foundation::{CommandId, CommandRef, ExactActorRef, GameSessionId};
use crate::gameplay_transport::host::{ItemsHost, ItemsOwner};
use oteryn_gameplay_dispatch_core::gameplay_transport::channel_journal::Unsaved;
use oteryn_gameplay_dispatch_core::gameplay_transport::connection::{UseCommand, UseOutcome};
use oteryn_gameplay_dispatch_core::gameplay_transport::item_ref_admission::NativeItemWeights;
use oteryn_gameplay_dispatch_core::gameplay_transport::item_view::ItemKey;
use oteryn_gameplay_dispatch_core::gameplay_transport::owner_copy::Part;
use oteryn_gameplay_dispatch_core::gameplay_transport::timed_item::ConverterUpgrade;
use oteryn_gameplay_economy::coin_exchange::CoinExchange;
use oteryn_protocol_oteryn::world_object::UseDisposition;
use sha2::{Digest, Sha256};

#[cfg(any(test, feature = "test-support"))]
tokio::task_local! {
    pub static CONVERTER_COMMIT_LANE_BARRIER:
        std::sync::Arc<(tokio::sync::Notify, tokio::sync::Notify)>;
}

pub const GOLD_COIN: &str = Coin::Gold.production_key();

pub const PLATINUM_COIN: &str = Coin::Platinum.production_key();

/// Fingerprint of the carried tree; a refused upgrade is retried only after it changes.
pub fn inventory_revision(inventory: &ItemUseInventory) -> [u8; 16] {
    let mut hash = Sha256::new();
    let main = inventory.backpack.iter().flat_map(|bag| &bag.entries);
    for entry in main.chain(inventory.nested.iter().map(|(_, entry)| entry)) {
        hash.update(entry.item.item_instance_id);
        hash.update(entry.item.quantity.to_be_bytes());
    }
    let digest: [u8; 32] = hash.finalize().into();
    let mut key = [0; 16];
    key.copy_from_slice(&digest[..16]);
    key
}

pub fn converter_facts(definition: &TypedDefinitionRef) -> Option<TimedDefinitionFacts> {
    (is_coin_converter(definition) && definition.family == "Item").then_some(())?;
    Some(TimedDefinitionFacts {
        definition: definition.clone(),
        full: TimedValues::new(Some(CONVERTERS.converter_charges), None).ok()?,
        lit_continuous: false,
    })
}

pub fn not_possible() -> UseOutcome {
    UseOutcome {
        disposition: UseDisposition::NotPossible,
        ..UseOutcome::rejected()
    }
}

pub fn exchange_refusal(failure: CoinExchangeFailure) -> Option<UseOutcome> {
    if failure.retained_item_use
        || (failure.issued
            && !matches!(
                failure.error,
                DurabilityError::CommitRejected | DurabilityError::CommitTransactionTimeout
            ))
    {
        oteryn_gameplay_dispatch_core::gameplay_transport::command_write::record_unresolved();
        return None;
    }
    if !failure.issued {
        oteryn_gameplay_dispatch_core::gameplay_transport::command_write::record_prewrite_read_error(&failure.error);
    }
    Some(UseOutcome::rejected())
}

pub fn is_coin_converter(definition: &TypedDefinitionRef) -> bool {
    is_gold_converter(&definition.production_key)
        || matches!(
            definition.production_key.as_str(),
            MAGIC_CONVERTER_INACTIVE | MAGIC_CONVERTER_ACTIVE
        )
}

impl<H: ItemsHost> ItemsOwner<'_, '_, '_, '_, H> {
    /// Plain use of a coin converter. A gold converter needs a coin target and spends
    /// nothing here; a magic converter switches on or off (magic_gold_converter.lua L10-21).
    pub async fn use_converter_item(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        item: ItemKey,
    ) -> Option<Option<UseOutcome>> {
        let ItemKey::Instance(id) = item else {
            return None;
        };
        let fence = command.item_fence?;
        if oteryn_gameplay_dispatch_core::gameplay_transport::use_admission::rules_out(
            command,
            Some(item),
            is_coin_converter,
        ) {
            return None;
        }
        let backpack = self
            .root
            .read_character_backpack(self.character, fence.character_id)
            .await
            .ok()??;
        let entry = backpack
            .entries
            .iter()
            .find(|entry| entry.item.item_instance_id == id)?;
        match entry.item.definition.production_key.as_str() {
            key if is_gold_converter(key) => Some(Some(not_possible())),
            MAGIC_CONVERTER_INACTIVE | MAGIC_CONVERTER_ACTIVE => {
                Some(self.toggle_magic_converter(actor, command, id).await)
            }
            _ => None,
        }
    }

    pub async fn toggle_magic_converter(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        converter: [u8; 16],
    ) -> Option<UseOutcome> {
        let fence = command.item_fence?;
        let native = self.active_generation?.native_gameplay()?;
        let index = native.item_index()?;
        let pinned = |key: &str| {
            let definition = TypedDefinitionRef {
                family: "Item".into(),
                production_key: key.into(),
                revision_ref: index.revision(key)?.into(),
            };
            converter_facts(&definition)
        };
        let (inactive, active) = (
            pinned(MAGIC_CONVERTER_INACTIVE)?,
            pinned(MAGIC_CONVERTER_ACTIVE)?,
        );
        {
            let runtime = self.runtime.lock().await;
            let states = self.states.spell_states.lock().await;
            if states.is_dead(actor) || !states.spell_idle(&runtime, actor, command.game_session_id)
            {
                return Some(UseOutcome::rejected());
            }
        }
        if !self
            .states
            .player_trades
            .physical(command.game_session_id, Some(converter))
        {
            return Some(UseOutcome::rejected());
        }
        let permit = match self.host.try_spell_lane_permit().await.checkout_outcome() {
            crate::durability::CheckoutOutcome::Acquired(permit) => permit,
            crate::durability::CheckoutOutcome::Busy(busy) => {
                oteryn_gameplay_dispatch_core::gameplay_transport::park_command(busy);
                return None;
            }
            crate::durability::CheckoutOutcome::Failed(error) => {
                oteryn_gameplay_dispatch_core::gameplay_transport::report_checkout_failure(&error);
                return Some(UseOutcome::rejected());
            }
        };
        let transaction =
            oteryn_gameplay_dispatch_core::gameplay_transport::npc_trade_command::derived(
                b"oteryn:magic-converter-toggle:v1",
                command.game_session_id,
                command.command_id,
            );
        self.mark_use_receipt(
            command,
            Some(oteryn_gameplay_dispatch_core::gameplay_transport::session_ingress::pending_use::UseReceipt::MagicConverter {
                transaction,
                converter,
            }),
        );
        match self
            .root
            .toggle_magic_converter(
                &permit,
                self.character,
                self.holder,
                fence,
                transaction,
                converter,
                &inactive,
                &active,
            )
            .await
        {
            Ok(Some(on)) => {
                let mut active = self.states.timed_items.magic_converters.lock().await;
                if on {
                    active.entry(command.game_session_id).or_insert_with(|| {
                        oteryn_gameplay_dispatch_core::gameplay_transport::timed_item::MagicConverterClock {
                            nonce: transaction,
                            serial: 0,
                            refused: None,
                            pending: None,
                        }
                    });
                } else {
                    active.remove(&command.game_session_id);
                }
                Some(UseOutcome {
                    disposition: UseDisposition::Committed,
                    ..UseOutcome::rejected()
                })
            }
            Ok(None) => Some(not_possible()),
            Err(DurabilityError::CommitRejected | DurabilityError::CommitTransactionTimeout) => {
                Some(UseOutcome::rejected())
            }
            Err(DurabilityError::CommitOutcomeUnknown) => {
                // Keep the exact toggle receipt binding for recovery. Retrying the
                // intent as a fresh toggle could reverse the committed operation.
                oteryn_gameplay_dispatch_core::gameplay_transport::command_write::record_unresolved(
                );
                None
            }
            Err(_) => None,
        }
    }

    /// Owner tick for one switched-on session: upgrade the first carried 100-stack of gold or
    /// platinum and spend one charge (magic_gold_converter.lua L23-55). The caller holds the
    /// spell lane. Returns false when the session no longer carries an active converter.
    pub async fn tick_magic_converter(&self, session: GameSessionId) -> bool {
        let Ok(Some(fence)) = self.current_quest_fence(session).await else {
            return true;
        };
        let Some(native) = self.active_generation.and_then(|a| a.native_gameplay()) else {
            return true;
        };
        let fence = fence.item_fence();
        let pending = {
            let clocks = self.states.timed_items.magic_converters.lock().await;
            clocks.get(&session).and_then(|clock| clock.pending.clone())
        };
        let (upgrade, revision) = match pending {
            Some(upgrade) => (upgrade, None),
            None => match self.next_converter_upgrade(fence).await {
                Ok(Some((upgrade, revision))) => (upgrade, Some(revision)),
                Ok(None) => return true,
                Err(()) => return false,
            },
        };
        let settled = {
            let clocks = self.states.timed_items.magic_converters.lock().await;
            clocks.get(&session).is_none_or(|clock| {
                revision.is_some_and(|revision| clock.refused == Some((upgrade.source, revision)))
            })
        };
        if settled {
            return true;
        }
        // No command of the player starts this write. What memory knows of the carried coins is
        // older than the store once it commits, and newer while a move waits for its save: the
        // next tick tries again then.
        let Some(writing) =
            self.states
                .server_item_write(session, Part::Quiver, Unsaved::RefuseAny)
        else {
            return true;
        };
        let (nonce, serial) = {
            let mut clocks = self.states.timed_items.magic_converters.lock().await;
            let Some(clock) = clocks.get_mut(&session) else {
                writing.never_ran();
                return true;
            };
            // Noted before the write: a lost answer leaves the request to resume.
            clock.pending = Some(upgrade.clone());
            (clock.nonce, clock.serial)
        };
        let mut hash = Sha256::new();
        hash.update(b"oteryn:magic-converter-clock:v1");
        hash.update(session.as_bytes());
        hash.update(self.holder.fact().registration_revision().to_be_bytes());
        hash.update(fence.connection_generation.get().to_be_bytes());
        hash.update(nonce);
        hash.update(serial.to_be_bytes());
        let digest: [u8; 32] = hash.finalize().into();
        let mut raw = [0; 8];
        raw.copy_from_slice(&digest[..8]);
        // The high bit keeps owner ticks apart from client command sequences.
        let Ok(command_id) = CommandId::new(u64::from_be_bytes(raw) | 1 << 63) else {
            return true;
        };
        let coins = {
            let runtime = self.runtime.lock().await;
            oteryn_gameplay_dispatch_core::gameplay_transport::npc_command::bank_coin_definitions(
                self, &runtime,
            )
            .map(|(a, b, c)| [a, b, c])
        };
        let Some(permit) = self.host.optional_spell_lane_permit().await else {
            writing.never_ran();
            return true;
        };
        let ConverterUpgrade {
            source,
            exchange,
            converter,
            facts,
        } = upgrade;
        let request = CoinExchangeRequest {
            exchange,
            amount: 1,
            npc_identity: source,
            npc_generation: 1,
            npc_key: "item-use".into(),
            catalogue_revision: 1,
            conversation_revision: 1,
        };
        let result = self
            .root
            .exchange_carried_coins(
                &permit,
                self.character,
                self.holder,
                fence,
                CommandRef::new(session, command_id),
                Some(request),
                Some(source),
                Some(&NativeItemWeights(native).for_admission(&self.0)),
                coins,
                Some((CoinConverter::Magic(converter), facts)),
            )
            .await;
        // Before the session is told: its picture must not come from the older copy.
        match &result {
            Ok(Some(receipt)) if !receipt.changed => writing.never_ran(),
            _ => drop(writing),
        }
        // An ambiguous result keeps its serial, so the next tick resumes the same receipt.
        if let Ok(Some(receipt)) = result {
            if receipt.changed {
                // No command answers for this tick, so the session shows the new coins itself.
                self.states.tutorial_sessions.inventory_changed(session);
            }
            let mut clocks = self.states.timed_items.magic_converters.lock().await;
            if let Some(clock) = clocks.get_mut(&session) {
                clock.serial = clock.serial.wrapping_add(1);
                clock.pending = None;
                clock.refused = revision
                    .filter(|_| !receipt.changed)
                    .map(|revision| (source, revision));
            }
        }
        true
    }

    /// The first carried 100-stack a switched-on converter upgrades, with the inventory revision
    /// it was found in. `Ok(None)` where there is none or the read failed, `Err` where the player
    /// carries no active converter.
    pub async fn next_converter_upgrade(
        &self,
        fence: CurrentCharacterItemFence,
    ) -> Result<Option<(ConverterUpgrade, [u8; 16])>, ()> {
        let Ok(inventory) = self
            .root
            .read_item_use_inventory(self.character, self.holder, fence)
            .await
        else {
            return Ok(None);
        };
        let main = inventory.backpack.iter().flat_map(|bag| &bag.entries);
        let converter = main
            .clone()
            .find(|entry| entry.item.definition.production_key == MAGIC_CONVERTER_ACTIVE)
            .ok_or(())?;
        let facts = converter_facts(&converter.item.definition).ok_or(())?;
        let source = main
            .chain(inventory.nested.iter().map(|(_, entry)| entry))
            .find_map(|entry| {
                let exchange = match entry.item.definition.production_key.as_str() {
                    GOLD_COIN => CoinExchange::GoldToPlatinum,
                    PLATINUM_COIN => CoinExchange::PlatinumToCrystal,
                    _ => return None,
                };
                (entry.item.quantity == 100).then_some((entry.item.item_instance_id, exchange))
            });
        Ok(source.map(|(source, exchange)| {
            let upgrade = ConverterUpgrade {
                source,
                exchange,
                converter: converter.item.item_instance_id,
                facts,
            };
            (upgrade, inventory_revision(&inventory))
        }))
    }

    pub async fn use_gold_converter(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        converter: ItemKey,
        coin_item: ItemKey,
    ) -> Option<Result<UseOutcome, ()>> {
        let (ItemKey::Instance(converter), ItemKey::Instance(coin_item)) = (converter, coin_item)
        else {
            return None;
        };
        let fence = command.item_fence?;
        if oteryn_gameplay_dispatch_core::gameplay_transport::use_admission::rules_out(
            command,
            Some(ItemKey::Instance(converter)),
            is_coin_converter,
        ) {
            return None;
        }
        let native = self.active_generation?.native_gameplay()?;
        let inventory = self.use_inventory(fence).await.ok()?;
        let entries = inventory
            .backpack
            .iter()
            .flat_map(|bag| &bag.entries)
            .chain(inventory.nested.iter().map(|(_, e)| e));
        let mut converter_definition = None;
        let mut target = None;
        for entry in entries {
            if entry.item.item_instance_id == converter {
                converter_definition = Some(entry.item.definition.clone());
            }
            if entry.item.item_instance_id == coin_item {
                target = Some((
                    Coin::from_production_key(&entry.item.definition.production_key)?,
                    entry.item.quantity,
                ));
            }
        }
        let magic = matches!(
            converter_definition
                .as_ref()
                .map(|d| d.production_key.as_str()),
            Some(MAGIC_CONVERTER_INACTIVE | MAGIC_CONVERTER_ACTIVE)
        );
        if !magic {
            // Read the retained command before inspecting the possibly retired coin or
            // (spent temporary) converter; facts are read only by a still-pending receipt.
            let definition = match converter_definition.clone() {
                Some(definition) => definition,
                None => TypedDefinitionRef {
                    family: "Item".into(),
                    production_key: CONVERTERS.gold_converter.into(),
                    revision_ref: native
                        .item_index()?
                        .revision(CONVERTERS.gold_converter)?
                        .into(),
                },
            };
            let facts = converter_facts(&definition)?;
            let permit = self.host.optional_spell_lane_permit().await?;
            let coins = {
                let runtime = self.runtime.lock().await;
                oteryn_gameplay_dispatch_core::gameplay_transport::npc_command::bank_coin_definitions(self, &runtime).map(|(a, b, c)| [a, b, c])
            };
            let reference = CommandRef::new(
                command.game_session_id,
                CommandId::new(command.command_id).ok()?,
            );
            if !self.bind_use_receipt_owner(command, Some(oteryn_gameplay_dispatch_core::gameplay_transport::session_ingress::pending_use::UseReceipt::Coin))
            {
                return Some(Err(()));
            }
            match self
                .root
                .exchange_carried_coins(
                    &permit,
                    self.character,
                    self.holder,
                    fence,
                    reference,
                    None,
                    Some(coin_item),
                    Some(&NativeItemWeights(native).for_admission(&self.0)),
                    coins,
                    Some((CoinConverter::Gold(converter), facts)),
                )
                .await
            {
                Ok(Some(receipt)) => {
                    return Some(Ok(UseOutcome {
                        disposition: if receipt.changed {
                            UseDisposition::Committed
                        } else {
                            UseDisposition::NotPossible
                        },
                        ..UseOutcome::rejected()
                    }));
                }
                Ok(None) => {}
                Err(error) => return Some(exchange_refusal(error).ok_or(())),
            }
        }
        let converter_definition = converter_definition?;
        // Canary magic_gold_converter.lua L10-21: using it on anything only switches it.
        let tool = match converter_definition.production_key.as_str() {
            key if is_gold_converter(key) => CoinConverter::Gold(converter),
            MAGIC_CONVERTER_INACTIVE | MAGIC_CONVERTER_ACTIVE => {
                return Some(
                    self.toggle_magic_converter(actor, command, converter)
                        .await
                        .ok_or(()),
                );
            }
            _ => return None,
        };
        let facts = converter_facts(&converter_definition)?;
        let (coin, quantity) = target?;
        let exchange = match (coin, quantity, tool) {
            (Coin::Gold, 100, _) => CoinExchange::GoldToPlatinum,
            (Coin::Platinum, 100, _) => CoinExchange::PlatinumToCrystal,
            (Coin::Platinum, _, CoinConverter::Gold(_)) if quantity > 0 => {
                CoinExchange::PlatinumToGold
            }
            (Coin::Crystal, _, CoinConverter::Gold(_)) if quantity > 0 => {
                CoinExchange::CrystalToPlatinum
            }
            _ => {
                return Some(Ok(UseOutcome {
                    disposition: UseDisposition::NotPossible,
                    ..UseOutcome::rejected()
                }));
            }
        };
        #[cfg(any(test, feature = "test-support"))]
        if let Ok(barrier) = CONVERTER_COMMIT_LANE_BARRIER.try_with(std::sync::Arc::clone) {
            barrier.0.notify_one();
            barrier.1.notified().await;
        }
        // Checkpoint savers hold the spell lane before taking runtime.
        let permit = self.host.optional_spell_lane_permit().await?;
        let runtime = self.runtime.lock().await;
        {
            let states = self.states.spell_states.lock().await;
            if states.is_dead(actor) || !states.spell_idle(&runtime, actor, command.game_session_id)
            {
                return Some(Ok(UseOutcome::rejected()));
            }
        }
        let content = NativeItemWeights(native).for_admission(&self.0);
        let coins =
            oteryn_gameplay_dispatch_core::gameplay_transport::npc_command::bank_coin_definitions(
                self, &runtime,
            )
            .map(|(a, b, c)| [a, b, c]);
        let request = CoinExchangeRequest {
            exchange,
            amount: 1,
            npc_identity: coin_item,
            npc_generation: 1,
            npc_key: "item-use".into(),
            catalogue_revision: 1,
            conversation_revision: 1,
        };
        let reference = CommandRef::new(
            command.game_session_id,
            CommandId::new(command.command_id).ok()?,
        );
        if !self.bind_use_receipt_owner(command, Some(oteryn_gameplay_dispatch_core::gameplay_transport::session_ingress::pending_use::UseReceipt::Coin)) {
            return Some(Err(()));
        }
        match self
            .root
            .exchange_carried_coins(
                &permit,
                self.character,
                self.holder,
                fence,
                reference,
                Some(request),
                Some(coin_item),
                Some(&content),
                coins,
                Some((tool, facts)),
            )
            .await
        {
            Ok(Some(receipt)) => Some(Ok(UseOutcome {
                disposition: if receipt.changed {
                    UseDisposition::Committed
                } else {
                    UseDisposition::NotPossible
                },
                ..UseOutcome::rejected()
            })),
            Err(error) => Some(exchange_refusal(error).ok_or(())),
            Ok(None) => Some(Err(())),
        }
    }

    pub async fn recover_coin_use(
        &self,
        permit: &crate::durability::spell_owner_commit::SpellLanePermit,
        fence: crate::durability::item_transfer::CurrentCharacterItemFence,
        reference: CommandRef,
    ) -> Option<UseDisposition> {
        use crate::durability::coin_exchange::CoinUseReceipt;

        let receipt = self
            .root
            .read_coin_use_receipt(self.character, fence, reference)
            .await
            .ok()?;
        let changed = match receipt {
            None => return Some(UseDisposition::Rejected),
            Some(CoinUseReceipt::Finalized(changed)) => changed,
            // Acceptance commits before conversion for plain coin USE as well.
            Some(CoinUseReceipt::Pending { source, converter }) => {
                let native = self.active_generation?.native_gameplay()?;
                let converter = match converter {
                    None => None,
                    Some(tool @ CoinConverter::Gold(id)) => {
                        let inventory = self
                            .root
                            .read_item_use_inventory(self.character, self.holder, fence)
                            .await
                            .ok()?;
                        let definition = inventory
                            .backpack
                            .iter()
                            .flat_map(|bag| &bag.entries)
                            .find(|entry| entry.item.item_instance_id == id)
                            .map(|entry| entry.item.definition.clone());
                        let definition = match definition {
                            Some(definition) => definition,
                            None => TypedDefinitionRef {
                                family: "Item".into(),
                                production_key: CONVERTERS.gold_converter.into(),
                                revision_ref: native
                                    .item_index()?
                                    .revision(CONVERTERS.gold_converter)?
                                    .into(),
                            },
                        };
                        Some((tool, converter_facts(&definition)?))
                    }
                    Some(CoinConverter::Magic(_)) => return None,
                };
                let content = NativeItemWeights(native).for_admission(&self.0);
                let coins = {
                    let runtime = self.runtime.lock().await;
                    oteryn_gameplay_dispatch_core::gameplay_transport::npc_command::bank_coin_definitions(self, &runtime)
                        .map(|(gold, platinum, crystal)| [gold, platinum, crystal])
                };
                self.root
                    .exchange_carried_coins(
                        permit,
                        self.character,
                        self.holder,
                        fence,
                        reference,
                        None,
                        Some(source),
                        Some(&content),
                        coins,
                        converter,
                    )
                    .await
                    .ok()??
                    .changed
            }
        };
        Some(if changed {
            UseDisposition::Committed
        } else {
            UseDisposition::NotPossible
        })
    }

    pub async fn use_coin(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        item: ItemKey,
        replay_only: bool,
    ) -> Option<Option<UseOutcome>> {
        let ItemKey::Instance(id) = item else {
            return None;
        };
        let fence = command.item_fence?;
        let native = self.active_generation?.native_gameplay()?;
        if oteryn_gameplay_dispatch_core::gameplay_transport::use_admission::rules_out(
            command,
            Some(item),
            |definition| Coin::from_production_key(&definition.production_key).is_some(),
        ) {
            return None;
        }
        let command_id = CommandId::new(command.command_id).ok()?;
        let reference = CommandRef::new(command.game_session_id, command_id);
        self.states
            .command_ingress
            .set_use_receipt(reference, Some(oteryn_gameplay_dispatch_core::gameplay_transport::session_ingress::pending_use::UseReceipt::Coin));
        let Some(permit) = self.host.optional_spell_lane_permit().await else {
            return Some(None);
        };
        let content = NativeItemWeights(native).for_admission(&self.0);
        let outcome = |changed| {
            Some(Some(UseOutcome {
                disposition: if changed {
                    UseDisposition::Committed
                } else {
                    UseDisposition::NotPossible
                },
                ..UseOutcome::rejected()
            }))
        };
        let coins = {
            let runtime = self.runtime.lock().await;
            oteryn_gameplay_dispatch_core::gameplay_transport::npc_command::bank_coin_definitions(
                self, &runtime,
            )
            .map(|(gold, platinum, crystal)| [gold, platinum, crystal])
        };
        // Read the retained command before inspecting the possibly retired input stack.
        match self
            .root
            .exchange_carried_coins(
                &permit,
                self.character,
                self.holder,
                fence,
                reference,
                None,
                Some(id),
                Some(&content),
                coins,
                None,
            )
            .await
        {
            Ok(Some(receipt)) => return outcome(receipt.changed),
            Ok(None) if replay_only => {
                self.states.command_ingress.set_use_receipt(reference, None);
                return None;
            }
            Ok(None) => {}
            Err(error) => {
                if !error.issued && !error.retained_item_use {
                    self.states.command_ingress.set_use_receipt(reference, None);
                }
                return Some(exchange_refusal(error));
            }
        }
        // A carried non-coin is not ours, whatever its fence; its own owner refuses it.
        if let Ok(Some(backpack)) = self
            .root
            .read_character_backpack(self.character, fence.character_id)
            .await
            && backpack.entries.iter().any(|entry| {
                entry.item.item_instance_id == id
                    && Coin::from_production_key(&entry.item.definition.production_key).is_none()
            })
        {
            self.states.command_ingress.set_use_receipt(reference, None);
            return None;
        }
        let inventory = match self.use_inventory(fence).await {
            Ok(inventory) => inventory,
            Err(ItemUseError::AuthorityRejected) => {
                // A failed live fence is distinct from a known conversion refusal.
                self.states.command_ingress.set_use_receipt(reference, None);
                return Some(None);
            }
            Err(ItemUseError::Unavailable(error)) => {
                // Nothing was issued: a busy holder parks the USE and it runs again.
                self.states.command_ingress.set_use_receipt(reference, None);
                oteryn_gameplay_dispatch_core::gameplay_transport::command_write::record_prewrite_read_error(&error);
                return Some(Some(UseOutcome::rejected()));
            }
            Err(_) => {
                self.states.command_ingress.set_use_receipt(reference, None);
                oteryn_gameplay_dispatch_core::gameplay_transport::command_write::record_read_failed();
                return Some(Some(UseOutcome::rejected()));
            }
        };
        let coin = inventory
            .backpack
            .iter()
            .flat_map(|bag| &bag.entries)
            .chain(inventory.nested.iter().map(|(_, entry)| entry))
            .find(|e| e.item.item_instance_id == id)
            .and_then(|entry| {
                Coin::from_production_key(&entry.item.definition.production_key)
                    .map(|coin| (coin, entry.item.quantity))
            });
        let Some((coin, quantity)) = coin else {
            self.states.command_ingress.set_use_receipt(reference, None);
            return None;
        };
        let exchange = match (coin, quantity) {
            (Coin::Gold, _) => CoinExchange::GoldToPlatinum,
            (Coin::Platinum, 100) => CoinExchange::PlatinumToCrystal,
            (Coin::Platinum, _) => CoinExchange::PlatinumToGold,
            (Coin::Crystal, _) => CoinExchange::CrystalToPlatinum,
        };
        let runtime = self.runtime.lock().await;
        {
            let states = self.states.spell_states.lock().await;
            if states.is_dead(actor) || !states.spell_idle(&runtime, actor, command.game_session_id)
            {
                return outcome(false);
            }
        }
        if !self
            .states
            .player_trades
            .physical(command.game_session_id, Some(id))
        {
            return outcome(false);
        }
        let coins =
            oteryn_gameplay_dispatch_core::gameplay_transport::npc_command::bank_coin_definitions(
                self, &runtime,
            )
            .map(|(gold, platinum, crystal)| [gold, platinum, crystal]);
        drop(runtime);
        // These legacy columns are inert for item origin; 0336 constrains their sentinel shape.
        let request = CoinExchangeRequest {
            exchange,
            amount: 1,
            npc_identity: id,
            npc_generation: 1,
            npc_key: "item-use".into(),
            catalogue_revision: 1,
            conversation_revision: 1,
        };
        match self
            .root
            .exchange_carried_coins(
                &permit,
                self.character,
                self.holder,
                fence,
                reference,
                Some(request),
                Some(id),
                Some(&content),
                coins,
                None,
            )
            .await
        {
            Ok(Some(receipt)) => outcome(receipt.changed),
            Err(error) => Some(exchange_refusal(error)),
            Ok(None) => Some(None),
        }
    }
}

pub fn is_gold_converter(key: &str) -> bool {
    key == CONVERTERS.gold_converter || key == CONVERTERS.temporary_gold_converter
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ConvertersContent {
    pub gold_converter: &'static str,
    pub temporary_gold_converter: &'static str,
    pub converter_charges: u32,
}

// Invalid embedded content is a build defect.
#[allow(clippy::expect_used)]
pub static CONVERTERS: std::sync::LazyLock<ConvertersContent> = std::sync::LazyLock::new(|| {
    let content: ConvertersContent = serde_json::from_str(include_str!(
        "../../../../../content/items/coin-converters.json"
    ))
    .expect("invalid items/coin-converters content");
    assert!(content.converter_charges > 0);
    content
});

#[test]
pub fn load_converters_content() {
    assert_ne!(
        CONVERTERS.gold_converter,
        CONVERTERS.temporary_gold_converter
    );
}
