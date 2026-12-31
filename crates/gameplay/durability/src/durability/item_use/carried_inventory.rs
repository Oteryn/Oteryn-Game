//! Fenced carried inventory snapshot and item-use PREPARE plans (BAGS-0 §8).

use super::super::character_equipment::{
    EquipmentError, EquipmentSnapshot, lock_equipment_content, observe_channel_equipment,
    read_current_equipment_snapshot_in_transaction,
};
use super::super::character_progression::observe_item_only_fence;
use super::super::db::{begin_semantic_transaction, commit_semantic_read};
use super::super::item_loop_move::{ITEM_LOOP_DEPTH_MAX, ITEM_LOOP_TREE_ITEMS_MAX};
use super::super::item_transfer::{CharacterBackpack, InventoryItem};
use super::super::torch_lifecycle::{self, TorchTime};
use super::*;
use crate::durability::db::pass_locks::PassKeys;
use oteryn_gameplay_items::hotkey_search::{HotkeyRefusal, first_source};

/// BAGS-0 §8 fallback until a complete runtime inventory projection exists. One fenced read
/// includes closed bags; entries keep their parent and display ordinal. No partial tree is usable.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ItemUseInventory {
    pub content_revision: String,
    pub ruleset_revision: String,
    pub equipment: Vec<InventoryItem>,
    pub backpack: Option<CharacterBackpack>,
    pub nested: Vec<([u8; 16], BackpackEntry)>,
    /// Immutable key action ids for carried instances, read in the same fenced snapshot.
    pub keys: Vec<([u8; 16], u16)>,
    /// I10a: the fluid sub-type of each carried container that holds one (migration 0560).
    pub fluids: std::collections::BTreeMap<[u8; 16], u8>,
    /// The items with a binding (`game_item_bindings`). Their transactions refuse some moves.
    pub bound: std::collections::BTreeSet<[u8; 16]>,
    /// The items on which a clock of the database runs, or whose clock it does not know. The
    /// database moves them by rules of its own and refuses a plain move.
    pub timed: std::collections::BTreeSet<[u8; 16]>,
    /// What each torch in the main backpack itself has left. A torch without one is not known.
    pub torches: std::collections::BTreeMap<[u8; 16], TorchTime>,
}

/// What the owners of one USE ask before any of them prepares a write.
#[derive(Debug, Clone, Copy)]
pub struct UseQuestion {
    pub command: crate::foundation::CommandRef,
    /// The used item instance, if the USE names one.
    pub source: Option<[u8; 16]>,
    /// The transaction a timed-item USE of this command would have.
    pub timed_transaction: [u8; 16],
}

/// One answer for every owner of a USE, taken at one cut of the Character.
#[derive(Debug, Clone)]
pub struct UseAdmission {
    pub inventory: ItemUseInventory,
    /// Some owner of a carried USE has a receipt of this command. False proves that none has.
    pub answered_before: bool,
    /// The used item is a torch, wherever it lies.
    pub torch: bool,
}

impl ItemUseInventory {
    /// The definition of the carried or worn `item`.
    pub fn definition_of(
        &self,
        item: [u8; 16],
    ) -> Option<&super::super::item_mint::TypedDefinitionRef> {
        self.backpack
            .iter()
            .flat_map(|bag| bag.entries.iter().map(|entry| &entry.item))
            .chain(self.nested.iter().map(|(_, entry)| &entry.item))
            .chain(self.equipment.iter())
            .find(|held| held.item_instance_id == item)
            .map(|held| &held.definition)
    }

    /// Whether this snapshot names `item`. It names nothing that lies in a quiver.
    pub fn holds(&self, item: [u8; 16]) -> bool {
        let is = |held: &InventoryItem| held.item_instance_id == item;
        self.equipment.iter().any(is)
            || self.backpack.as_ref().is_some_and(|bag| {
                is(&bag.backpack) || bag.entries.iter().any(|entry| is(&entry.item))
            })
            || self.nested.iter().any(|(_, entry)| is(&entry.item))
    }

    /// Preserve the complete metadata consumed by the native backpack observer.
    pub fn into_backpack(self) -> Option<CharacterBackpack> {
        let mut backpack = self.backpack?;
        backpack.fluids = self.fluids;
        Some(backpack)
    }

    /// A clock of the database runs on the item, or a torch burns that is lit and not saved yet.
    pub fn clock_runs(&self, item: &[u8; 16]) -> bool {
        self.timed.contains(item) || matches!(self.torches.get(item), Some(TorchTime::Burns { .. }))
    }

    /// Returns the immutable action id only when the instance is in this fenced carried tree.
    pub fn key_action(&self, instance: [u8; 16]) -> Option<u16> {
        self.keys
            .iter()
            .find_map(|(item, number)| (*item == instance).then_some(*number))
    }

