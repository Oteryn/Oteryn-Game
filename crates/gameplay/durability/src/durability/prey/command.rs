use super::super::{
    DurabilityError, DurabilityRoot,
    character_authority::{ReconciledCharacterAuthority, assert_recovery_fence},
    character_progression::{
        CharacterProgressionError as Error, CurrentCharacterGameplayFence, assert_gameplay_fence,
        uuid_text,
    },
    character_wheel::WheelPremiumGate,
    db::{
        begin_semantic_transaction, begin_type2_transaction, commit_semantic_read,
        lock_admission_relations,
    },
    item_fee_burn::{
        FeeBurnCause, FeeBurnError, FeeBurnOutcome, FeeBurnRequest, FeeChangeFacts,
        burn_fee_in_transaction,
    },
    item_mint_audit::Type2Transaction,
    item_transfer::CurrentCharacterItemFence,
    runtime_scope_assignment::NodeIncarnationProof,
    store::DeliveryReceipt,
};
use super::{
    draw::{Draw, PreyCatalogue},
    storage,
    types::{PreyCheckpointBatch, PreyCommandError, PreyMutation, PreyRefusal, PreyStoreDelivery},
};
use crate::durability::db::pass_locks::PassKeys;
use oteryn_gameplay_progression::prey::{
    BonusType, HUNTING_SECONDS, ListReroll, PreyBonus, RerollQuote,
};
use oteryn_protocol_oteryn::prey::{self as wire, Reply, Request, Slot};
use sha2::{Digest, Sha256};
use sqlx::Row;

type StoreGrant = (PreyStoreDelivery, Option<[u8; 16]>);
type CommitResult = (Reply, [bool; 3], Option<DeliveryReceipt>);

impl DurabilityRoot {
    /// Read the original reply after control loss, serialized with the original writer.
    pub async fn recover_prey_command_receipt(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        fence: CurrentCharacterItemFence,
        occurrence: [u8; 16],
        request: Request,
    ) -> Result<Option<Result<Reply, PreyRefusal>>, DurabilityError> {
        let binding = PreyMutation::Command(request)
            .binding()
            .map_err(|_| DurabilityError::InvalidStoredState)?;
        let binding = Sha256::digest(binding).to_vec();
        let recovery = authority
            .record_for(self)
            .map_err(|_| DurabilityError::Unavailable)?;
        self.issue_owned_pass_in_turn(PassKeys::of_character(fence.character_id))
            .await?
            .run(move |holder, deadline| {
                Box::pin(async move {
                    let mut tx = begin_semantic_transaction(holder, deadline).await?;
                    assert_recovery_fence(&mut tx, &recovery).await?;
                    lock_admission_relations(&mut tx).await?;
                    let row: Option<(Vec<u8>, Vec<u8>)> = sqlx::query_as(
                        "SELECT request_sha256, result FROM game_character_prey_receipts
                 WHERE character_id=encode($1,'hex')::uuid AND occurrence=encode($2,'hex')::uuid",
                    )
                    .bind(fence.character_id.as_bytes().as_slice())
                    .bind(occurrence.as_slice())
                    .fetch_optional(&mut *tx)
                    .await?;
                    let result = if let Some((original_binding, result)) = row {
                        if binding != original_binding {
                            return Err(DurabilityError::InvalidStoredState);
                        }
                        Some(decode_command_receipt(&result)?)
                    } else {
                        None
                    };
                    commit_semantic_read(tx, deadline).await?;
                    Ok(result)
                })
            })
            .await
    }

    /// The current Character revision slot, admission proof and pinned content are required.
    #[allow(clippy::too_many_arguments)]
    pub async fn commit_prey_command<G: WheelPremiumGate>(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        node: &NodeIncarnationProof,
        fence: CurrentCharacterGameplayFence,
        occurrence: [u8; 16],
        mutation: PreyMutation,
        catalogue: &PreyCatalogue,
        coins: Option<FeeChangeFacts>,
        gate: &G,
    ) -> Result<(Reply, [bool; 3]), PreyCommandError> {
        let (reply, permanent, _) = self
            .commit_prey_inner(
                authority, node, fence, occurrence, mutation, catalogue, coins, gate, None,
            )
            .await?;
        Ok((reply, permanent))
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) async fn commit_prey_inner<G: WheelPremiumGate>(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        node: &NodeIncarnationProof,
        fence: CurrentCharacterGameplayFence,
        occurrence: [u8; 16],
        mutation: PreyMutation,
        catalogue: &PreyCatalogue,
        coins: Option<FeeChangeFacts>,
        gate: &G,
        delivery: Option<StoreGrant>,
    ) -> Result<CommitResult, PreyCommandError> {
        let (result, _) = self
            .commit_prey_transaction(
                authority,
                node,
                fence,
                occurrence,
                mutation,
                catalogue,
                coins,
                gate,
                delivery,
                Vec::new(),
            )
            .await?;
        Ok(result)
    }

