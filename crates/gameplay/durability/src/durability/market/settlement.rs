//! Native Market transaction adapter. All SQL mutations go through 0191's definer.
use super::*;
use crate::character_recovery_fence::CharacterRecoveryFenceV1;
use crate::durability::DurabilityRoot;
use crate::durability::character_authority::{ReconciledCharacterAuthority, assert_recovery_fence};
use crate::durability::character_progression::assert_market_item_fence;
use crate::durability::command_replay::{
    CommittedCommandFamily, CommittedCommandKey, encode_receipt_fence,
};
use crate::durability::db::{
    begin_semantic_transaction, bound_periodic_lock_wait, commit_semantic_transaction,
    try_lock_admission_relations,
};
use crate::durability::item_transfer::CurrentCharacterItemFence;
use crate::durability::runtime_scope_assignment::NodeIncarnationProof;
use oteryn_protocol_oteryn::market::{self as wire, MarketReply, MarketRequest};
use prost::Message;
use sha2::{Digest, Sha256};
use std::time::Duration;
use tokio::time::Instant;

/// Reserve time for the dispatcher to send the reply before the native client
/// reaches its ten-second frame deadline.
pub const MARKET_REQUEST_BUDGET: Duration = Duration::from_secs(8);

pub struct MarketMutation {
    pub command: CommandRef,
    pub request: MarketRequest,
    pub definition: Option<super::super::item_mint::TypedDefinitionRef>,
    pub town: u16,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub struct MarketReceiptKey {
    action: u8,
    kind: i16,
    offer: [u8; 16],
    binding: [u8; 32],
}

impl MarketMutation {
    pub fn receipt_key(&self, fence: CurrentCharacterItemFence) -> Result<CommittedCommandKey> {
        let (key, _) = self.receipt_bindings(fence)?;
        Ok(CommittedCommandKey {
            command: self.command,
            fence,
            family: CommittedCommandFamily::Market(key),
        })
    }

    fn receipt_bindings(
        &self,
        fence: CurrentCharacterItemFence,
    ) -> Result<(MarketReceiptKey, [u8; 32])> {
        let action = self.request.action;
        let kind = match action {
            5 | 6 => 1,
            7 => 3,
            8 => 2,
            _ => return Err(invalid()),
        };
        if self.command.game_session_id() != fence.game_session_id {
            return Err(invalid());
        }
        let mut hash = Sha256::new();
        hash.update(b"oteryn:market:v1");
        hash.update(fence.character_id.as_bytes());
        hash.update(fence.runtime_scope.world_id().as_bytes());
        hash.update(wire::encode_request(self.request).map_err(|_| invalid())?);
        if let Some(definition) = &self.definition {
            hash.update(definition.production_key.as_bytes());
            hash.update([0]);
            hash.update(definition.revision_ref.as_bytes());
        }
        let legacy: [u8; 32] = hash.finalize().into();
        // The receipt row already binds the actor and session ordinal. Use the
        // existing request_binding to also prove the issuing generations.
        let mut hash = Sha256::new();
        hash.update(b"oteryn:market:receipt:v2");
        hash.update(legacy);
        hash.update(encode_receipt_fence(fence));
        let binding = hash.finalize().into();
        let offer = if kind == 1 {
            market_transaction(self.command)
        } else {
            self.request.offer
        };
        Ok((
            MarketReceiptKey {
                action,
                kind,
                offer,
                binding,
            },
            legacy,
        ))
    }
}

fn market_transaction(command: CommandRef) -> [u8; 16] {
    let mut hash = Sha256::new();
    hash.update(b"oteryn:market-transaction:v1");
    hash.update(command.game_session_id().as_bytes());
    hash.update(command.command_id().get().to_be_bytes());
    let digest = hash.finalize();
    let mut transaction = [0; 16];
    transaction.copy_from_slice(&digest[..16]);
    transaction[6] = (transaction[6] & 15) | 0x70;
    transaction[8] = (transaction[8] & 63) | 0x80;
    transaction
}

impl MarketReceiptKey {
    /// Only a successful mutation can qualify the pending ordinal for reconnect.
    pub(in crate::durability) async fn read_resume_success_locked(
        self,
        tx: &mut Transaction<'_, Postgres>,
        command: CommandRef,
        fence: CurrentCharacterItemFence,
    ) -> Result<Option<MarketReply>> {
        let reply = self
            .read_outcome(tx, command, fence, self.binding)
            .await?
            .map(|outcome| self.decode_outcome(&outcome))
            .transpose()?;
        Ok(reply.filter(|reply| reply.code == 1))
    }