    /// ITEM-USE-0 §11: reserve a compatible main-backpack stack, a fresh main entry, or a
    /// missing flask. Retiring a nested source never frees a main entry. This PREPARE plan
    /// grants no authority: the fenced writer checks it again under the item and owner locks.
    pub fn plan_flask(
        &self,
        source: &BackpackEntry,
        definition: TypedDefinitionRef,
        fresh_id: impl FnOnce() -> Option<[u8; 16]>,
    ) -> Result<ItemUseFlaskPlan> {
        if self.backpack.is_none() {
            return Err(ItemUseError::StaleState);
        }
        self.plan_flask_for_item(&source.item, definition, fresh_id)
    }

    pub fn plan_flask_for_item(
        &self,
        source: &InventoryItem,
        definition: TypedDefinitionRef,
        fresh_id: impl FnOnce() -> Option<[u8; 16]>,
    ) -> Result<ItemUseFlaskPlan> {
        let Some(backpack) = &self.backpack else {
            return Ok(ItemUseFlaskPlan::Missing);
        };
        let entries = &backpack.entries;
        if let Some(stack) = entries.iter().find(|entry| {
            entry.item.definition == definition
                && entry.item.quantity < GAMEITEM01_STACK_QUANTITY_MAX
        }) {
            return Ok(ItemUseFlaskPlan::Stack {
                item_instance_id: stack.item.item_instance_id,
                definition,
                quantity_before: stack.item.quantity,
            });
        }
        let retiring = usize::from(
            source.quantity == 1
                && entries
                    .iter()
                    .any(|entry| entry.item.item_instance_id == source.item_instance_id),
        );
        let count = entries
            .len()
            .checked_add(1)
            .and_then(|n| n.checked_sub(retiring))
            .and_then(|n| u32::try_from(n).ok())
            .ok_or(ItemUseError::InvalidInput)?;
        if count > GAMEITEM01_CONTAINER_ENTRIES_MAX {
            return Ok(ItemUseFlaskPlan::Missing);
        }
        let placement_ordinal = entries
            .iter()
            .map(|entry| entry.placement_ordinal)
            .max()
            .unwrap_or(0)
            .checked_add(1)
            .ok_or(ItemUseError::InvalidInput)?;
        let item_instance_id = fresh_id().ok_or(ItemUseError::InvalidInput)?;
        Ok(ItemUseFlaskPlan::New {
            item_instance_id,
            definition,
            placement_ordinal,
        })
    }

    /// An equipped lantern toggles in place. Keep the complete search bound and
    /// reservation order even if a second lantern is present in a container.
    pub fn first_novelty_source(
        &self,
        wanted: &TypedDefinitionRef,
        reserved: &[[u8; 16]],
    ) -> std::result::Result<[u8; 16], HotkeyRefusal> {
        match self.first_unreserved(wanted, reserved) {
            Err(HotkeyRefusal::EquipmentSource)
                if oteryn_gameplay_items::novelty_items::is_ghostsilver_lantern(
                    &wanted.production_key,
                ) =>
            {
                self.equipment
                    .iter()
                    .find(|item| {
                        item.definition == *wanted && !reserved.contains(&item.item_instance_id)
                    })
                    .map(|item| item.item_instance_id)
                    .ok_or(HotkeyRefusal::EquipmentSource)
            }
            result => result,
        }
    }

    /// BAGS-0 §8: search this complete fenced snapshot in wire/display order, including
    /// closed bags. The pure items rule owns ordering, reservation skips and the whole-input
    /// bound; an equipment match refuses without falling through to a later stack.
    pub fn first_unreserved(
        &self,
        wanted: &TypedDefinitionRef,
        reserved: &[[u8; 16]],
    ) -> std::result::Result<[u8; 16], HotkeyRefusal> {
        let (item, equipped) = self.first_use_source(wanted, reserved)?;
        if equipped {
            Err(HotkeyRefusal::EquipmentSource)
        } else {
            Ok(item.item_instance_id)
        }
    }

    /// Simple consumable USE admits the exact equipped match through its custody writer.
    pub fn first_use_source(
        &self,
        wanted: &TypedDefinitionRef,
        reserved: &[[u8; 16]],
    ) -> std::result::Result<(&InventoryItem, bool), HotkeyRefusal> {
        first_source(
            self.equipment.iter(),
            self.backpack
                .iter()
                .flat_map(|bag| &bag.entries)
                .map(|entry| &entry.item),
            |item| {
                self.nested
                    .iter()
                    .filter(|(parent, _)| *parent == item.item_instance_id)
                    .map(|(_, entry)| &entry.item)
                    .collect()
            },
            |item| &item.definition,
            wanted,
            |item| reserved.contains(&item.item_instance_id),
        )
    }
}