    /// Decide the wire command against hunting activity in the same transaction.
    #[allow(
        clippy::too_many_arguments,
        reason = "the existing fenced Prey authority and optional live checkpoint"
    )]
    pub async fn commit_prey_request<G: WheelPremiumGate>(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        node: &NodeIncarnationProof,
        fence: CurrentCharacterGameplayFence,
        occurrence: [u8; 16],
        request: Request,
        catalogue: &PreyCatalogue,
        coins: Option<FeeChangeFacts>,
        gate: &G,
        checkpoints: Vec<PreyCheckpointBatch>,
    ) -> Result<(Reply, [bool; 3], usize), PreyCommandError> {
        let ((reply, permanent, _), checkpoint_committed) = self
            .commit_prey_transaction(
                authority,
                node,
                fence,
                occurrence,
                PreyMutation::Command(request),
                catalogue,
                coins,
                gate,
                None,
                checkpoints,
            )
            .await?;
        Ok((reply, permanent, checkpoint_committed))
    }

    #[allow(
        clippy::too_many_arguments,
        reason = "one transaction for the fenced Prey decision and its optional checkpoint"
    )]
    async fn commit_prey_transaction<G: WheelPremiumGate>(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        node: &NodeIncarnationProof,
        fence: CurrentCharacterGameplayFence,
        occurrence: [u8; 16],
        mutation: PreyMutation,
        catalogue: &PreyCatalogue,
        coins: Option<FeeChangeFacts>,
        gate: &G,
        delivery: Option<StoreGrant>,
        checkpoints: Vec<PreyCheckpointBatch>,
    ) -> Result<(CommitResult, usize), PreyCommandError> {
        let recovery = authority
            .record_for(self)
            .map_err(|_| Error::AuthorityRejected)?;
        let recovery_generation = recovery.recovery_generation;
        let node = node.clone();
        let mut gate = gate;
        let pass = self.issue_semantic_pass_in_turn().await?.run_before_pool_return(&mut gate, move |holder, deadline, gate| Box::pin(async move {
            let mut tx = begin_type2_transaction(holder, deadline).await?;
            assert_recovery_fence(&mut tx, &recovery).await?;
            lock_admission_relations(&mut tx).await?;

            let account: String = sqlx::query_scalar(
                "SELECT account_id::text FROM game_character_roots WHERE character_id=encode($1,'hex')::uuid",
            ).bind(fence.character_id.as_bytes().as_slice()).fetch_one(&mut **tx).await?;
            let premium = gate.allocation_permitted(&mut tx, uuid_text(&account)?).await?;
            if let Err(error) = assert_gameplay_fence(&mut tx, &fence, &node).await? {
                return Ok(Err(error.into()));
            }
            sqlx::query("SELECT account_id FROM game_character_account_guards WHERE account_id=$1::text::uuid FOR UPDATE")
                .bind(&account).fetch_one(&mut **tx).await?;

            let read_request = matches!(&mutation,
                PreyMutation::Command(Request::Query | Request::OfferedToday { .. }));
            // Internal projections still read current state without adding a revision.
            let checkpoint_read = read_request && !checkpoints.is_empty();
            let command_receipt = checkpoint_read
                || (!read_request && matches!(&mutation, PreyMutation::Command(_)));
            let mut decision = Decision {
                node: &node, fence, occurrence, catalogue, coins, account: &account, premium, recovery_generation,
            };
            let prior = command_receipt && has_receipt(&mut tx, fence, occurrence).await?;
            let savepoint = !prior && (command_receipt || !checkpoints.is_empty());
            if savepoint {
                sqlx::query("SAVEPOINT prey_request").execute(&mut **tx).await?;
            }
            let mut checkpoint_committed = 0;
            for (checkpoint_id, deltas) in checkpoints {
                let already_committed = has_receipt(&mut tx, fence, checkpoint_id).await?;
                if prior {
                    if !already_committed {
                        break;
                    }
                } else {
                    let result = decide_prey(&mut tx, Decision {
                        occurrence: checkpoint_id, coins: None, ..decision
                    }, PreyMutation::Checkpoint(deltas), None, false).await?;
                    if let Err(error) = result {
                        return Ok(Err(error));
                    }
                    if !already_committed {
                        decision.fence.expected_character_revision = crate::domain::CharacterRevision::new(
                            decision.fence.expected_character_revision.get().checked_add(1)
                                .ok_or(DurabilityError::InvalidStoredState)?
                        ).map_err(|_| DurabilityError::InvalidStoredState)?;
                    }
                }
                checkpoint_committed += 1;
            }

            let binding = mutation.binding().map_err(|_| DurabilityError::InvalidStoredState)?;
            let revision_after_checkpoints = decision.fence.expected_character_revision.get();
            let result = decide_prey(&mut tx, decision, mutation, delivery, checkpoint_read).await?;
            match result {
                Err(PreyCommandError::Refused(reason)) if command_receipt && !prior => {
                    sqlx::query("ROLLBACK TO SAVEPOINT prey_request").execute(&mut **tx).await?;
                    let mut encoded = REFUSAL_RECEIPT.to_vec();
                    encoded.extend(serde_json::to_vec(&reason).map_err(|_| DurabilityError::InvalidStoredState)?);
                    write_receipt(&mut tx, fence.character_id.as_bytes(), &occurrence, &Sha256::digest(binding),
                        encoded, fence.expected_character_revision.get(), ReceiptChange::default()).await?;
                    tx.commit(deadline).await?;
                    Ok(Err(PreyCommandError::Refused(reason)))
                }
                Err(error) => {
                    tx.into_inner().rollback().await?;
                    Ok(Err(error))
                }
                Ok(result) => {
                    if checkpoint_read && !prior {
                        // Store the exact wire reply with the checkpoint, including an offered page.
                        write_reply_receipt(
                            &mut tx, fence.character_id.as_bytes(), &occurrence, &Sha256::digest(binding),
                            &result.0, revision_after_checkpoints, ReceiptChange::default(),
                        ).await?;
                    }
                    tx.commit(deadline).await?;
                    Ok(Ok((result, checkpoint_committed)))
                }
            }
        })).await;
        pass.finish_receipted_write().await?
    }
}

const REFUSAL_RECEIPT: &[u8] = b"oteryn.prey.refused.v1\0";

fn decode_command_receipt(stored: &[u8]) -> Result<Result<Reply, PreyRefusal>, DurabilityError> {
    if let Some(stored) = stored.strip_prefix(REFUSAL_RECEIPT) {
        return serde_json::from_slice(stored)
            .map(Err)
            .map_err(|_| DurabilityError::InvalidStoredState);
    }
    wire::decode_reply(stored)
        .or_else(|_| wire::decode_legacy_reply(stored))
        .map(Ok)
        .map_err(|_| DurabilityError::InvalidStoredState)
}

struct Decision<'a> {
    node: &'a NodeIncarnationProof,
    fence: CurrentCharacterGameplayFence,
    occurrence: [u8; 16],
    catalogue: &'a PreyCatalogue,
    coins: Option<FeeChangeFacts>,
    account: &'a str,
    premium: bool,
    recovery_generation: u64,
}