    async fn read_outcome(
        self,
        tx: &mut Transaction<'_, Postgres>,
        command: CommandRef,
        fence: CurrentCharacterItemFence,
        binding: [u8; 32],
    ) -> Result<Option<Vec<u8>>> {
        sqlx::query_scalar(
            "SELECT outcome FROM game_market_operations
             WHERE occurrence = decode('0101','hex') || $1 || $2
               AND world_id = encode($3,'hex')::uuid AND actor = encode($4,'hex')::uuid
               AND kind = $5 AND request_binding = $6",
        )
        .bind(command.game_session_id().as_bytes().as_slice())
        .bind(command.command_id().get().to_be_bytes().as_slice())
        .bind(fence.runtime_scope.world_id().as_bytes().as_slice())
        .bind(fence.character_id.as_bytes().as_slice())
        .bind(self.kind)
        .bind(binding.as_slice())
        .fetch_optional(&mut **tx)
        .await
        .map_err(Into::into)
    }

    fn decode_outcome(self, outcome: &[u8]) -> Result<MarketReply> {
        let [code @ (1..=10 | 15), offer @ ..] = outcome else {
            return Err(invalid());
        };
        if offer != self.offer {
            return Err(invalid());
        }
        Ok(MarketReply {
            action: self.action,
            code: *code,
            offer: self.offer,
            rows: Vec::new(),
        })
    }
}

pub struct MarketPage {
    pub offers: Vec<(Offer, Option<u32>)>,
    pub settlement_pending: bool,
}

pub fn market_retryable(error: &DurabilityError) -> bool {
    error.is_holder_unavailable() || matches!(
        error,
        DurabilityError::RootPassDeadlineExceeded
            | DurabilityError::CommitTransactionTimeout
            | DurabilityError::Database(crate::durability::SqlxFailureClass::RetryableStatement)
    )
}

impl DurabilityRoot {
    /// Recovery, full current session/lease/node fence, then the sole SQL owner.
    /// A lost commit acknowledgement is retried using the same CommandRef and binding.
    #[allow(clippy::too_many_arguments)]
    pub async fn commit_market(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        node: &NodeIncarnationProof,
        fence: CurrentCharacterItemFence,
        command: CommandRef,
        request: MarketRequest,
        definition: Option<super::super::item_mint::TypedDefinitionRef>,
        town: u16,
    ) -> Result<MarketReply> {
        self.commit_market_checked(
            authority,
            node,
            fence,
            MarketMutation { command, request, definition, town },
            Instant::now() + MARKET_REQUEST_BUDGET,
            &|| None,
        ).await
    }

