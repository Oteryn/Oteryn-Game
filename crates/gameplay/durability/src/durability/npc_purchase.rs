//! Durable NPC participant. Only lower-layer request and operation traits cross this boundary.
use super::character_authority::{ReconciledCharacterAuthority, assert_recovery_fence};
use super::character_progression::{
    CharacterProgressionError, CurrentCharacterGameplayFence, assert_gameplay_fence, numeric_u64,
    state_matches_root, uuid_text,
};
use super::db::{
    begin_semantic_transaction, begin_type2_transaction, commit_semantic_read,
    lock_admission_relations,
};
use super::item_fee_burn::{
    FeeBurnCause, FeeBurnError, FeeBurnRequest, FeeChangeFacts, burn_fee_in_transaction,
};
use super::item_mint_audit::{Type2Transaction, check_uuid_v7};
use super::runtime_scope_assignment::NodeIncarnationProof;
use super::{DurabilityError, DurabilityRoot};
use crate::domain::{CharacterId, CharacterRevision};
use crate::foundation::CommandRef;
use sqlx::Row;

mod phoenix;
mod quest_stage;
mod receipt;
mod recovery;
pub use quest_stage::{QuestBlessingOffer, quest_blessing_price};
pub(super) use receipt::load_by_command;
pub(super) use recovery::verify_purchase_integrity;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PurchaseService {
    Promotion(String),
    Blessing(String),
}
impl PurchaseService {
    pub fn key(&self) -> &str {
        match self {
            Self::Promotion(key) | Self::Blessing(key) => key,
        }
    }
    fn kind(&self) -> i16 {
        match self {
            Self::Promotion(_) => 2,
            Self::Blessing(_) => 3,
        }
    }
}

#[derive(Debug, Clone)]
pub struct NpcPurchaseRequest {
    pub command: CommandRef,
    pub occurrence: [u8; 16],
    pub transaction_id: [u8; 16],
    pub event_id: [u8; 16],
    pub account: [u8; 16],
    pub npc_key: String,
    pub npc_identity: [u8; 16],
    pub npc_generation: u64,
    pub service: PurchaseService,
    pub quest_stage: Option<QuestBlessingOffer>,
    pub coins: FeeChangeFacts,
    pub expected_backpack: Option<[u8; 16]>,
    pub occurred_at_unix_ms: i64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PurchaseRefusal {
    NotEligible,
    AlreadyHeld,
    PartialOwnership,
    PremiumRequired,
    InsufficientFunds,
    QuestOfferChanged,
}

#[derive(Debug, Clone)]
pub struct PurchaseReceipt {
    pub character: CharacterId,
    pub original_revision: CharacterRevision,
    pub committed_revision: CharacterRevision,
    pub npc_identity: [u8; 16],
    pub npc_generation: u64,
    pub service: PurchaseService,
    pub price: u64,
    pub quest_transition: Option<String>,
}

#[derive(Debug, Clone)]
pub enum PurchaseOutcome {
    Committed(PurchaseReceipt),
    Refused(PurchaseRefusal),
}

/// The native Premium owner borrows its status inside the same physical transaction.
/// An error rolls the participant back; no nested transaction or savepoint is admitted.
pub trait NpcPurchaseGate: Sync {
    fn authorize(
        &self,
        tx: &mut Type2Transaction<'_>,
        account: [u8; 16],
        service: &PurchaseService,
    ) -> impl Future<Output = Result<bool, DurabilityError>> + Send;