async fn has_receipt(
    tx: &mut Type2Transaction<'_>,
    fence: CurrentCharacterGameplayFence,
    occurrence: [u8; 16],
) -> Result<bool, DurabilityError> {
    Ok(sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM game_character_prey_receipts
         WHERE character_id=encode($1,'hex')::uuid AND occurrence=encode($2,'hex')::uuid)",
    )
    .bind(fence.character_id.as_bytes().as_slice())
    .bind(occurrence.as_slice())
    .fetch_one(&mut ***tx)
    .await?)
}

async fn decide_prey(
    tx: &mut Type2Transaction<'_>,
    decision: Decision<'_>,
    mutation: PreyMutation,
    delivery: Option<StoreGrant>,
    checkpoint_read: bool,
) -> Result<Result<CommitResult, PreyCommandError>, DurabilityError> {
    let Decision {
        node,
        fence,
        occurrence,
        catalogue,
        coins,
        account,
        premium,
        recovery_generation,
    } = decision;
    let mut binding = match mutation.binding() {
        Ok(binding) => binding,
        Err(error) => return Ok(Err(error.into())),
    };
    let slot_purchase = delivery.as_ref().and_then(|(_, purchase)| *purchase);
    let mut delivery = delivery.map(|(delivery, _)| delivery);
    let refuse = |reason| Ok(Err(PreyCommandError::Refused(reason)));
    let root = match assert_gameplay_fence(tx, &fence, node).await? {
        Ok(r) => r,
        Err(e) => return Ok(Err(e.into())),
    };
    let world = fence.runtime_scope.world_id();
    let character = fence.character_id.as_bytes();
    if let Some(d) = &delivery {
        if d.account_id != uuid_text(account)?
            || d.world_id != *world.as_bytes()
            || d.operation_id != occurrence
        {
            return Ok(Err(Error::AuthorityRejected.into()));
        }
        sqlx::query("SELECT pg_advisory_xact_lock(hashtextextended('oteryn:store-delivery:'||encode($1,'hex'),0))")
            .bind(d.operation_id.as_slice()).execute(&mut ***tx).await?;
    }
    let mut permanent = [false; 3];
    for target in sqlx::query_scalar::<_, i16>("SELECT u.target FROM game_account_prey_unlocks u WHERE u.account_id=$1::text::uuid AND u.world_id=encode($2,'hex')::uuid AND u.unlock_kind='PREY_SLOT_PERMANENT' ORDER BY u.target LIMIT 2")
        .bind(account).bind(world.as_bytes().as_slice()).fetch_all(&mut ***tx).await? { permanent[target as usize - 1] = true; }
    let readonly = matches!(
        &mutation,
        PreyMutation::Command(Request::Query | Request::OfferedToday { .. })
    );
    let prior = if readonly && !checkpoint_read {
        None
    } else {
        sqlx::query(
            "SELECT r.request_sha256,r.result,s.world_id AS store_world
            FROM game_character_prey_receipts r
            LEFT JOIN store_delivery_receipts s ON $3 AND s.operation_id=r.occurrence
                AND s.character_id=r.character_id AND s.entitlement_key=$4
            WHERE r.character_id=encode($1,'hex')::uuid AND r.occurrence=encode($2,'hex')::uuid",
        )
        .bind(character.as_slice())
        .bind(occurrence.as_slice())
        .bind(delivery.is_some())
        .bind(if slot_purchase.is_some() {
            "permanent-prey-slot"
        } else {
            "prey-list-expansion"
        })
        .fetch_optional(&mut ***tx)
        .await?
    };
    if let Some(d) = &mut delivery {
        // Transfers move the entitlement and session fence. The immutable receipt
        // keeps the World that was hashed into the original delivery.
        if let Some(row) = &prior {
            let Some(original_world) =
                row.try_get::<Option<sqlx::types::Uuid>, _>("store_world")?
            else {
                return Ok(Err(Error::ConflictingOccurrence.into()));
            };
            d.world_id = *original_world.as_bytes();
        }
        if let Some(purchase) = slot_purchase {
            binding.extend_from_slice(b"permanent-prey-slot:v1");
            binding.extend_from_slice(&purchase);
        } else {
            binding.extend_from_slice(b"prey-list-expansion:v1");
        }
        binding.extend_from_slice(&d.account_id);
        binding.extend_from_slice(&d.world_id);
        binding.extend_from_slice(d.fulfilment_unit_id.as_bytes());
    }
    let binding = Sha256::digest(binding).to_vec();
    if let Some(row) = prior {
        if row.try_get::<Vec<u8>, _>("request_sha256")? != binding {
            return Ok(Err(Error::ConflictingOccurrence.into()));
        }
        let stored: Vec<u8> = row.try_get("result")?;
        let reply = match decode_command_receipt(&stored)? {
            Ok(reply) => reply,
            Err(reason) => return refuse(reason),
        };
        let receipt = if let Some(d) = &delivery {
            Some(
                super::super::store::write_prey_store_receipt(
                    tx,
                    d.operation_id,
                    d.account_id,
                    *character,
                    d.world_id,
                    &d.fulfilment_unit_id,
                    recovery_generation,
                    slot_purchase,
                )
                .await?,
            )
        } else {
            None
        };

        return Ok(Ok((reply, permanent, receipt)));
    }
    if slot_purchase.is_some() {
        if permanent[2] {
            return Ok(Err(Error::ConflictingOccurrence.into()));
        }
        permanent[2] = true;
    }
    let vocation: Option<String> = sqlx::query_scalar(
        "SELECT vocation FROM game_character_build_state WHERE character_id=encode($1,'hex')::uuid",
    )
    .bind(character.as_slice())
    .fetch_optional(&mut ***tx)
    .await?;
    let eligible = vocation
        .as_deref()
        .is_some_and(|v| !v.is_empty() && v != "none");
    let mut access = [eligible, eligible && premium, false];
    for (i, flag) in permanent.iter().enumerate() {
        access[i] |= eligible && *flag;
    }
    let level: i64 = sqlx::query_scalar("SELECT level FROM game_character_progression_state WHERE character_id=encode($1,'hex')::uuid").bind(character.as_slice()).fetch_one(&mut ***tx).await?;
    let level = u32::try_from(level).map_err(|_| DurabilityError::InvalidStoredState)?;
    let balance: i16 = sqlx::query_scalar("SELECT balance FROM game_account_prey_wildcards WHERE account_id=$1::text::uuid AND world_id=encode($2,'hex')::uuid FOR UPDATE").bind(account).bind(world.as_bytes().as_slice()).fetch_optional(&mut ***tx).await?.unwrap_or(0);
    let expansion: bool = sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM game_character_prey_expansions WHERE character_id=encode($1,'hex')::uuid)").bind(character.as_slice()).fetch_one(&mut ***tx).await?;
    let (mut reply, mut metrics) = storage::load(
        tx,
        character,
        balance as u8,
        level,
        expansion,
        &catalogue.rules,
    )
    .await?;
    // Select indexes the saved grid as it stood when the command arrived.
    // Removing an unavailable offer must never redirect that index.
    let requested_offer = match &mutation {
        PreyMutation::Command(Request::Select { slot, index }) => reply
            .slots
            .iter()
            .find(|saved| saved.slot == *slot)
            .and_then(|saved| {
                usize::from(*index)
                    .checked_sub(1)
                    .and_then(|index| saved.creatures.get(index))
            })
            .cloned(),
        _ => None,
    };
    // Reconciliation keeps the relative order and accounting of the saved offers.
    for (slot, metric) in reply.slots.iter_mut().zip(&metrics) {
        if retain_eligible_offers(slot, catalogue) {
            storage::save(tx, character, slot, metric).await?;
        }
    }
    if matches!(&mutation, PreyMutation::Command(Request::Query)) {
        mask_locked(&mut reply, &access);
        return Ok(Ok((reply, permanent, None)));
    }
    if delivery.is_some() && slot_purchase.is_none() && expansion {
        reply.status = wire::STATUS_ALREADY_OWNED;
        mask_locked(&mut reply, &access);
        return Ok(Ok((reply, permanent, None)));
    }
    let now: i64 =
        sqlx::query_scalar("SELECT floor(extract(epoch FROM clock_timestamp()) * 1000)::bigint")
            .fetch_one(&mut ***tx)
            .await?;
    let secret: Vec<u8> =
        sqlx::query_scalar("SELECT secret FROM game_prey_decision_root WHERE singleton")
            .fetch_one(&mut ***tx)
            .await?;
    let mut draw = Draw::new(&secret, &occurrence, b"oteryn.prey.list.v1");
    let mut bonus_draw = Draw::new(&secret, &occurrence, b"oteryn.prey.bonus.v1");
    let needs_epoch = if slot_purchase.is_some() {
        access[2] && reply.slots[2].state == 0
    } else {
        delivery.is_none()
            && match &mutation {
                PreyMutation::Initialize => access
                    .iter()
                    .enumerate()
                    .any(|(i, open)| *open && reply.slots[i].state == 0),
                PreyMutation::Checkpoint(deltas) => deltas.iter().any(|d| {
                    (1..=3).contains(&d.slot)
                        && d.seconds > 0
                        && d.seconds >= reply.slots[usize::from(d.slot - 1)].hunting_seconds
                }),
                PreyMutation::Command(
                    Request::ListReroll { .. }
                    | Request::PickAgain { .. }
                    | Request::OfferedToday { .. },
                ) => true,
                PreyMutation::Command(_) => false,
            }
    };
    let epoch = if needs_epoch {
        Some(storage::reset_epoch(tx, world.as_bytes()).await?)
    } else {
        None
    };
    let mut offered = if let Some(epoch) = &epoch {
        let keys: Vec<_> = catalogue.creatures.iter().map(|c| c.0.clone()).collect();
        storage::offered(tx, character, epoch, &keys).await?
    } else {
        vec![]
    };
    if let PreyMutation::Command(Request::OfferedToday { slot, after }) = &mutation {
        if !(1..=3).contains(slot) {
            return Ok(Err(Error::InvalidInput.into()));
        }
        let index = usize::from(*slot - 1);
        if !access[index] {
            return refuse(PreyRefusal::SlotLocked);
        }
        if reply.slots[index].state == 0 {
            return refuse(PreyRefusal::WrongSlotState);
        }
        let mut candidates = offered
            .iter()
            .filter(|key| *key > after && !catalogue.unsupported_loot.contains(*key));
        for key in candidates.by_ref().take(wire::MAX_OFFERED_PAGE) {
            let occupied_slot = reply
                .slots
                .iter()
                .filter(|s| s.slot != *slot)
                .find(|s| s.selected == *key || s.creatures.contains(key))
                .map_or(0, |s| s.slot);
            reply.offered_today.push(wire::OfferedCreature {
                creature: key.clone(),
                price_gold: catalogue
                    .rules
                    .pick_again_price(level, key)
                    .map_err(|_| DurabilityError::InvalidStoredState)?,
                occupied_slot,
            });
        }
        if candidates.next().is_some() {
            reply.offered_next = reply
                .offered_today
                .last()
                .map_or_else(String::new, |r| r.creature.clone());
        }
        mask_locked(&mut reply, &access);
        return Ok(Ok((reply, permanent, None)));
    }
    let mut spend = 0_i16;
    let mut fee = 0_u64;
    let mut fee_kind = "NONE";
    let mut fee_slot = None;
    let mut dirty = Vec::new();
    let mut new_offers = Vec::new();
    if delivery.is_none() || slot_purchase.is_some() {
        match &mutation {
            PreyMutation::Initialize => {
                for (i, unlocked) in access.iter().enumerate() {
                    if *unlocked && reply.slots[i].state == 0 && (slot_purchase.is_none() || i == 2)
                    {
                        let exists: bool = sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM game_character_prey_slots WHERE character_id=encode($1,'hex')::uuid AND slot=$2)").bind(character.as_slice()).bind((i + 1) as i16).fetch_one(&mut ***tx).await?;
                        if exists {
                            continue;
                        }
                        let mut black = blacklist(&reply, i);
                        black.extend(offered.iter().cloned());
                        let tier = catalogue
                            .rules
                            .effective_tier(reply.slots[i].chosen_tier, level)
                            .map_err(|_| DurabilityError::InvalidStoredState)?;
                        let list =
                            draw.list(catalogue, tier, usize::from(reply.list_size), &black)?;
                        offered.extend(list.iter().cloned());
                        new_offers.extend(list.iter().cloned());
                        reply.slots[i].creatures = list;
                        reply.slots[i].state = 1;
                        reply.slots[i].free_reroll_at = (now / 1000) as u64;
                        dirty.push(i);
                    }
                }
            }
            PreyMutation::Checkpoint(deltas) => {
                if deltas.is_empty()
                    || deltas.len() > 3
                    || !deltas.windows(2).all(|p| p[0].slot < p[1].slot)
                {
                    return Ok(Err(Error::InvalidInput.into()));
                }
                for delta in deltas {
                    if !(1..=3).contains(&delta.slot)
                        || delta.seconds > HUNTING_SECONDS
                        || delta.loot_gold > i64::MAX as u64
                        || (delta.seconds == 0 && delta.kills == 0 && delta.loot_gold == 0)
                    {
                        return Ok(Err(Error::InvalidInput.into()));
                    }
                    let i = usize::from(delta.slot - 1);
                    let slot = &mut reply.slots[i];
                    if slot.state != 2
                        || slot.selected != delta.creature
                        || slot.selection_epoch != delta.selection_epoch
                    {
                        return Ok(Err(Error::ConflictingOccurrence.into()));
                    }
                    let m = &mut metrics[i];
                    if m.tier == 0 {
                        m.tier = catalogue
                            .rules
                            .creatures
                            .get(&slot.selected)
                            .map_or(0, |value| value.tier);
                    }
                    m.consumed = m
                        .consumed
                        .checked_add(i64::from(delta.seconds.min(slot.hunting_seconds)))
                        .ok_or(DurabilityError::InvalidStoredState)?;
                    m.kills = m
                        .kills
                        .checked_add(i64::from(delta.kills))
                        .ok_or(DurabilityError::InvalidStoredState)?;
                    m.loot_gold = m
                        .loot_gold
                        .checked_add(delta.loot_gold as i64)
                        .ok_or(DurabilityError::InvalidStoredState)?;
                    if delta.seconds > 0 && slot.hunting_seconds <= delta.seconds {
                        storage::record_end(tx, character, &occurrence, slot, m, now, "EXPIRED")
                            .await?;
                        let cost = match slot.option {
                            1 => 1,
                            2 => 5,
                            _ => 0,
                        };
                        *m = storage::Metrics::default();
                        if access[i]
                            && cost > 0
                            && balance - spend >= cost
                            && !catalogue.unsupported_loot.contains(&slot.selected)
                            && catalogue.creatures.iter().any(|c| c.0 == slot.selected)
                        {
                            spend += cost;
                            if slot.option == 1 {
                                set_bonus(slot, bonus_draw.bonus(bonus(slot)));
                            }
                            next_selection(slot)?;
                            slot.hunting_seconds = HUNTING_SECONDS;
                            m.start(
                                now,
                                catalogue
                                    .rules
                                    .creatures
                                    .get(&slot.selected)
                                    .ok_or(DurabilityError::InvalidStoredState)?
                                    .tier,
                                i64::from(cost),
                                0,
                            );
                        } else {
                            slot.state = 1;
                            slot.selected.clear();
                            slot.bonus = 0;
                            slot.grade = 0;
                            slot.percent = 0;
                            slot.option = 0;
                            slot.hunting_seconds = 0;
                            let mut black = blacklist(&reply, i);
                            black.extend(offered.iter().cloned());
                            let tier = catalogue
                                .rules
                                .effective_tier(reply.slots[i].chosen_tier, level)
                                .map_err(|_| DurabilityError::InvalidStoredState)?;
                            let list =
                                draw.list(catalogue, tier, usize::from(reply.list_size), &black)?;
                            offered.extend(list.iter().cloned());
                            new_offers.extend(list.iter().cloned());
                            reply.slots[i].creatures = list;
                        }
                    } else {
                        slot.hunting_seconds -= delta.seconds;
                    }
                    dirty.push(i);
                }
            }
            PreyMutation::Command(request) => {
                let slot_id = match request {
                    Request::ListReroll { slot }
                    | Request::Select { slot, .. }
                    | Request::SelectAny { slot, .. }
                    | Request::BonusReroll { slot }
                    | Request::SetOption { slot, .. }
                    | Request::SetTier { slot, .. }
                    | Request::PickAgain { slot, .. } => *slot,
                    Request::Query | Request::OfferedToday { .. } => {
                        return Ok(Err(Error::InvalidInput.into()));
                    }
                };
                if !(1..=3).contains(&slot_id) {
                    return Ok(Err(Error::InvalidInput.into()));
                }
                let i = usize::from(slot_id - 1);
                if !access[i] {
                    return refuse(PreyRefusal::SlotLocked);
                }
                if reply.slots[i].state == 0 {
                    return refuse(PreyRefusal::WrongSlotState);
                }
                let black = blacklist(&reply, i);
                let size = usize::from(reply.list_size);
                let slot = &mut reply.slots[i];
                let m = &mut metrics[i];
                match request {
                    Request::SetTier { tier, .. } => {
                        if catalogue.rules.check_choice(*tier, level).is_err() {
                            reply.status = wire::STATUS_INVALID_TIER;
                            mask_locked(&mut reply, &access);
                            write_reply_receipt(
                                tx,
                                character,
                                &occurrence,
                                &binding,
                                &reply,
                                root.revision,
                                ReceiptChange::default(),
                            )
                            .await?;
                            return Ok(Ok((reply, permanent, None)));
                        }
                        slot.chosen_tier = *tier;
                    }
                    Request::ListReroll { .. } => {
                        let quote = match RerollQuote::try_from(ListReroll {
                            now: (now / 1000) as u64,
                            free_reroll_at: slot.free_reroll_at,
                            level,
                        }) {
                            Ok(q) => q,
                            Err(_) => return Ok(Err(Error::InvalidInput.into())),
                        };
                        let mut exclusion = black;
                        exclusion.extend(offered.iter().cloned());
                        let tier = catalogue
                            .rules
                            .effective_tier(slot.chosen_tier, level)
                            .map_err(|_| DurabilityError::InvalidStoredState)?;
                        let list = draw.list(catalogue, tier, size, &exclusion)?;
                        // A paid list is a full configured list; depletion refuses before any debit.
                        if list.is_empty() || (quote.gold > 0 && list.len() < size) {
                            reply.status = wire::STATUS_NO_CANDIDATES;
                            mask_locked(&mut reply, &access);
                            write_reply_receipt(
                                tx,
                                character,
                                &occurrence,
                                &binding,
                                &reply,
                                root.revision,
                                ReceiptChange::default(),
                            )
                            .await?;
                            return Ok(Ok((reply, permanent, None)));
                        }
                        storage::record_end(tx, character, &occurrence, slot, m, now, "CANCELLED")
                            .await?;
                        if slot.state == 2 {
                            *m = storage::Metrics::default();
                        }
                        if quote.gold == 0 {
                            m.free_rerolls = m
                                .free_rerolls
                                .checked_add(1)
                                .ok_or(DurabilityError::InvalidStoredState)?;
                        } else {
                            m.gold_rerolls = m
                                .gold_rerolls
                                .checked_add(1)
                                .ok_or(DurabilityError::InvalidStoredState)?;
                        }
                        fee = quote.gold;
                        fee_kind = "LIST_REROLL";
                        slot.free_reroll_at = quote.free_reroll_at;
                        slot.state = 1;
                        slot.selected.clear();
                        slot.hunting_seconds = 0;
                        new_offers.extend(list.iter().cloned());
                        slot.creatures = list;
                    }
                    Request::Select { .. } => {
                        if slot.state != 1 {
                            return refuse(PreyRefusal::WrongSlotState);
                        }
                        let Some(key) = requested_offer else {
                            return refuse(PreyRefusal::NotOffered);
                        };
                        if !catalogue.can_offer(&key) {
                            reply.status = wire::STATUS_CONTENT_UNAVAILABLE;
                            mask_locked(&mut reply, &access);
                            write_reply_receipt(
                                tx,
                                character,
                                &occurrence,
                                &binding,
                                &reply,
                                root.revision,
                                ReceiptChange::default(),
                            )
                            .await?;

                            return Ok(Ok((reply, permanent, None)));
                        }
                        if black.contains(&key) {
                            return refuse(PreyRefusal::AlreadySelected);
                        }
                        m.start(
                            now,
                            catalogue
                                .rules
                                .creatures
                                .get(&key)
                                .ok_or(DurabilityError::InvalidStoredState)?
                                .tier,
                            0,
                            0,
                        );
                        select(slot, key, &mut bonus_draw)?;
                    }
                    Request::SelectAny { creature, .. } => {
                        if slot.state != 1 {
                            return refuse(PreyRefusal::WrongSlotState);
                        }
                        if !catalogue.creatures.iter().any(|c| &c.0 == creature) {
                            return refuse(PreyRefusal::NotOffered);
                        }
                        if black.contains(creature) {
                            return refuse(PreyRefusal::AlreadySelected);
                        }
                        if catalogue.unsupported_loot.contains(creature) {
                            reply.status = wire::STATUS_CONTENT_UNAVAILABLE;
                            mask_locked(&mut reply, &access);
                            write_reply_receipt(
                                tx,
                                character,
                                &occurrence,
                                &binding,
                                &reply,
                                root.revision,
                                ReceiptChange::default(),
                            )
                            .await?;
                            return Ok(Ok((reply, permanent, None)));
                        }
                        spend = 5;
                        m.start(
                            now,
                            catalogue
                                .rules
                                .creatures
                                .get(creature)
                                .ok_or(DurabilityError::InvalidStoredState)?
                                .tier,
                            5,
                            0,
                        );
                        select(slot, creature.clone(), &mut bonus_draw)?;
                    }
                    Request::PickAgain {
                        creature,
                        expected_price_gold,
                        ..
                    } => {
                        if !offered.contains(creature) {
                            reply.status = wire::STATUS_NOT_OFFERED;
                            mask_locked(&mut reply, &access);
                            write_reply_receipt(
                                tx,
                                character,
                                &occurrence,
                                &binding,
                                &reply,
                                root.revision,
                                ReceiptChange::default(),
                            )
                            .await?;
                            return Ok(Ok((reply, permanent, None)));
                        }
                        if black.contains(creature) {
                            reply.status = wire::STATUS_OCCUPIED;
                            mask_locked(&mut reply, &access);
                            write_reply_receipt(
                                tx,
                                character,
                                &occurrence,
                                &binding,
                                &reply,
                                root.revision,
                                ReceiptChange::default(),
                            )
                            .await?;
                            return Ok(Ok((reply, permanent, None)));
                        }
                        if catalogue.unsupported_loot.contains(creature) {
                            reply.status = wire::STATUS_CONTENT_UNAVAILABLE;
                            mask_locked(&mut reply, &access);
                            write_reply_receipt(
                                tx,
                                character,
                                &occurrence,
                                &binding,
                                &reply,
                                root.revision,
                                ReceiptChange::default(),
                            )
                            .await?;
                            return Ok(Ok((reply, permanent, None)));
                        }
                        fee = catalogue
                            .rules
                            .pick_again_price(level, creature)
                            .map_err(|_| DurabilityError::InvalidStoredState)?;
                        if fee != *expected_price_gold {
                            return refuse(PreyRefusal::QuoteChanged);
                        }
                        fee_kind = "PICK_AGAIN";
                        storage::record_end(tx, character, &occurrence, slot, m, now, "REPLACED")
                            .await?;
                        if slot.state == 2 {
                            *m = storage::Metrics::default();
                        }
                        m.start(
                            now,
                            catalogue
                                .rules
                                .creatures
                                .get(creature)
                                .ok_or(DurabilityError::InvalidStoredState)?
                                .tier,
                            0,
                            fee as i64,
                        );
                        select(slot, creature.clone(), &mut bonus_draw)?;
                    }
                    Request::BonusReroll { .. } => {
                        if slot.state != 2 {
                            return refuse(PreyRefusal::WrongSlotState);
                        }
                        if catalogue.unsupported_loot.contains(&slot.selected)
                            || !catalogue.creatures.iter().any(|c| c.0 == slot.selected)
                        {
                            reply.status = wire::STATUS_CONTENT_UNAVAILABLE;
                            mask_locked(&mut reply, &access);
                            write_reply_receipt(
                                tx,
                                character,
                                &occurrence,
                                &binding,
                                &reply,
                                root.revision,
                                ReceiptChange::default(),
                            )
                            .await?;

                            return Ok(Ok((reply, permanent, None)));
                        }
                        storage::record_end(tx, character, &occurrence, slot, m, now, "REPLACED")
                            .await?;
                        *m = storage::Metrics::default();
                        spend = 1;
                        set_bonus(slot, bonus_draw.bonus(bonus(slot)));
                        next_selection(slot)?;
                        slot.hunting_seconds = HUNTING_SECONDS;
                        m.start(
                            now,
                            catalogue
                                .rules
                                .creatures
                                .get(&slot.selected)
                                .ok_or(DurabilityError::InvalidStoredState)?
                                .tier,
                            1,
                            0,
                        );
                    }
                    Request::SetOption { option, .. } => {
                        let cost = match option {
                            0 => 0,
                            1 => 1,
                            2 => 5,
                            _ => return Ok(Err(Error::InvalidInput.into())),
                        };
                        if balance < cost {
                            return refuse(PreyRefusal::InsufficientCards);
                        }
                        slot.option = *option;
                    }
                    Request::Query | Request::OfferedToday { .. } => {
                        return Ok(Err(Error::InvalidInput.into()));
                    }
                }
                dirty.push(i);
            }
        }
    }
    if spend > balance {
        return refuse(PreyRefusal::InsufficientCards);
    }
    if dirty.is_empty() && delivery.is_none() {
        mask_locked(&mut reply, &access);
        return Ok(Ok((reply, permanent, None)));
    }
    if fee > 0 {
        let slot = reply.slots[dirty[0]].slot;
        fee_slot = Some(slot);
        let Some(coins) = coins else {
            return refuse(PreyRefusal::Unavailable);
        };
        let cause = if fee_kind == "PICK_AGAIN" {
            FeeBurnCause::PreyPickAgain { slot, occurrence }
        } else {
            FeeBurnCause::PreyListReroll { slot, occurrence }
        };
        let request = FeeBurnRequest {
            cause,
            fee_gold_units: fee,
            transaction_id: occurrence,
            event_id: fee_id(occurrence),
            occurred_at_unix_ms: now,
            server_build_id: super::super::character_authority::SERVER_BUILD_ID.into(),
            change: coins,
        };
        match burn_fee_in_transaction(tx, &fence, &request).await {
            Ok(FeeBurnOutcome::Burned(_)) => (),
            Err(FeeBurnError::Unavailable(e)) => return Err(e),
            Err(FeeBurnError::InsufficientFunds) => return refuse(PreyRefusal::InsufficientFunds),
            Err(FeeBurnError::CharacterMismatch) => {
                return Ok(Err(Error::AuthorityRejected.into()));
            }
            Err(FeeBurnError::ConflictingOccurrence) => {
                return Ok(Err(Error::ConflictingOccurrence.into()));
            }
            _ => return Ok(Err(Error::InvalidInput.into())),
        }
    }
    if let Some(epoch) = &epoch {
        storage::record_offers(tx, character, &occurrence, epoch, &new_offers).await?;
    }
    let delivery_receipt = if let Some(d) = &delivery {
        if slot_purchase.is_none() {
            sqlx::query("INSERT INTO game_prey_expansion_deliveries(operation_id,character_id,world_id,occurrence,fulfilment_unit_id) VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,encode($3,'hex')::uuid,encode($1,'hex')::uuid,$4)")
                .bind(d.operation_id.as_slice()).bind(character.as_slice()).bind(d.world_id.as_slice()).bind(&d.fulfilment_unit_id).execute(&mut ***tx).await?;
            sqlx::query("INSERT INTO game_character_prey_expansions(character_id,world_id,delivery_operation_id) VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,encode($3,'hex')::uuid)")
                .bind(character.as_slice()).bind(d.world_id.as_slice()).bind(d.operation_id.as_slice()).execute(&mut ***tx).await?;
            reply.expansion_owned = true;
            reply.list_size = catalogue.rules.expanded_list_size;
        }
        Some(
            super::super::store::write_prey_store_receipt(
                tx,
                d.operation_id,
                d.account_id,
                *character,
                d.world_id,
                &d.fulfilment_unit_id,
                recovery_generation,
                slot_purchase,
            )
            .await?,
        )
    } else {
        None
    };
    reply.wildcard_balance = (balance - spend) as u8;
    for i in dirty {
        storage::save(tx, character, &reply.slots[i], &metrics[i]).await?;
    }
    mask_locked(&mut reply, &access);
    write_reply_receipt(
        tx,
        character,
        &occurrence,
        &binding,
        &reply,
        root.revision,
        ReceiptChange {
            wildcards: spend,
            fee,
            fee_kind,
            fee_slot,
            expansion: delivery.is_some() && slot_purchase.is_none(),
        },
    )
    .await?;
    if spend > 0 {
        sqlx::query("INSERT INTO game_account_prey_wildcard_entries(claim_id,account_id,world_id,previous_claim_id,kind,requested,credited,balance_before,balance_after) SELECT encode($3,'hex')::uuid,account_id,world_id,last_claim_id,'SPEND',$4,0,balance,balance-$4 FROM game_account_prey_wildcards WHERE account_id=$1::text::uuid AND world_id=encode($2,'hex')::uuid")
            .bind(account).bind(world.as_bytes().as_slice()).bind(occurrence.as_slice()).bind(spend).execute(&mut ***tx).await?;
        sqlx::query("UPDATE game_account_prey_wildcards SET balance=balance-$4,last_claim_id=encode($3,'hex')::uuid WHERE account_id=$1::text::uuid AND world_id=encode($2,'hex')::uuid").bind(account).bind(world.as_bytes().as_slice()).bind(occurrence.as_slice()).bind(spend).execute(&mut ***tx).await?;
    }
    Ok(Ok((reply, permanent, delivery_receipt)))
}
fn blacklist(reply: &Reply, i: usize) -> Vec<String> {
    reply
        .slots
        .iter()
        .enumerate()
        .filter(|(at, _)| *at != i)
        .flat_map(|(_, s)| {
            s.creatures
                .iter()
                .cloned()
                .chain((!s.selected.is_empty()).then_some(s.selected.clone()))
        })
        .collect()
}
fn retain_eligible_offers(slot: &mut Slot, catalogue: &PreyCatalogue) -> bool {
    if slot.state != 1 {
        return false;
    }
    let before = slot.creatures.len();
    slot.creatures.retain(|key| catalogue.can_offer(key));
    slot.creatures.len() != before
}