    /// Requalify runtime admission after SQL has obtained its locks and prepared
    /// the write. A refusal rolls the complete write back before replying.
    pub async fn commit_market_checked(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        node: &NodeIncarnationProof,
        fence: CurrentCharacterItemFence,
        mutation: MarketMutation,
        end: Instant,
        mut reprove: &(dyn Fn() -> Option<u8> + Sync),
    ) -> Result<MarketReply> {
        let (receipt, legacy_binding) = mutation.receipt_bindings(fence)?;
        let MarketMutation { command, request, definition, town } = mutation;
        let recovery = authority
            .record_for(self)
            .map_err(|_| DurabilityError::Unavailable)?;
        let node = node.clone();
        let transaction = market_transaction(command);
        let MarketReceiptKey {
            offer,
            kind,
            binding,
            ..
        } = receipt;
        let placement = if matches!(request.action, 5 | 6) {
            let side = if request.action == 5 {
                Side::Buy
            } else {
                Side::Sell
            };
            Some(
                rules::plan_placement(side, request.amount, request.price)
                    .map_err(|_| invalid())?,
            )
        } else {
            None
        };
        let fee_cause = if kind == 1 {
            Some(
                super::super::item_fee_burn_audit::OneItemFeeBurnCauseV1 {
                    cause: Some(
                        super::super::item_fee_burn::FeeBurnCause::MarketFee {
                            offer,
                            occurrence: transaction,
                        }
                        .audit(),
                    ),
                }
                .encode_to_vec(),
            )
        } else {
            None
        };
        let (key, revision) = definition
            .map(|d| (d.production_key, d.revision_ref))
            .unwrap_or_default();
        self.issue_ready_semantic_pass_by(end).await?
            .run_with_context(&mut reprove, move |holder,deadline,reprove|Box::pin(async move {
            let mut tx=begin_semantic_transaction(holder,deadline).await?;
            assert_recovery_fence(&mut tx,&recovery).await?;
            try_lock_admission_relations(&mut tx).await?;
            assert_market_item_fence(&mut tx,&fence,&node).await?.map_err(|_|DurabilityError::InvalidStoredState)?;
            // Keep live retries of pre-upgrade receipts compatible. Only a
            // generation-bound receipt is eligible for continuity recovery.
            let outcome = if let Some(outcome) = receipt.read_outcome(&mut tx, command, fence, legacy_binding).await? {
                outcome
            } else {
                sqlx::query_scalar("SELECT game_market_write(encode($1,'hex')::uuid,encode($2,'hex')::uuid,encode($3,'hex')::uuid,$4::text::numeric,$5::text::numeric,$6::text::numeric,encode($7,'hex')::uuid,$8,encode($9,'hex')::uuid,$10,$11,$12,$13,$14,$15,$16,$17,$18)")
                .bind(fence.runtime_scope.world_id().as_bytes().as_slice()).bind(fence.character_id.as_bytes().as_slice()).bind(fence.game_session_id.as_bytes().as_slice())
                .bind(fence.connection_generation.get().to_string()).bind(fence.character_lease_generation.to_string()).bind(command.command_id().get().to_string())
                .bind(transaction.as_slice()).bind(kind).bind(offer.as_slice()).bind(key).bind(revision).bind(if request.action==5 {1_i16}else{2_i16})
                .bind(i32::try_from(request.amount).map_err(|_|invalid())?).bind(i64::try_from(request.price).map_err(|_|invalid())?).bind(request.anonymous).bind(i32::from(town)).bind(binding.as_slice()).bind(fee_cause)
                .fetch_one(&mut *tx).await?
            };
            let reply = receipt.decode_outcome(&outcome)?;
            if let Some(plan)=placement.filter(|_|reply.code==1) {
                let values=sqlx::query("SELECT fee,escrow_delta FROM game_market_settlements WHERE transaction_id=encode($1,'hex')::uuid AND kind=1 LIMIT 1").bind(transaction.as_slice()).fetch_one(&mut *tx).await?;
                if values.try_get::<i64,_>("fee")?!=i64::try_from(plan.fee).map_err(|_|invalid())?
                    || values.try_get::<i64,_>("escrow_delta")?!=i64::try_from(plan.escrow).map_err(|_|invalid())?
                    || plan.total!=u64::from(request.amount)*request.price {return Err(invalid());}
            }
            if let Some(code) = reprove() {
                tx.rollback().await?;
                return Ok(MarketReply { action: 0, code, offer: [0; 16], rows: Vec::new() });
            }
            commit_semantic_transaction(tx,deadline).await?;
            Ok(reply)
        })).await
    }
}

impl DurabilityRoot {
    /// Private bounded projection, after the same recovery and native session fences.
    pub async fn query_market(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        node: &NodeIncarnationProof,
        fence: CurrentCharacterItemFence,
        request: MarketRequest,
        definition_key: String,
    ) -> Result<Vec<(Offer, Option<u32>)>> {
        Ok(self.query_market_by(
            authority, node, fence, request, definition_key, (Instant::now() + MARKET_REQUEST_BUDGET, &|| true),
        ).await?.offers)
    }