impl DurabilityRoot {
    /// Read the complete carried tree and equipment in one bounded snapshot under the current
    /// item fence. The Character root lock serializes tree changes, including closed bags.
    pub async fn read_item_use_inventory(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        node: &NodeIncarnationProof,
        fence: CurrentCharacterItemFence,
    ) -> Result<ItemUseInventory> {
        use super::super::CheckoutOutcome;
        match self
            .checkout_item_use_inventory(authority, node, fence)
            .await
            .checkout_outcome()
        {
            CheckoutOutcome::Acquired(inventory) => Ok(inventory),
            CheckoutOutcome::Busy(busy) => {
                Err(ItemUseError::Unavailable(DurabilityError::HolderBusy(busy)))
            }
            CheckoutOutcome::Failed(error) => Err(error),
        }
    }

    pub async fn checkout_item_use_inventory(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        node: &NodeIncarnationProof,
        fence: CurrentCharacterItemFence,
    ) -> super::super::CheckoutResult<ItemUseInventory, ItemUseError> {
        use super::super::{CheckoutOutcome, CheckoutResult};
        let result = self
            .checkout_initial_carried_view(authority, node, fence, None)
            .await;
        CheckoutResult::from_outcome(match result.checkout_outcome() {
            CheckoutOutcome::Acquired((inventory, _)) => CheckoutOutcome::Acquired(inventory),
            CheckoutOutcome::Busy(busy) => CheckoutOutcome::Busy(busy),
            CheckoutOutcome::Failed(error) => CheckoutOutcome::Failed(error),
        })
    }