fn bonus(slot: &Slot) -> Option<PreyBonus> {
    let kind = match slot.bonus {
        1 => BonusType::Damage,
        2 => BonusType::Reduction,
        3 => BonusType::Experience,
        4 => BonusType::Loot,
        _ => return None,
    };
    Some(PreyBonus {
        kind,
        grade: slot.grade,
        percent: slot.percent,
    })
}
fn set_bonus(slot: &mut Slot, b: PreyBonus) {
    slot.bonus = match b.kind {
        BonusType::Damage => 1,
        BonusType::Reduction => 2,
        BonusType::Experience => 3,
        BonusType::Loot => 4,
    };
    slot.grade = b.grade;
    slot.percent = b.percent;
}
fn next_selection(slot: &mut Slot) -> Result<(), DurabilityError> {
    slot.selection_epoch = slot
        .selection_epoch
        .checked_add(1)
        .filter(|v| *v <= i64::MAX as u64)
        .ok_or(DurabilityError::InvalidStoredState)?;
    Ok(())
}
fn select(slot: &mut Slot, key: String, draw: &mut Draw) -> Result<(), DurabilityError> {
    if slot.bonus == 0 {
        set_bonus(slot, draw.bonus(None));
    }
    slot.creatures.retain(|k| k != &key);
    slot.selected = key;
    slot.state = 2;
    slot.hunting_seconds = HUNTING_SECONDS;
    next_selection(slot)
}
fn fee_id(mut id: [u8; 16]) -> [u8; 16] {
    id[15] ^= 1;
    id
}