    pub async fn query_market_by(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        node: &NodeIncarnationProof,
        fence: CurrentCharacterItemFence,
        request: MarketRequest,
        definition_key: String,
        (end, reprove): (Instant, &(dyn Fn() -> bool + Sync)),
    ) -> Result<MarketPage> {
        wire::encode_request(request).map_err(|_| invalid())?;
        if !matches!(request.action, 1..=4 | 8) {
            return Err(invalid());
        }
        let recovery = authority
            .record_for(self)
            .map_err(|_| DurabilityError::Unavailable)?;
        let world = fence.runtime_scope.world_id();
        let personal = matches!(request.action, 3 | 4);
        if personal {
            // Leave a full ordinary pass for the final fenced page, including
            // a fresh observation of any offers that still occupy slots.
            let settle_by = end - crate::durability::db::DB_PASS_DEADLINE;
            match self.expire_personal_offers(&recovery, node, fence, settle_by, reprove).await {
                Ok(()) | Err(DurabilityError::CommitOutcomeUnknown) => {}
                Err(error) if market_retryable(&error) => {}
                Err(error) => return Err(error),
            }
        }
        let pass = self.issue_ready_semantic_pass_by(end).await?;
        let node = node.clone();
        pass.run(move |holder,deadline|Box::pin(async move {
            let mut tx=begin_semantic_transaction(holder,deadline).await?;
            assert_market_query_fence(&mut tx, &recovery, &fence, &node).await?;
            if !personal {
                advance_jobs(&mut tx, world).await?;
            }
            let rows = if request.action == 8 {
                sqlx::query("SELECT offer_id::text,world_id::text,definition_key,definition_revision,side,account_id::text,character_id::text,piece_price::text,amount,remaining,anonymous,created_at_us,expires_at_us,state,ended_as,escrow_gold::text,held_credit_gold::text,matching_pending,NULL::integer AS history_amount FROM game_market_offers WHERE offer_id=encode($1,'hex')::uuid AND world_id=encode($2,'hex')::uuid LIMIT 1")
                    .bind(request.offer.as_slice()).bind(fence.runtime_scope.world_id().as_bytes().as_slice()).fetch_all(&mut *tx).await?
            } else if request.action == 4 {
                sqlx::query("SELECT o.offer_id::text,o.world_id::text,o.definition_key,o.definition_revision,o.side,o.account_id::text,o.character_id::text,o.piece_price::text,o.amount,o.remaining,o.anonymous,o.created_at_us,o.expires_at_us,o.state,o.ended_as,o.escrow_gold::text,o.held_credit_gold::text,o.matching_pending,h.amount AS history_amount FROM game_market_history h JOIN game_market_offers o USING(offer_id) WHERE h.character_id=encode($1,'hex')::uuid AND o.world_id=encode($2,'hex')::uuid ORDER BY h.occurred_at_us DESC,h.transaction_id DESC LIMIT least(32,600-$3) OFFSET $3")
                    .bind(fence.character_id.as_bytes().as_slice()).bind(fence.runtime_scope.world_id().as_bytes().as_slice()).bind(i64::from(request.page)*32).fetch_all(&mut *tx).await?
            } else if visible_offset(request.action, request.page).is_none() {
                Vec::new()
            } else if request.action == 2 {
                sqlx::query("WITH visible AS (SELECT o.*,row_number() OVER(PARTITION BY side ORDER BY CASE WHEN side=2 THEN piece_price END ASC,CASE WHEN side=1 THEN piece_price END DESC,created_at_us,offer_id) AS side_row FROM game_market_offers o WHERE world_id=encode($1,'hex')::uuid AND definition_key=$2 AND state=1 AND expires_at_us>floor(extract(epoch FROM clock_timestamp())*1000000)::bigint) SELECT o.offer_id::text,o.world_id::text,o.definition_key,o.definition_revision,o.side,o.account_id::text,o.character_id::text,o.piece_price::text,o.amount,o.remaining,o.anonymous,o.created_at_us,o.expires_at_us,o.state,o.ended_as,o.escrow_gold::text,o.held_credit_gold::text,o.matching_pending,NULL::integer AS history_amount FROM visible o WHERE side_row<=$3 ORDER BY side,CASE WHEN side=2 THEN piece_price END ASC,CASE WHEN side=1 THEN piece_price END DESC,created_at_us,offer_id LIMIT 32 OFFSET $4")
                    .bind(fence.runtime_scope.world_id().as_bytes().as_slice()).bind(definition_key).bind(i64::from(MAX_VISIBLE_OFFERS_PER_ITEM_SIDE)).bind(visible_offset(request.action,request.page).ok_or_else(invalid)?).fetch_all(&mut *tx).await?
            } else if request.action == 3 {
                // An offer still consumes a placement slot until settlement changes its state.
                sqlx::query("WITH visible AS (SELECT o.*,row_number() OVER(PARTITION BY side ORDER BY created_at_us DESC,offer_id DESC) AS side_row FROM game_market_offers o WHERE world_id=encode($1,'hex')::uuid AND character_id=encode($2,'hex')::uuid AND state=1)
                    SELECT o.offer_id::text,o.world_id::text,o.definition_key,o.definition_revision,o.side,o.account_id::text,o.character_id::text,o.piece_price::text,o.amount,o.remaining,o.anonymous,o.created_at_us,o.expires_at_us,o.state,o.ended_as,o.escrow_gold::text,o.held_credit_gold::text,o.matching_pending,NULL::integer AS history_amount FROM visible o WHERE side_row<=$3 ORDER BY side,created_at_us DESC,offer_id DESC LIMIT 32 OFFSET $4")
                    .bind(fence.runtime_scope.world_id().as_bytes().as_slice()).bind(fence.character_id.as_bytes().as_slice()).bind(i64::from(MAX_VISIBLE_OWN_OFFERS_PER_SIDE)).bind(visible_offset(request.action,request.page).ok_or_else(invalid)?).fetch_all(&mut *tx).await?
            } else {
                Vec::new()
            };
            let offers=rows.iter().map(|row| Ok((decode(row)?,row.try_get::<Option<i32>,_>("history_amount")?.map(|n|u32::try_from(n).map_err(|_|invalid())).transpose()?))).collect::<Result<Vec<_>>>()?;
            let settlement_pending = personal && sqlx::query_scalar(
                "SELECT EXISTS(SELECT 1 FROM game_market_offers
                 WHERE world_id=encode($1,'hex')::uuid AND character_id=encode($2,'hex')::uuid
                   AND state=1 AND expires_at_us<=floor(extract(epoch FROM statement_timestamp())*1000000)::bigint)"
            )
            .bind(world.as_bytes().as_slice()).bind(fence.character_id.as_bytes().as_slice())
            .fetch_one(&mut *tx).await?;
            if personal {
                super::super::db::commit_semantic_read(tx,deadline).await?;
            } else {
                commit_semantic_transaction(tx,deadline).await?;
            }
            Ok(MarketPage { offers, settlement_pending })
        })).await
    }