    /// The first read of a carried USE, for all of its owners. It answers whether any of them has a
    /// receipt of the command and reads the carried tree in the same transaction, so a command
    /// that was not answered before needs no receipt read and no second inventory read. The
    /// Character root lock makes it wait for a write of the same command still in flight.
    ///
    /// The receipt question is wider than that of each owner: a row of any of them sends the USE
    /// to the owners' own receipt reads, which compare the original intent.
    pub async fn read_use_admission(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        node: &NodeIncarnationProof,
        fence: CurrentCharacterItemFence,
        question: UseQuestion,
    ) -> Result<UseAdmission> {
        if question.command.game_session_id() != fence.game_session_id {
            return Err(ItemUseError::InvalidInput);
        }
        let recovery = authority
            .record_for(self)
            .map_err(|_| ItemUseError::AuthorityRejected)?;
        let node = node.clone();
        self.issue_semantic_pass_in_turn()
            .await?
            .run(move |holder, deadline| {
                Box::pin(async move {
                    let mut tx = begin_semantic_transaction(holder, deadline).await?;
                    assert_recovery_fence(&mut tx, &recovery).await?;
                    lock_admission_relations(&mut tx).await?;
                    let root = match assert_item_only_fence(&mut tx, &fence, &node).await? {
                        Ok(root) => root,
                        Err(CharacterProgressionError::Unavailable(error)) => return Err(error),
                        Err(_) => return Ok(Err(ItemUseError::AuthorityRejected)),
                    };
                    let (answered_before, torch): (bool, bool) = sqlx::query_as(
                        "WITH asked AS (
                            SELECT encode($1,'hex')::uuid AS session, $2::text::numeric AS command,
                                   encode($3,'hex')::uuid AS character
                         )
                         SELECT EXISTS(SELECT 1 FROM game_item_use_records r WHERE r.game_session_id=a.session AND r.command_id=a.command)
                             OR EXISTS(SELECT 1 FROM game_item_craft_records r WHERE r.game_session_id=a.session AND r.command_id=a.command)
                             OR EXISTS(SELECT 1 FROM game_item_consume_transform_records r WHERE r.game_session_id=a.session AND r.command_id=a.command)
                             OR EXISTS(SELECT 1 FROM game_coin_exchange_receipts r WHERE r.game_session_id=a.session AND r.command_id=a.command)
                             OR EXISTS(SELECT 1 FROM game_torch_transitions r WHERE r.game_session_id=a.session AND r.command_id=a.command)
                             OR EXISTS(SELECT 1 FROM game_item_timed_commands r WHERE r.transaction_id=encode($5,'hex')::uuid)
                             OR EXISTS(SELECT 1 FROM game_quest_callback_consumptions r WHERE r.character_id=a.character AND r.cause_id=a.session AND r.cause_ordinal=a.command)
                             OR EXISTS(SELECT 1 FROM game_quest_carried_presence r WHERE r.character_id=a.character AND r.cause_id=a.session AND r.cause_ordinal=a.command)
                             OR EXISTS(SELECT 1 FROM game_quest_world_tool_reads r WHERE r.character_id=a.character AND r.cause_id=a.session AND r.cause_ordinal=a.command)
                             OR EXISTS(SELECT 1 FROM game_world_change_escort_actions r WHERE r.character_id=a.character AND r.cause_id=a.session AND r.cause_ordinal=a.command)
                             OR EXISTS(SELECT 1 FROM game_quest_corpse_transforms r WHERE r.character_id=a.character AND r.cause_id=a.session AND r.cause_ordinal=a.command)
                             OR EXISTS(SELECT 1 FROM game_quest_reward_sources r WHERE r.character_id=a.character AND r.cause_id=a.session AND r.cause_ordinal=a.command),
                                EXISTS(SELECT 1 FROM game_item_instances i
                                       CROSS JOIN LATERAL game_torch_stage(i.definition_production_key) stage
                                       WHERE i.item_instance_id=encode($4::bytea,'hex')::uuid
                                         AND i.definition_family='Item' AND i.definition_revision_ref='definition-r1')
                         FROM asked a",
                    )
                    .bind(fence.game_session_id.as_bytes().as_slice())
                    .bind(question.command.command_id().get().to_string())
                    .bind(fence.character_id.as_bytes().as_slice())
                    .bind(question.source.map(|item| item.to_vec()))
                    .bind(question.timed_transaction.as_slice())
                    .fetch_one(&mut *tx)
                    .await?;
                    reconcile_carried_death_tree(&mut tx, &fence, &node, None).await?;
                    match read_use_inventory(
                        &mut tx,
                        &fence,
                        root.content_revision,
                        root.ruleset_revision,
                    )
                    .await
                    {
                        Ok(inventory) => {
                            // As in `checkout_initial_carried_view`: the repair belongs to no
                            // command, so for the command this pass is a read.
                            commit_semantic_read(tx, deadline).await?;
                            Ok(Ok(UseAdmission {
                                inventory,
                                answered_before,
                                torch,
                            }))
                        }
                        Err(ItemUseError::Unavailable(error)) => Err(error),
                        Err(error) => Ok(Err(error)),
                    }
                })
            })
            .await?
    }

    /// What [`Self::checkout_initial_carried_view`] shows, as one snapshot on a read connection
    /// and without a lock, for the picture of a session. No write may be decided by it. `None`
    /// when the carried tree still has the layout of an old death: only the locked read repairs
    /// that layout, and it would show the tree without the items in it.
    pub async fn observe_carried_view(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        node: &NodeIncarnationProof,
        fence: CurrentCharacterItemFence,
        equipment_content: Option<[u8; 32]>,
    ) -> Result<Option<(ItemUseInventory, Option<EquipmentSnapshot>)>> {
        let recovery = authority
            .record_for(self)
            .map_err(|_| ItemUseError::AuthorityRejected)?;
        let node = node.clone();
        self.run_look_in_turn(recovery, move |tx| {
            Box::pin(async move {
                let root = match observe_item_only_fence(tx, &fence, &node).await? {
                    Ok(root) => root,
                    Err(CharacterProgressionError::Unavailable(error)) => return Err(error),
                    Err(_) => return Ok(Err(ItemUseError::AuthorityRejected)),
                };
                if has_death_layout(tx, fence.character_id).await? {
                    return Ok(Ok(None));
                }
                let revision = root.revision;
                let inventory = match read_use_inventory(
                    tx,
                    &fence,
                    root.content_revision,
                    root.ruleset_revision,
                )
                .await
                {
                    Ok(inventory) => inventory,
                    Err(ItemUseError::Unavailable(error)) => return Err(error),
                    Err(error) => return Ok(Err(error)),
                };
                let equipment = match equipment_content {
                    Some(digest) => {
                        match observe_channel_equipment(tx, &fence, digest, revision).await {
                            Ok(equipment) => Some(equipment),
                            Err(EquipmentError::Durability(error)) => return Err(error),
                            Err(_) => return Ok(Err(ItemUseError::AuthorityRejected)),
                        }
                    }
                    None => None,
                };
                Ok(Ok(Some((inventory, equipment))))
            })
        })
        .await?
    }

    /// Observe both domain-9 custody halves at the same committed Character cut.
    /// The equipment observer keeps its scope and Content checks in this transaction.
    pub async fn checkout_initial_carried_view(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        node: &NodeIncarnationProof,
        fence: CurrentCharacterItemFence,
        equipment_content: Option<[u8; 32]>,
    ) -> super::super::CheckoutResult<(ItemUseInventory, Option<EquipmentSnapshot>), ItemUseError>
    {
        use super::super::{CheckoutOutcome, CheckoutResult};
        let Ok(recovery) = authority.record_for(self) else {
            return CheckoutResult::from_outcome(CheckoutOutcome::Failed(
                ItemUseError::AuthorityRejected,
            ));
        };
        let node = node.clone();
        let pass = match self.checkout_semantic_pass().checkout_outcome() {
            CheckoutOutcome::Acquired(pass) => pass,
            CheckoutOutcome::Busy(busy) => {
                return CheckoutResult::from_outcome(CheckoutOutcome::Busy(busy));
            }
            CheckoutOutcome::Failed(error) => {
                return CheckoutResult::from_outcome(CheckoutOutcome::Failed(error.into()));
            }
        };
        let result = pass
            .run(move |holder, deadline| {
                Box::pin(async move {
                    let mut tx = begin_semantic_transaction(holder, deadline).await?;
                    assert_recovery_fence(&mut tx, &recovery).await?;
                    lock_admission_relations(&mut tx).await?;
                    if equipment_content.is_some() {
                        let crate::foundation::RuntimeScopeRefV1::Channel {
                            world_id,
                            channel_id,
                        } = fence.runtime_scope
                        else {
                            return Ok(Err(ItemUseError::AuthorityRejected));
                        };
                        // Match the equipment writer's Content-before-Character lock order.
                        if let Err(error) = lock_equipment_content(
                            &mut tx,
                            world_id.as_bytes(),
                            channel_id.as_bytes(),
                        )
                        .await
                        {
                            return match error {
                                EquipmentError::Durability(error) => Err(error),
                                _ => Ok(Err(ItemUseError::AuthorityRejected)),
                            };
                        }
                    }
                    let root = match assert_item_only_fence(&mut tx, &fence, &node).await? {
                        Ok(root) => root,
                        Err(CharacterProgressionError::Unavailable(error)) => return Err(error),
                        Err(_) => return Ok(Err(ItemUseError::AuthorityRejected)),
                    };
                    reconcile_carried_death_tree(&mut tx, &fence, &node, None).await?;
                    let inventory = read_use_inventory(
                        &mut tx,
                        &fence,
                        root.content_revision,
                        root.ruleset_revision,
                    )
                    .await;
                    match inventory {
                        Ok(inventory) => {
                            let equipment = if let Some(digest) = equipment_content {
                                match read_current_equipment_snapshot_in_transaction(
                                    &mut tx, &recovery, &node, &fence, digest,
                                )
                                .await
                                {
                                    Ok(equipment) => Some(equipment),
                                    Err(EquipmentError::Durability(error)) => return Err(error),
                                    Err(_) => return Ok(Err(ItemUseError::AuthorityRejected)),
                                }
                            } else {
                                None
                            };
                            // The repair of a carried death tree is idempotent and belongs to no
                            // command, so for the command this pass is a read.
                            commit_semantic_read(tx, deadline).await?;
                            Ok(Ok((inventory, equipment)))
                        }
                        Err(ItemUseError::Unavailable(error)) => Err(error),
                        Err(error) => Ok(Err(error)),
                    }
                })
            })
            .await;
        CheckoutResult::from_outcome(match CheckoutResult::classify(result).checkout_outcome() {
            CheckoutOutcome::Acquired(Ok(inventory)) => CheckoutOutcome::Acquired(inventory),
            CheckoutOutcome::Acquired(Err(error)) => CheckoutOutcome::Failed(error),
            CheckoutOutcome::Busy(busy) => CheckoutOutcome::Busy(busy),
            CheckoutOutcome::Failed(error) => CheckoutOutcome::Failed(error.into()),
        })
    }

    /// The stored text of one item in the carried tree or equipment, read in the same fenced
    /// transaction that proves its custody (the custody `read_item_use_inventory` gives the MAIL
    /// text writer). `Ok(None)`: the item is not carried by this character. An item without a
    /// text row reads as empty text. It takes the session item fence the MAIL text writer
    /// takes (the Character root lock) and may reconcile the carried death tree, as every
    /// fenced carried read does; it never writes the item text, a revision, receipt or rate
    /// token.
    pub async fn read_carried_item_text(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        node: &NodeIncarnationProof,
        fence: CurrentCharacterItemFence,
        house_origin: Option<[u8; 16]>,
        item: [u8; 16],
    ) -> Result<Option<(TypedDefinitionRef, CarriedItemText)>> {
        let recovery = authority
            .record_for(self)
            .map_err(|_| ItemUseError::AuthorityRejected)?;
        let node = node.clone();
        self.issue_owned_pass_in_turn(PassKeys::of_character(fence.character_id))
            .await?
            .run(move |holder, deadline| {
                Box::pin(async move {
                    let mut tx = begin_semantic_transaction(holder, deadline).await?;
                    assert_recovery_fence(&mut tx, &recovery).await?;
                    lock_admission_relations(&mut tx).await?;
                    let (content_revision, ruleset_revision) = if let Some(origin) = house_origin {
                        if super::super::house_hireling::fence::assert_house_custody_fence(
                            &mut tx, &node, &fence, origin,
                        )
                        .await?
                        .is_none()
                        {
                            return Ok(Err(ItemUseError::AuthorityRejected));
                        }
                        sqlx::query_as(
                            "SELECT content_revision, ruleset_revision FROM game_character_roots \
                             WHERE character_id = encode($1,'hex')::uuid",
                        )
                        .bind(fence.character_id.as_bytes().as_slice())
                        .fetch_one(&mut *tx)
                        .await?
                    } else {
                        match assert_item_only_fence(&mut tx, &fence, &node).await? {
                            Ok(root) => (root.content_revision, root.ruleset_revision),
                            Err(CharacterProgressionError::Unavailable(error)) => {
                                return Err(error);
                            }
                            Err(_) => return Ok(Err(ItemUseError::AuthorityRejected)),
                        }
                    };
                    reconcile_carried_death_tree(&mut tx, &fence, &node, house_origin).await?;
                    let inventory = match read_use_inventory(
                        &mut tx,
                        &fence,
                        content_revision,
                        ruleset_revision,
                    )
                    .await
                    {
                        Ok(inventory) => inventory,
                        Err(ItemUseError::Unavailable(error)) => return Err(error),
                        Err(error) => return Ok(Err(error)),
                    };
                    let Some(definition) = carried_definition(&inventory, item) else {
                        commit_semantic_read(tx, deadline).await?;
                        return Ok(Ok(None));
                    };
                    let inscription: Option<(String, Option<String>, Option<i64>)> =
                        sqlx::query_as(
                            "SELECT t.text, r.name, CASE WHEN isfinite(t.written_at) \
                             THEN floor(extract(epoch FROM t.written_at)*1000)::bigint END \
                         FROM game_item_texts t LEFT JOIN game_character_roots r \
                           ON r.character_id=t.writer_character_id \
                         WHERE t.item_instance_id=encode($1,'hex')::uuid",
                        )
                        .bind(item.as_slice())
                        .fetch_optional(&mut *tx)
                        .await?;
                    commit_semantic_read(tx, deadline).await?;
                    let (text, writer_name, written_at_unix_ms) = inscription.unwrap_or_default();
                    Ok(Ok(Some((
                        definition,
                        CarriedItemText {
                            text,
                            writer_name,
                            written_at_unix_ms,
                        },
                    ))))
                })
            })
            .await?
    }
}