    fn authorize_quest_premium(
        &self,
        _tx: &mut Type2Transaction<'_>,
        _account: [u8; 16],
    ) -> impl Future<Output = Result<bool, DurabilityError>> + Send {
        std::future::ready(Ok(false))
    }
}

impl DurabilityRoot {
    /// Sample the same fenced world policy used by death before a fresh Store debit.
    pub async fn store_twist_of_fate_available(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        node: &NodeIncarnationProof,
        fence: CurrentCharacterGameplayFence,
    ) -> Result<bool, DurabilityError> {
        let recovery = authority
            .record_for(self)
            .map_err(|_| DurabilityError::Unavailable)?;
        let node = node.clone();
        let root = self.clone();
        self.try_issue_semantic_pass()?
            .run(move |holder, deadline| {
                Box::pin(async move {
                    let mut tx = begin_semantic_transaction(holder, deadline).await?;
                    assert_recovery_fence(&mut tx, &recovery).await?;
                    lock_admission_relations(&mut tx).await?;
                    if assert_gameplay_fence(&mut tx, &fence, &node)
                        .await?
                        .is_err()
                    {
                        return Err(DurabilityError::Unavailable);
                    }
                    let policy = super::spell_field_policy::read_world_field_policy_in_transaction(
                        &mut tx,
                        &root,
                        fence.runtime_scope,
                        fence.scope_ownership_generation.get(),
                    )
                    .await?;
                    let allowed = policy
                        .is_none_or(|policy| !policy.bind(&tx).mode().combat_type().is_retro());
                    commit_semantic_read(tx, deadline).await?;
                    Ok(allowed)
                })
            })
            .await
    }