    async fn expire_personal_offers(
        &self,
        recovery: &CharacterRecoveryFenceV1,
        node: &NodeIncarnationProof,
        fence: CurrentCharacterItemFence,
        end: Instant,
        reprove: &(dyn Fn() -> bool + Sync),
    ) -> Result<()> {
        let world = fence.runtime_scope.world_id();
        let mut context = (recovery, node);
        // One statement fixes the cutoff. Each offer is atomic, with every
        // checkout and transaction bounded by the shared settlement cutoff.
        let offers: Vec<String> = self
            .issue_ready_semantic_pass_by(end)
            .await?
            .run_with_context(&mut context, move |holder, deadline, (recovery, node)| {
                Box::pin(async move {
                    let mut tx = begin_semantic_transaction(holder, deadline).await?;
                    assert_market_query_fence(&mut tx, recovery, &fence, node).await?;
                    let offers = sqlx::query_scalar(
                        "SELECT offer_id::text FROM game_market_offers
                         WHERE world_id=encode($1,'hex')::uuid AND character_id=encode($2,'hex')::uuid
                           AND state=1 AND expires_at_us<=floor(extract(epoch FROM statement_timestamp())*1000000)::bigint
                         ORDER BY expires_at_us,offer_id LIMIT 100",
                    )
                    .bind(world.as_bytes().as_slice())
                    .bind(fence.character_id.as_bytes().as_slice())
                    .fetch_all(&mut *tx)
                    .await?;
                    commit_semantic_transaction(tx, deadline).await?;
                    Ok(offers)
                })
            })
            .await?;

        let mut context = (recovery, node, reprove);
        for offer in offers {
            let offer = uuid_text(&offer)?;
            let proceed = self.issue_ready_semantic_pass_by(end)
                .await?
                .with_market_expiry_budget(end)
                .run_with_context(&mut context, move |holder, deadline, (recovery, node, reprove)| {
                    Box::pin(async move {
                        let mut tx = begin_semantic_transaction(holder, deadline).await?;
                        assert_market_query_fence(&mut tx, recovery, &fence, node).await?;
                        // The definer owns the book lock. A busy book leaves the
                        // offer open for another pass without undoing earlier expiries.
                        bound_periodic_lock_wait(&mut tx).await?;
                        match expire_offer(&mut tx, world, offer).await {
                            Ok(()) if reprove() => {
                                commit_semantic_transaction(tx, deadline).await?;
                                Ok(true)
                            }
                            Ok(()) => {
                                tx.rollback().await?;
                                Ok(false)
                            }
                            Err(sqlx::Error::Database(error))
                                if error.code().as_deref() == Some("55P03") =>
                            {
                                tx.rollback().await?;
                                Ok(true)
                            }
                            Err(error) => Err(error.into()),
                        }
                    })
                })
                .await?;
            if !proceed {
                break;
            }
        }
        Ok(())
    }
}

async fn assert_market_query_fence(
    tx: &mut Transaction<'_, Postgres>,
    recovery: &CharacterRecoveryFenceV1,
    fence: &CurrentCharacterItemFence,
    node: &NodeIncarnationProof,
) -> Result<()> {
    assert_recovery_fence(tx, recovery).await?;
    try_lock_admission_relations(tx).await?;
    assert_market_item_fence(tx, fence, node)
        .await?
        .map_err(|_| invalid())?;
    Ok(())
}

/// Crystal bounds the item book at 700 offers per side and My Offers at
/// 1,000 per side (`src/io/iomarket.hpp:33-34`). These are projection bounds:
/// placement continues to use Global's 100-total rule.
fn visible_offset(action: u8, page: u32) -> Option<i64> {
    let per_side = match action {
        2 => MAX_VISIBLE_OFFERS_PER_ITEM_SIDE,
        3 => MAX_VISIBLE_OWN_OFFERS_PER_SIDE,
        1 | 4 => return Some(i64::from(page) * 32),
        _ => return None,
    };
    let offset = page.checked_mul(32)?;
    (offset < per_side * 2).then_some(i64::from(offset))
}

async fn advance_jobs(
    tx: &mut Transaction<'_, Postgres>,
    world: crate::foundation::WorldId,
) -> Result<bool> {
    let rows = sqlx::query("SELECT o.offer_id::text,o.state,o.definition_key,o.matching_pending,o.expires_at_us<=floor(extract(epoch FROM clock_timestamp())*1000000)::bigint AS expired FROM game_market_offers o LEFT JOIN game_account_bank_balances b ON b.account_id=o.account_id AND b.world_id=o.world_id WHERE o.world_id=encode($1,'hex')::uuid AND ((o.state=1 AND o.expires_at_us<=floor(extract(epoch FROM clock_timestamp())*1000000)::bigint) OR (o.state=5 AND NOT EXISTS(SELECT 1 FROM game_market_operations attempted WHERE attempted.occurrence=decode('0102','hex')||uuid_send(o.offer_id)||decode('03','hex')||int8send(floor(extract(epoch FROM clock_timestamp())/86400)::bigint)) AND (o.held_credit_gold+coalesce(b.balance,0)<=9000000000000000 OR EXISTS(SELECT 1 FROM game_item_market_escrow_locations e WHERE e.offer_id=o.offer_id))) OR (o.state=1 AND o.matching_pending)) ORDER BY o.expires_at_us,o.offer_id LIMIT 100")
        .bind(world.as_bytes().as_slice()).fetch_all(&mut **tx).await?;
    for row in rows {
        let offer = uuid_text(row.try_get("offer_id")?)?;
        let book=sqlx::query("SELECT 1 FROM game_market_books WHERE world_id=encode($1,'hex')::uuid AND definition_key=$2 FOR UPDATE SKIP LOCKED")
            .bind(world.as_bytes().as_slice()).bind(row.try_get::<String,_>("definition_key")?).fetch_optional(&mut **tx).await?;
        if book.is_none() {
            continue;
        }

        // The book serializes native writers. Compare the current state under that lock,
        // since a candidate selected earlier can have become a no-op while waiting.
        let snapshot = "SELECT state,remaining,held_credit_gold::text,matching_pending,(SELECT count(*) FROM game_item_market_escrow_locations e WHERE e.offer_id=o.offer_id) FROM game_market_offers o WHERE offer_id=encode($1,'hex')::uuid";
        let before: (i16, i32, String, bool, i64) = sqlx::query_as(snapshot)
            .bind(offer.as_slice())
            .fetch_one(&mut **tx)
            .await?;
        if before.3 && !row.try_get::<bool, _>("expired")? {
            sqlx::query("SELECT game_market_match(encode($1,'hex')::uuid,encode($2,'hex')::uuid)")
                .bind(world.as_bytes().as_slice())
                .bind(offer.as_slice())
                .execute(&mut **tx)
                .await?;
        } else if before.0 == 5 {
            sqlx::query(
                "SELECT game_market_release(encode($1,'hex')::uuid,encode($2,'hex')::uuid)",
            )
            .bind(world.as_bytes().as_slice())
            .bind(offer.as_slice())
            .execute(&mut **tx)
            .await?;
        } else if before.0 == 1 && row.try_get::<bool, _>("expired")? {
            expire_offer(tx, world, offer).await?;
        } else {
            continue;
        }
        let after: (i16, i32, String, bool, i64) = sqlx::query_as(snapshot)
            .bind(offer.as_slice())
            .fetch_one(&mut **tx)
            .await?;
        if before != after {
            return Ok(true);
        }
    }
    Ok(false)
}

/// Expires one offer through the same atomic writer as cancellation. Crystal
/// `src/io/iomarket.cpp:174-237` returns sell escrow to the Inbox and buy escrow to the bank.
async fn expire_offer(
    tx: &mut Transaction<'_, Postgres>,
    world: crate::foundation::WorldId,
    offer: [u8; 16],
) -> Result<(), sqlx::Error> {
    sqlx::query("SELECT game_market_write(encode($1,'hex')::uuid,NULL,NULL,NULL,NULL,NULL,game_market_identity(encode($2,'hex')::uuid,'expire'),4::smallint,encode($2,'hex')::uuid,NULL,NULL,NULL,NULL,NULL,NULL,NULL,sha256($2),NULL)")
        .bind(world.as_bytes().as_slice())
        .bind(offer.as_slice())
        .execute(&mut **tx)
        .await?;
    Ok(())
}

impl DurabilityRoot {
    /// One restart-safe World step, authorized by current recovery and node ownership.
    pub async fn advance_market(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        node: &NodeIncarnationProof,
        world: crate::foundation::WorldId,
    ) -> Result<bool> {
        self.advance_market_by(authority, node, world, Instant::now() + crate::durability::db::DB_PASS_DEADLINE).await
    }