#[derive(Default)]
pub struct CarriedItemText {
    pub text: String,
    pub writer_name: Option<String>,
    pub written_at_unix_ms: Option<i64>,
}

/// The definition of `item` when it is equipped, a main-backpack entry or nested below one:
/// the same custody set the MAIL text writer searches.
fn carried_definition(inventory: &ItemUseInventory, item: [u8; 16]) -> Option<TypedDefinitionRef> {
    inventory
        .equipment
        .iter()
        .chain(
            inventory
                .backpack
                .iter()
                .flat_map(|backpack| backpack.entries.iter().map(|entry| &entry.item)),
        )
        .chain(inventory.nested.iter().map(|(_, entry)| &entry.item))
        .find(|entry| entry.item_instance_id == item)
        .map(|entry| entry.definition.clone())
}

/// Only the current fenced inventory reader performs lazy representation repair.
/// Recovery-only projections stay read-only; the complete deferred proof runs
/// before this pass publishes its inventory, with no later custody write.
/// The repair belongs to no command and is complete in itself, so the reader still ends as a
/// read: a command repeated after it finds nothing left to repair.
pub(in crate::durability) async fn reconcile_carried_death_tree(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    fence: &CurrentCharacterItemFence,
    node: &NodeIncarnationProof,
    house_origin: Option<[u8; 16]>,
) -> std::result::Result<(), DurabilityError> {
    let (channel, instance) = match fence.runtime_scope {
        RuntimeScopeRefV1::Channel { channel_id, .. } => (Some(*channel_id.as_bytes()), None),
        RuntimeScopeRefV1::Instance { instance_id, .. } => (None, Some(instance_id)),
    };
    let fact = node.fact();
    sqlx::query(
        "SELECT game_carried_death_reconcile(jsonb_build_object(\
           'character',encode($1::bytea,'hex')::uuid,'world',encode($2::bytea,'hex')::uuid,\
           'session',encode($3::bytea,'hex')::uuid,'connection',$4::text,'lease',$5::text,\
           'generation',$6::text,'channel',encode($7::bytea,'hex')::uuid,\
           'instance',encode($8::bytea,'hex')::uuid,'node',encode($9::bytea,'hex')::uuid,\
           'node_revision',$10::text,'origin_channel',encode($12::bytea,'hex')::uuid,\
           'house',(SELECT runtime_scope_house_key FROM game_durability_reconnect_sessions \
             WHERE game_session_id=encode($3::bytea,'hex')::uuid AND $12::bytea IS NOT NULL)),$11)",
    )
    .bind(fence.character_id.as_bytes().as_slice())
    .bind(fence.runtime_scope.world_id().as_bytes().as_slice())
    .bind(fence.game_session_id.as_bytes().as_slice())
    .bind(fence.connection_generation.get().to_string())
    .bind(fence.character_lease_generation.to_string())
    .bind(fence.scope_ownership_generation.get().to_string())
    .bind(channel.as_ref().map(|id| id.as_slice()))
    .bind(instance.as_ref().map(|id| id.as_slice()))
    .bind(fact.node_id().as_bytes().as_slice())
    .bind(fact.registration_revision().to_string())
    .bind(node.sql_possession_secret())
    .bind(house_origin.as_ref().map(|id| id.as_slice()))
    .execute(&mut **tx)
    .await?;
    Ok(())
}