#[derive(Default)]
struct ReceiptChange<'a> {
    wildcards: i16,
    fee: u64,
    fee_kind: &'a str,
    fee_slot: Option<u8>,
    expansion: bool,
}

async fn write_reply_receipt(
    tx: &mut Type2Transaction<'_>,
    character: &[u8; 16],
    occurrence: &[u8; 16],
    binding: &[u8],
    reply: &Reply,
    revision: u64,
    change: ReceiptChange<'_>,
) -> Result<(), DurabilityError> {
    let result = wire::encode_reply(reply).map_err(|_| DurabilityError::InvalidStoredState)?;
    write_receipt(tx, character, occurrence, binding, result, revision, change).await
}

async fn write_receipt(
    tx: &mut super::super::item_mint_audit::Type2Transaction<'_>,
    character: &[u8; 16],
    occurrence: &[u8; 16],
    binding: &[u8],
    result: Vec<u8>,
    revision: u64,
    change: ReceiptChange<'_>,
) -> Result<(), DurabilityError> {
    let next = revision
        .checked_add(1)
        .ok_or(DurabilityError::InvalidStoredState)?;
    let fee_kind = if change.fee_kind.is_empty() {
        "NONE"
    } else {
        change.fee_kind
    };
    sqlx::query("INSERT INTO game_character_prey_receipts(character_id,occurrence,request_sha256,result,original_character_revision,committed_character_revision,level_before,level_after,experience_before,experience_after,profile_revision,ruleset_revision,content_revision,simulation_revision,evidence_revision,declaration_revision,policy_revision,reward_revision,wildcards_spent,fee_gold_units,fee_kind,fee_slot,store_expansion) SELECT character_id,encode($2,'hex')::uuid,$3,$4,$5::text::numeric,$6::text::numeric,level,level,total_experience,total_experience,profile_revision,ruleset_revision,content_revision,simulation_revision,evidence_revision,declaration_revision,policy_revision,reward_revision,$7,$8,$9,$10,$11 FROM game_character_progression_state WHERE character_id=encode($1,'hex')::uuid")
        .bind(character.as_slice()).bind(occurrence.as_slice()).bind(binding).bind(result)
        .bind(revision.to_string()).bind(next.to_string()).bind(change.wildcards).bind(change.fee as i64).bind(fee_kind).bind(change.fee_slot.map(i16::from)).bind(change.expansion)
        .execute(&mut ***tx).await?;
    for query in [
        "UPDATE game_character_roots SET character_revision=$2::text::numeric WHERE character_id=encode($1,'hex')::uuid AND character_revision=$3::text::numeric",
        "UPDATE game_character_progression_state SET character_revision=$2::text::numeric WHERE character_id=encode($1,'hex')::uuid AND character_revision=$3::text::numeric",
    ] {
        if sqlx::query(query)
            .bind(character.as_slice())
            .bind(next.to_string())
            .bind(revision.to_string())
            .execute(&mut ***tx)
            .await?
            .rows_affected()
            != 1
        {
            return Err(DurabilityError::InvalidStoredState);
        }
    }
    Ok(())
}

pub(super) fn mask_locked(reply: &mut Reply, access: &[bool; 3]) {
    for slot in &mut reply.slots {
        if !access[usize::from(slot.slot - 1)] {
            slot.state = 0;
        }
    }
}