    pub async fn advance_market_by(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        node: &NodeIncarnationProof,
        world: crate::foundation::WorldId,
        end: Instant,
    ) -> Result<bool> {
        let recovery = authority
            .record_for(self)
            .map_err(|_| DurabilityError::Unavailable)?;
        let node = node.clone();
        self.issue_ready_semantic_pass_by(end).await?.run(move |holder,deadline|Box::pin(async move {
            let mut tx=begin_semantic_transaction(holder,deadline).await?;
            assert_recovery_fence(&mut tx,&recovery).await?;
            try_lock_admission_relations(&mut tx).await?;
            if !super::super::runtime_scope_assignment::prove_current_incarnation(&mut tx,&node).await? {return Err(DurabilityError::Unavailable);}
            let fact=node.fact();
            let current=sqlx::query("SELECT 1 FROM game_runtime_scope_assignments WHERE world_id=encode($1,'hex')::uuid AND scope_kind=1 AND holder_node_id=encode($2,'hex')::uuid AND holder_registration_revision=$3::text::numeric AND state=1 ORDER BY scope_key LIMIT 1 FOR SHARE")
                .bind(world.as_bytes().as_slice()).bind(fact.node_id().as_bytes().as_slice()).bind(fact.registration_revision().to_string()).fetch_optional(&mut *tx).await?;
            if current.is_none() {return Err(DurabilityError::Unavailable);}
            let progress=advance_jobs(&mut tx,world).await?;
            commit_semantic_transaction(tx,deadline).await?;
            Ok(progress)
        })).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn market_fee_cause_binds_offer_and_occurrence() {
        let mut offer = [1; 16];
        offer[6] = 0x70;
        offer[8] = 0x80;
        let mut occurrence = offer;
        occurrence[15] = 2;
        let cause =
            super::super::super::item_fee_burn::FeeBurnCause::MarketFee { offer, occurrence };
        let wire = super::super::super::item_fee_burn_audit::OneItemFeeBurnCauseV1 {
            cause: Some(cause.audit()),
        }
        .encode_to_vec();
        let expected = [
            vec![0x32, 0x24, 0x0a, 0x10],
            offer.to_vec(),
            vec![0x12, 0x10],
            occurrence.to_vec(),
        ]
        .concat();
        assert_eq!(wire, expected);
    }

    #[test]
    fn market_projection_bounds_do_not_reduce_placement_capacity() {
        assert_eq!(MAX_OPEN_OFFERS, 100);
        assert_eq!(visible_offset(2, 43), Some(1_376));
        assert_eq!(visible_offset(2, 44), None);
        assert_eq!(visible_offset(3, 62), Some(1_984));
        assert_eq!(visible_offset(3, 63), None);
    }
    #[test]
    fn daily_release_receipt_does_not_starve_later_market_jobs()
    -> crate::bestiary_postgres_harness::TestResult {
        use crate::bestiary_postgres_harness::{
            self as harness, CHARACTER, Harness, TestResult, WORLD, id,
        };
        let Some(admin) = harness::configured_admin() else {
            return Ok(());
        };
        std::thread::Builder::new().stack_size(64 << 20).spawn(move || {
            (|| -> TestResult {
                harness::runtime()?.block_on(async move {
                    let h = Harness::create(admin, "marketreleasejobs", false).await?;
                    let mut tx = h.pool.begin().await?;
                    // Administrative fixture: an earlier release returned the items but left
                    // held credit. The balance now permits credit, while today's receipt remains.
                    sqlx::query("SET LOCAL session_replication_role=replica").execute(&mut *tx).await?;
                    sqlx::query("INSERT INTO game_market_books(world_id,definition_key) VALUES(encode($1,'hex')::uuid,'fixture:release.jobs')")
                        .bind(id(WORLD).as_slice()).execute(&mut *tx).await?;
                    sqlx::query("INSERT INTO game_market_offers(offer_id,world_id,definition_key,definition_revision,side,account_id,character_id,piece_price,amount,remaining,created_at_us,expires_at_us,state,ended_as,escrow_gold,held_credit_gold,ended_at_us,end_sequence) SELECT encode($1,'hex')::uuid,world_id,'fixture:release.jobs','definition-r1',2,account_id,character_id,100,10,10,0,2592000000000,5,3,0,1000,1,1 FROM game_character_roots WHERE character_id=encode($2,'hex')::uuid")
                        .bind(id(70).as_slice()).bind(id(CHARACTER).as_slice()).execute(&mut *tx).await?;
                    sqlx::query("INSERT INTO game_market_operations VALUES(encode($1,'hex')::uuid,decode('0102','hex')||$2||decode('03','hex')||int8send(floor(extract(epoch FROM clock_timestamp())/86400)::bigint),encode($3,'hex')::uuid,6,NULL,sha256($2),decode('01','hex')||$2)")
                        .bind(id(WORLD).as_slice()).bind(id(70).as_slice()).bind(id(71).as_slice()).execute(&mut *tx).await?;
                    sqlx::query("INSERT INTO game_market_offers(offer_id,world_id,definition_key,definition_revision,side,account_id,character_id,piece_price,amount,remaining,created_at_us,expires_at_us,state,escrow_gold,held_credit_gold,matching_pending) SELECT encode($1,'hex')::uuid,world_id,'fixture:release.jobs','definition-r1',2,account_id,character_id,100,10,10,n,n+2592000000000,1,0,0,true FROM game_character_roots CROSS JOIN LATERAL (SELECT floor(extract(epoch FROM clock_timestamp())*1000000)::bigint AS n) clock WHERE character_id=encode($2,'hex')::uuid")
                        .bind(id(72).as_slice()).bind(id(CHARACTER).as_slice()).execute(&mut *tx).await?;
                    tx.commit().await?;
                    let mut tx = h.pool.begin().await?;
                    let world = crate::foundation::WorldId::decode(&id(WORLD))?;
                    assert!(advance_jobs(&mut tx, world).await?);
                    let pending: bool = sqlx::query_scalar("SELECT matching_pending FROM game_market_offers WHERE offer_id=encode($1,'hex')::uuid")
                        .bind(id(72).as_slice()).fetch_one(&mut *tx).await?;
                    assert!(!pending, "a receipted held-credit retry starved the later job");
                    assert!(!advance_jobs(&mut tx, world).await?, "an already receipted retry is not progress");
                    tx.rollback().await?;
                    h.cleanup().await
                })
            })().map_err(|error| error.to_string())
        })?.join().map_err(|_| "market job test thread failed")?.map_err(Into::into)
    }
}