/// Whether an item below the main backpack that was in a death holds direct entries, the layout
/// that [`reconcile_carried_death_tree`] rewrites. It is the same question, without its locks.
async fn has_death_layout(
    connection: &mut PgConnection,
    character: crate::domain::CharacterId,
) -> std::result::Result<bool, sqlx::Error> {
    sqlx::query_scalar(
        "WITH RECURSIVE tree(item, depth) AS ( \
           SELECT item_instance_id, 0 FROM game_item_container_slots \
             WHERE character_id = encode($1,'hex')::uuid \
           UNION ALL \
           SELECT e.item_instance_id, t.depth + 1 FROM tree t JOIN ( \
             SELECT item_instance_id, parent_item_instance_id FROM game_item_container_entries \
             UNION ALL \
             SELECT item_instance_id, parent_item_instance_id FROM game_item_nested_entries \
           ) e ON e.parent_item_instance_id = t.item WHERE t.depth <= $2 \
         ) SELECT EXISTS (SELECT 1 FROM tree t JOIN game_item_container_entries e \
             ON e.parent_item_instance_id = t.item WHERE t.depth > 0 \
               AND EXISTS (SELECT 1 FROM game_player_death_item_records d \
                 WHERE d.item_instance_id = t.item AND d.operation = 1))",
    )
    .bind(character.as_bytes().as_slice())
    .bind(ITEM_LOOP_DEPTH_MAX)
    .fetch_one(connection)
    .await
}