    pub(super) async fn commit_npc_purchase<G: NpcPurchaseGate>(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        node: &NodeIncarnationProof,
        fence: CurrentCharacterGameplayFence,
        request: NpcPurchaseRequest,
        gate: &G,
    ) -> Result<PurchaseOutcome, CharacterProgressionError> {
        let recovery = authority
            .record_for(self)
            .map_err(|_| CharacterProgressionError::AuthorityRejected)?;
        let node = node.clone();
        let mut gate = gate;
        self.try_issue_semantic_pass()?.run_with_context(&mut gate, move |holder, deadline, gate| {
            Box::pin(async move {
                let mut tx = begin_type2_transaction(holder, deadline).await?;
                assert_recovery_fence(&mut tx, &recovery).await?;
                lock_admission_relations(&mut tx).await?;
                // Same occurrence is serialized before replay or fresh authority resolution.
                let occurrence = request.occurrence;
                sqlx::query("SELECT pg_advisory_xact_lock(hashtextextended(encode($1,'hex'),138))")
                    .bind(occurrence.as_slice()).execute(&mut **tx).await?;
                let binding = receipt::binding(&fence, &request);
                if let Some((stored, receipt)) = load_by_command(&mut tx, fence.character_id, request.command).await? {
                    if stored != binding { return Ok(Err(CharacterProgressionError::ConflictingOccurrence)); }
                    tx.commit(deadline).await?;
                    return Ok(Ok(PurchaseOutcome::Committed(receipt)));
                }
                if request.npc_generation == 0 || request.occurred_at_unix_ms <= 0
                    || check_uuid_v7(&request.occurrence).is_err()
                { return Ok(Err(CharacterProgressionError::InvalidInput)); }
                let requires_quest_premium = request.quest_stage.as_ref().is_some_and(|offer| {
                    offer.callback().is_some_and(|callback| callback.requires_premium)
                        || offer.catalogue.transition(&offer.transition).is_some_and(|transition|
                            super::quest_state::authored_admission::requires_premium(&offer.catalogue, transition, true))
                });
                let authorized = if requires_quest_premium {
                    gate.authorize_quest_premium(&mut tx, request.account).await?
                } else {
                    gate.authorize(&mut tx, request.account, &request.service).await?
                };
                if !authorized {
                    return Ok(Ok(PurchaseOutcome::Refused(PurchaseRefusal::PremiumRequired)));
                }
                let root = match assert_gameplay_fence(&mut tx, &fence, &node).await? {
                    Ok(root) => root, Err(error) => return Ok(Err(error)),
                };
                let account: String = sqlx::query_scalar("SELECT account_id::text FROM game_character_roots WHERE character_id=encode($1,'hex')::uuid")
                    .bind(fence.character_id.as_bytes().as_slice()).fetch_one(&mut **tx).await?;
                if uuid_text(&account)? != request.account { return Ok(Err(CharacterProgressionError::AuthorityRejected)); }
                let state = sqlx::query("SELECT character_revision::text,level,total_experience,profile_revision,ruleset_revision,content_revision,simulation_revision,evidence_revision,declaration_revision,policy_revision,reward_revision FROM game_character_progression_state WHERE character_id=encode($1,'hex')::uuid FOR UPDATE")
                    .bind(fence.character_id.as_bytes().as_slice()).fetch_optional(&mut **tx).await?;
                let Some(state) = state else { return Ok(Err(CharacterProgressionError::MissingProgressionState)); };
                if numeric_u64(&state,"character_revision")? != root.revision || !state_matches_root(&state,&root) {
                    return Ok(Err(CharacterProgressionError::ProgressionContextMismatch));
                }
                let pending: bool = sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM game_character_pending_respawns WHERE character_id=encode($1,'hex')::uuid)")
                    .bind(fence.character_id.as_bytes().as_slice()).fetch_one(&mut **tx).await?;
                if pending { return Ok(Err(CharacterProgressionError::RespawnPending)); }
                let backpack: Option<String> = sqlx::query_scalar("SELECT item_instance_id::text FROM game_item_container_slots WHERE character_id=encode($1,'hex')::uuid")
                    .bind(fence.character_id.as_bytes().as_slice()).fetch_optional(&mut **tx).await?;
                if backpack.as_deref().map(uuid_text).transpose()? != request.expected_backpack {
                    return Ok(Err(CharacterProgressionError::AuthorityRejected));
                }
                let level = u32::try_from(state.try_get::<i64,_>("level")?).map_err(|_| DurabilityError::InvalidStoredState)?;
                let stage = if let Some(offer) = &request.quest_stage {
                    let content_revision: String = state.try_get("content_revision")?;
                    let Some(stage) = quest_stage::Stage::plan(&mut tx, &fence, &request, offer, level, &content_revision).await? else {
                        return Ok(Ok(PurchaseOutcome::Refused(PurchaseRefusal::NotEligible)));
                    };
                    Some(stage)
                } else { None };
                if request.service.key() == oteryn_gameplay_content::content::npc_catalogue::premium_services::PHOENIX_PREPARATION {
                    if request.quest_stage.as_ref().is_some_and(|offer| offer.price != 0)
                        || stage.as_ref().and_then(|stage| stage.callback.blessing_purchase.as_ref())
                            .is_some_and(|terms| terms.discount_gold != 0) {
                        return Ok(Ok(PurchaseOutcome::Refused(PurchaseRefusal::QuestOfferChanged)));
                    }
                    let outcome = phoenix::prepare(&mut tx, &fence, &request, &binding).await?;
                    if let (Some(stage), PurchaseOutcome::Committed(_)) = (stage, &outcome) {
                        stage.persist(&mut tx, &fence, request.command).await?;
                    }
                    tx.commit(deadline).await?;
                    return Ok(Ok(outcome));
                }
                let twist = matches!(&request.service, PurchaseService::Blessing(key)
                    if key == "oteryn:service.blessing.twist_of_fate");
                let nonpremium_blessing = matches!(&request.service, PurchaseService::Blessing(_))
                    && oteryn_gameplay_content::content::blessing_catalogue::BlessingCatalogue::load()
                        .map_err(|_| DurabilityError::InvalidStoredState)?.blessings.iter()
                        .any(|blessing| !blessing.premium && blessing.service == request.service.key());
                if twist || nonpremium_blessing {
                    let policy = super::spell_field_policy::read_world_field_policy_in_transaction(
                        &mut tx, self, fence.runtime_scope, fence.scope_ownership_generation.get()).await?;
                    let mode = policy.map(|policy| policy.bind(&tx).mode());
                    if (nonpremium_blessing && mode.is_none_or(|mode| mode == super::spell_field_policy::FieldWorldType::PvpEnforced))
                        || (twist && mode.is_some_and(|mode| mode.combat_type().is_retro()))
                    {
                        return Ok(Ok(PurchaseOutcome::Refused(PurchaseRefusal::NotEligible)));
                    }
                }
                let quote = match &request.service {
                    PurchaseService::Promotion(_) => super::promotion_purchase::quote(&mut tx,fence.character_id,&request.npc_key,&request.service,level).await?.map(|(price, _)| (price, Vec::new())),
                    PurchaseService::Blessing(_) => super::blessing_purchase::quote(&mut tx,fence.character_id,&request.npc_key,&request.service,level).await?,
                };
                if matches!(quote, Err(PurchaseRefusal::AlreadyHeld)) && let Some(stage) = stage {
                    receipt::insert_stage(&mut tx, &fence, &request, &binding).await?;
                    stage.persist(&mut tx, &fence, request.command).await?;
                    let receipt = load_by_command(&mut tx, fence.character_id, request.command)
                        .await?.ok_or(DurabilityError::InvalidStoredState)?.1;
                    tx.commit(deadline).await?;
                    return Ok(Ok(PurchaseOutcome::Committed(receipt)));
                }
                let (mut price,blessing) = match quote {
                    Ok(quote) => quote,
                    Err(refusal) => return Ok(Ok(PurchaseOutcome::Refused(refusal))),
                };
                let discount = stage.as_ref().and_then(|stage| stage.callback.blessing_purchase.as_ref())
                    .map(|terms| terms.discount_gold);
                if let Some((offer, discount)) = request.quest_stage.as_ref().zip(discount) {
                    if quest_blessing_price(price, discount) != Some(offer.price) {
                        return Ok(Ok(PurchaseOutcome::Refused(PurchaseRefusal::QuestOfferChanged)));
                    }
                    price = offer.price;
                }
                // Bind the participant to this physical XID before any fee/effect write.
                let xid: String = sqlx::query_scalar("SELECT pg_current_xact_id()::text").fetch_one(&mut **tx).await?;
                let cause = match &request.service {
                    PurchaseService::Promotion(service) => FeeBurnCause::PromotionPurchase { service: service.clone(), occurrence },
                    PurchaseService::Blessing(service) => FeeBurnCause::BlessingPurchase { service: service.clone(), occurrence },
                };
                let fee = FeeBurnRequest { cause, fee_gold_units: price,
                    transaction_id: request.transaction_id,
                    event_id: request.event_id,
                    occurred_at_unix_ms: request.occurred_at_unix_ms, server_build_id: "oteryn-game-server".into(), change: request.coins.clone() };
                match burn_fee_in_transaction(&mut tx,&fence,&fee).await {
                    Ok(_) => (),
                    Err(FeeBurnError::InsufficientFunds | FeeBurnError::ChangeDoesNotFit | FeeBurnError::CapacityExceeded) => return Ok(Ok(PurchaseOutcome::Refused(PurchaseRefusal::InsufficientFunds))),
                    Err(FeeBurnError::Unavailable(error)) => return Err(error),
                    Err(_) => return Ok(Err(CharacterProgressionError::InvalidInput)),
                }
                let current_xid: String = sqlx::query_scalar("SELECT pg_current_xact_id()::text").fetch_one(&mut **tx).await?;
                if xid != current_xid { return Err(DurabilityError::InvalidStoredState); }
                receipt::insert(&mut tx,&fence,&request,(&fee,discount),&blessing,&binding).await?;
                if blessing.is_empty() {
                    super::promotion_purchase::grant(&mut tx,fence.character_id,occurrence).await?;
                } else {
                    for key in blessing {
                        super::blessing_purchase::grant(&mut tx,fence.character_id,&key,occurrence).await?;
                    }
                }
                if request.service.key() == oteryn_gameplay_content::content::npc_catalogue::premium_services::PHOENIX_SERVICE {
                    sqlx::query("UPDATE game_character_phoenix_prerequisites SET active=false,consumed_by_purchase=encode($2,'hex')::uuid WHERE character_id=encode($1,'hex')::uuid AND active")
                        .bind(fence.character_id.as_bytes().as_slice()).bind(occurrence.as_slice()).execute(&mut **tx).await?;
                }
                if let Some(stage) = stage {
                    stage.persist(&mut tx, &fence, request.command).await?;
                }
                let receipt = load_by_command(&mut tx,fence.character_id,request.command).await?.ok_or(DurabilityError::InvalidStoredState)?.1;
                tx.commit(deadline).await?;
                Ok(Ok(PurchaseOutcome::Committed(receipt)))
            })
        }).await?
    }
}