pub(in crate::durability) async fn read_use_inventory(
    connection: &mut PgConnection,
    fence: &CurrentCharacterItemFence,
    content_revision: String,
    ruleset_revision: String,
) -> Result<ItemUseInventory> {
    // The public reader proves Channel authority; the Hireling reader proves its named House.
    read_carried_inventory(
        connection,
        fence.character_id,
        *fence.runtime_scope.world_id().as_bytes(),
        content_revision,
        ruleset_revision,
    )
    .await
}

/// Storage projection shared with Character info after its own visibility check.
pub(in crate::durability) async fn read_carried_inventory(
    connection: &mut PgConnection,
    character: crate::domain::CharacterId,
    world: [u8; 16],
    content_revision: String,
    ruleset_revision: String,
) -> Result<ItemUseInventory> {
    // At most one root, 500 descendants and nine equipment slots. The tree sorts first,
    // so the row limit still exposes an overflow descendant even with full equipment.
    let rows = sqlx::query(
        "WITH RECURSIVE tree(item, world, parent, ordinal, depth) AS ( \
           SELECT item_instance_id, world_id, NULL::uuid, 0::numeric, 0 \
             FROM game_item_container_slots WHERE character_id = encode($1,'hex')::uuid \
           UNION ALL \
           SELECT e.item_instance_id, e.world_id, e.parent_item_instance_id, \
                  e.placement_ordinal, t.depth + 1 FROM tree t JOIN ( \
             SELECT item_instance_id, world_id, parent_item_instance_id, placement_ordinal \
               FROM game_item_container_entries WHERE character_id = encode($1,'hex')::uuid \
             UNION ALL \
             SELECT item_instance_id, world_id, parent_item_instance_id, placement_ordinal \
               FROM game_item_nested_entries \
           ) e ON e.parent_item_instance_id = t.item WHERE t.depth <= $2 \
         ), carried AS ( \
           SELECT *, 0::smallint AS slot FROM tree \
           UNION ALL \
           SELECT item_instance_id, world_id, NULL::uuid, 0::numeric, 0, slot \
             FROM game_character_equipment_slots WHERE character_id = encode($1,'hex')::uuid \
         ) SELECT c.item::text, c.world::text AS custody_world, c.parent::text, \
                  c.ordinal::text, c.depth, c.slot, i.world_id::text AS item_world, \
                  i.definition_family, i.definition_production_key, i.definition_revision_ref, \
                  i.quantity, i.lifecycle, k.key_number, f.fluid_subtype AS fluid, \
                  EXISTS (SELECT 1 FROM game_item_bindings b \
                    WHERE b.item_instance_id = c.item) AS bound, \
                  (EXISTS (SELECT 1 FROM game_spell_item_temporal_schedules s \
                     WHERE s.item_instance_id = c.item) \
                   OR EXISTS (SELECT 1 FROM game_spell_field_temporal_schedules s \
                     WHERE s.item_instance_id = c.item) \
                   OR EXISTS (SELECT 1 FROM game_item_timed_states s \
                     LEFT JOIN game_item_timed_definitions d ON \
                       (d.definition_family, d.definition_production_key, \
                        d.definition_revision_ref) = (i.definition_family, \
                        i.definition_production_key, i.definition_revision_ref) \
                     WHERE s.item_instance_id = c.item AND (s.deadline_at IS NOT NULL \
                       OR ((s.charges IS NOT NULL OR s.remaining_ms IS NOT NULL) \
                         AND (i.quantity = 1 AND NOT d.lit_continuous \
                           AND (s.charges IS NULL) = (d.full_charges IS NULL) \
                           AND (s.remaining_ms IS NULL) = (d.full_remaining_ms IS NULL) \
                           AND (s.charges IS NULL \
                             OR s.charges BETWEEN 1 AND d.full_charges) \
                           AND (s.remaining_ms IS NULL \
                             OR s.remaining_ms BETWEEN 1 AND d.full_remaining_ms)) \
                           IS NOT TRUE)))) AS timed \
             FROM carried c JOIN game_item_instances i ON i.item_instance_id = c.item \
             LEFT JOIN game_item_keys k ON k.item_instance_id = i.item_instance_id \
             LEFT JOIN game_item_fluid_states f ON f.item_instance_id = i.item_instance_id \
            ORDER BY c.slot, c.depth, c.ordinal DESC LIMIT 510",
    )
    .bind(character.as_bytes().as_slice())
    .bind(ITEM_LOOP_DEPTH_MAX)
    .fetch_all(&mut *connection)
    .await?;
    let mut inventory = ItemUseInventory {
        content_revision,
        ruleset_revision,
        equipment: Vec::new(),
        backpack: None,
        nested: Vec::new(),
        keys: Vec::new(),
        fluids: std::collections::BTreeMap::new(),
        bound: std::collections::BTreeSet::new(),
        timed: std::collections::BTreeSet::new(),
        torches: std::collections::BTreeMap::new(),
    };
    let mut seen = std::collections::BTreeSet::new();
    let mut tree_items = 0_i64;
    for row in rows {
        let id = uuid_text(&row.try_get::<String, _>("item")?)?;
        let slot: i16 = row.try_get("slot")?;
        let depth: i32 = row.try_get("depth")?;
        if !seen.insert(id)
            || row.try_get::<i16, _>("lifecycle")? != 1
            || uuid_text(&row.try_get::<String, _>("item_world")?)? != world
            || uuid_text(&row.try_get::<String, _>("custody_world")?)? != world
            || depth > ITEM_LOOP_DEPTH_MAX
            || !(slot == 0 || (1..=8).contains(&slot) || slot == 10)
        {
            return Err(ItemUseError::StaleState);
        }
        if let Some(fluid) = row.try_get::<Option<i16>, _>("fluid")? {
            let fluid = u8::try_from(fluid).map_err(|_| DurabilityError::InvalidStoredState)?;
            inventory.fluids.insert(id, fluid);
        }
        if row.try_get("bound")? {
            inventory.bound.insert(id);
        }
        if row.try_get("timed")? {
            inventory.timed.insert(id);
        }
        let item = InventoryItem {
            item_instance_id: id,
            definition: TypedDefinitionRef {
                family: row.try_get("definition_family")?,
                production_key: row.try_get("definition_production_key")?,
                revision_ref: row.try_get("definition_revision_ref")?,
            },
            quantity: u32::try_from(row.try_get::<i64, _>("quantity")?)
                .map_err(|_| DurabilityError::InvalidStoredState)?,
        };
        if let Some(number) = row.try_get::<Option<i32>, _>("key_number")? {
            inventory.keys.push((
                id,
                u16::try_from(number).map_err(|_| DurabilityError::InvalidStoredState)?,
            ));
        }
        if slot != 0 {
            inventory.equipment.push(item);
            if inventory.equipment.len() > 9 {
                return Err(ItemUseError::StaleState);
            }
            continue;
        }
        if depth == 0 {
            if inventory.backpack.is_some() {
                return Err(ItemUseError::StaleState);
            }
            inventory.backpack = Some(CharacterBackpack {
                backpack: item,
                entries: Vec::new(),
                fluids: Default::default(),
            });
        } else {
            tree_items += 1;
            if tree_items > ITEM_LOOP_TREE_ITEMS_MAX {
                return Err(ItemUseError::StaleState);
            }
            let parent = uuid_text(&row.try_get::<String, _>("parent")?)?;
            let entry = BackpackEntry {
                item,
                placement_ordinal: numeric_u64(&row, "ordinal")?,
            };
            if depth == 1 {
                inventory
                    .backpack
                    .as_mut()
                    .ok_or(ItemUseError::StaleState)?
                    .entries
                    .push(entry);
            } else {
                inventory.nested.push((parent, entry));
            }
        }
    }
    inventory.torches = torch_lifecycle::read_times(connection, &inventory).await?;
    Ok(inventory)
}

#[cfg(test)]
mod key_tests {
    use super::*;

    #[test]
    fn carried_key_action_requires_the_exact_instance() {
        let inventory = ItemUseInventory {
            content_revision: "c".into(),
            ruleset_revision: "r".into(),
            equipment: Vec::new(),
            backpack: None,
            nested: Vec::new(),
            keys: vec![([7; 16], 4321)],
            fluids: Default::default(),
            bound: Default::default(),
            timed: Default::default(),
            torches: Default::default(),
        };
        assert_eq!(inventory.key_action([7; 16]), Some(4321));
        assert_eq!(inventory.key_action([8; 16]), None);
    }
}
