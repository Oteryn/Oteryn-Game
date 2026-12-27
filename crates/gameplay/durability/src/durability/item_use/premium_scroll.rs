//! Premium scroll (Item 14758, migration 5300,
//! `docs/contracts/OTERYN_GAME_PREMIUM_SCROLL_GRANT_V1.md`). Donor Crystal
//! `data/scripts/actions/items/premium_scroll.lua`: a use at no more than 365 premium days burns
//! one scroll and adds 30 days. Premium time belongs to Platform, so the burn commits with one
//! request row and a publisher sends that row until Platform's answer is stored. Only a stored
//! refusal gives the scroll back, once, to the Character's Inbox.
use super::*;
use crate::durability::db::{begin_semantic_transaction, commit_semantic_transaction};
use crate::durability::item_mint_audit::Type2Transaction;

oteryn_gameplay_domain::content_profile!(include_str!("../../../../../../content/items/premium-scroll-use.json"),
    premium_scroll_key: Key,
    premium_scroll_days: u16,
    premium_scroll_days_left_max: i64,
);

pub const PREMIUM_SCROLL_KEY: &str = PROFILE.premium_scroll_key;
pub(in crate::durability) const PREMIUM_SCROLL_CAUSE: u32 = 5300;
/// The days of one scroll.
pub const PREMIUM_SCROLL_DAYS: u16 = PROFILE.premium_scroll_days;
/// The donor's limit before a use: the days left may be at most this many.
pub const PREMIUM_SCROLL_DAYS_LEFT_MAX: i64 = PROFILE.premium_scroll_days_left_max;
/// The bytes of one stored Platform answer.
pub const PREMIUM_SCROLL_ANSWER_MAX: usize = 512;
const RETURNS_PER_PASS: i64 = 16;

pub fn is_premium_scroll(family: &str, key: &str) -> bool {
    family == "Item" && key == PREMIUM_SCROLL_KEY
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PremiumScrollOutcome {
    /// One scroll is consumed and its request waits for the publisher.
    Requested,
    AlreadyCommitted,
    /// More than 365 days are left, or are already requested.
    LimitReached,
    /// Game holds no usable Premium evidence of the account; nothing was consumed.
    NoEvidence,
}

/// One request to send. `receipt` identifies it at Platform on every attempt.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PremiumScrollGrant {
    pub receipt: [u8; 16],
    pub account: [u8; 16],
    pub character: [u8; 16],
    pub world: [u8; 16],
    pub item: [u8; 16],
    pub days: u16,
}

/// What the publisher has to do now.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PremiumScrollWork {
    /// At least one request is due.
    pub due: bool,
    /// Refused requests whose scroll is not returned yet.
    pub refused: Vec<[u8; 16]>,
}

impl DurabilityRoot {
    /// Consume one scroll and write its request in one fenced transaction. Every refusal
    /// writes nothing.
    pub async fn use_premium_scroll(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        node: &NodeIncarnationProof,
        fence: CurrentCharacterItemFence,
        request: ItemUseRequest,
    ) -> Result<PremiumScrollOutcome> {
        if request.kind != ItemUseKind::PremiumScroll
            || !matches!(fence.runtime_scope, RuntimeScopeRefV1::Channel { .. })
        {
            return Err(ItemUseError::InvalidInput);
        }
        request.validate()?;
        let recovery = authority
            .record_for(self)
            .map_err(|_| ItemUseError::AuthorityRejected)?;
        let node = node.clone();
        self.issue_semantic_pass_in_turn()
            .await?
            .run(move |holder, deadline| {
                Box::pin(async move {
                    let mut tx = begin_type2_transaction(holder, deadline).await?;
                    assert_recovery_fence(&mut tx, &recovery).await?;
                    lock_admission_relations(&mut tx).await?;
                    match consume(&mut tx, &fence, &node, &request).await {
                        Ok(
                            outcome @ (PremiumScrollOutcome::Requested
                            | PremiumScrollOutcome::AlreadyCommitted),
                        ) => {
                            tx.commit(deadline).await?;
                            Ok(Ok(outcome))
                        }
                        Ok(refusal) => Ok(Ok(refusal)),
                        Err(ItemUseError::Unavailable(error)) => Err(error),
                        Err(error) => Ok(Err(error)),
                    }
                })
            })
            .await?
    }

    /// A look at the outbox, so an idle publisher takes no write turn.
    pub async fn premium_scroll_work(
        &self,
    ) -> std::result::Result<PremiumScrollWork, DurabilityError> {
        self.run_unfenced_look(|tx| {
            Box::pin(async move {
                let due: bool = sqlx::query_scalar(
                    "SELECT EXISTS(SELECT 1 FROM game_premium_scroll_grants WHERE state=1 \
                     AND next_attempt_at_ms<=floor(extract(epoch FROM clock_timestamp())*1000)::bigint)",
                )
                .fetch_one(&mut **tx)
                .await?;
                let refused: Vec<String> = sqlx::query_scalar(
                    "SELECT receipt_id::text FROM game_premium_scroll_grants \
                     WHERE state=3 AND returned_item_instance_id IS NULL \
                     ORDER BY game_premium_scroll_grants.receipt_id LIMIT $1",
                )
                .bind(RETURNS_PER_PASS)
                .fetch_all(&mut **tx)
                .await?;
                Ok(PremiumScrollWork {
                    due,
                    refused: refused
                        .iter()
                        .map(|id| uuid_text(id))
                        .collect::<std::result::Result<_, _>>()?,
                })
            })
        })
        .await
    }

    /// Take one due request and move its next attempt away before it is sent: 30 seconds, then
    /// doubled up to an hour. Another Channel's publisher skips a row that is taken.
    pub async fn take_premium_scroll_grant(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
    ) -> std::result::Result<Option<PremiumScrollGrant>, DurabilityError> {
        let recovery = authority
            .record_for(self)
            .map_err(|_| DurabilityError::Unavailable)?;
        self.issue_semantic_pass_in_turn()
            .await?
            .run(move |holder, deadline| {
                Box::pin(async move {
                    let mut tx = begin_semantic_transaction(holder, deadline).await?;
                    assert_recovery_fence(&mut tx, &recovery).await?;
                    let row = sqlx::query(
                        "UPDATE game_premium_scroll_grants g SET attempts=least(g.attempts,1000000)+1, \
                           next_attempt_at_ms=due.now_ms+least(30000*(1::bigint<<least(g.attempts,7)),3600000) \
                         FROM (SELECT p.receipt_id,n.now_ms FROM game_premium_scroll_grants p \
                           CROSS JOIN (SELECT floor(extract(epoch FROM clock_timestamp())*1000)::bigint AS now_ms) n \
                           WHERE p.state=1 AND p.next_attempt_at_ms<=n.now_ms \
                           ORDER BY p.next_attempt_at_ms,p.receipt_id LIMIT 1 FOR UPDATE OF p SKIP LOCKED) due \
                         WHERE g.receipt_id=due.receipt_id \
                         RETURNING g.receipt_id::text AS receipt,g.account_id::text AS account, \
                           g.character_id::text AS character,g.world_id::text AS world, \
                           g.item_instance_id::text AS item,g.days",
                    )
                    .fetch_optional(&mut *tx)
                    .await?;
                    let grant = row
                        .map(|row| {
                            let id = |column: &str| uuid_text(&row.try_get::<String, _>(column)?);
                            Ok::<_, DurabilityError>(PremiumScrollGrant {
                                receipt: id("receipt")?,
                                account: id("account")?,
                                character: id("character")?,
                                world: id("world")?,
                                item: id("item")?,
                                days: u16::try_from(row.try_get::<i16, _>("days")?)
                                    .map_err(|_| DurabilityError::InvalidStoredState)?,
                            })
                        })
                        .transpose()?;
                    commit_semantic_transaction(tx, deadline).await?;
                    Ok(grant)
                })
            })
            .await
    }

    /// Store Platform's decision of one request. The first decision is final: a repeat of it is
    /// accepted and another one is refused as [`DurabilityError::InvalidStoredState`].
    pub async fn answer_premium_scroll_grant(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        receipt: [u8; 16],
        granted: bool,
        answer: Vec<u8>,
    ) -> std::result::Result<(), DurabilityError> {
        if answer.is_empty() || answer.len() > PREMIUM_SCROLL_ANSWER_MAX {
            return Err(DurabilityError::InvalidStoredState);
        }
        let recovery = authority
            .record_for(self)
            .map_err(|_| DurabilityError::Unavailable)?;
        self.issue_semantic_pass_in_turn()
            .await?
            .run(move |holder, deadline| {
                Box::pin(async move {
                    let state: i16 = if granted { 2 } else { 3 };
                    let mut tx = begin_semantic_transaction(holder, deadline).await?;
                    assert_recovery_fence(&mut tx, &recovery).await?;
                    let stored: Option<i16> = sqlx::query_scalar(
                        "SELECT state FROM game_premium_scroll_grants \
                         WHERE receipt_id=encode($1,'hex')::uuid FOR UPDATE",
                    )
                    .bind(receipt.as_slice())
                    .fetch_optional(&mut *tx)
                    .await?;
                    match stored {
                        Some(1) => {}
                        Some(stored) if stored == state => return Ok(()),
                        _ => return Err(DurabilityError::InvalidStoredState),
                    }
                    sqlx::query(
                        "UPDATE game_premium_scroll_grants SET state=$2,answer=$3, \
                           answered_at_ms=floor(extract(epoch FROM clock_timestamp())*1000)::bigint \
                         WHERE receipt_id=encode($1,'hex')::uuid",
                    )
                    .bind(receipt.as_slice())
                    .bind(state)
                    .bind(answer)
                    .execute(&mut *tx)
                    .await?;
                    commit_semantic_transaction(tx, deadline).await
                })
            })
            .await
    }

    /// Return the scroll of one refused request to the Character's Inbox; `false` when it was
    /// returned already.
    pub async fn return_premium_scroll(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        receipt: [u8; 16],
    ) -> std::result::Result<bool, DurabilityError> {
        let recovery = authority
            .record_for(self)
            .map_err(|_| DurabilityError::Unavailable)?;
        self.issue_semantic_pass_in_turn()
            .await?
            .run(move |holder, deadline| {
                Box::pin(async move {
                    let mut tx = begin_semantic_transaction(holder, deadline).await?;
                    assert_recovery_fence(&mut tx, &recovery).await?;
                    let returned: bool = sqlx::query_scalar(
                        "SELECT game_premium_scroll_return(encode($1,'hex')::uuid) IS NOT NULL",
                    )
                    .bind(receipt.as_slice())
                    .fetch_one(&mut *tx)
                    .await?;
                    commit_semantic_transaction(tx, deadline).await?;
                    Ok(returned)
                })
            })
            .await
    }
}

async fn consume(
    tx: &mut Type2Transaction<'_>,
    fence: &CurrentCharacterItemFence,
    node: &NodeIncarnationProof,
    request: &ItemUseRequest,
) -> Result<PremiumScrollOutcome> {
    if replay(tx, fence, request).await?.is_some() {
        return Ok(PremiumScrollOutcome::AlreadyCommitted);
    }
    match assert_item_only_fence(tx, fence, node).await? {
        Ok(root)
            if root.content_revision == request.content_revision
                && root.ruleset_revision == request.ruleset_revision => {}
        Ok(_) => return Err(ItemUseError::StaleState),
        Err(CharacterProgressionError::Unavailable(error)) => return Err(error.into()),
        Err(_) => return Err(ItemUseError::AuthorityRejected),
    }
    // An exact retry may have committed while this transaction waited for the Character lock.
    if replay(tx, fence, request).await?.is_some() {
        return Ok(PremiumScrollOutcome::AlreadyCommitted);
    }
    match days_left(tx, fence).await? {
        None => return Ok(PremiumScrollOutcome::NoEvidence),
        Some(days) if days > PREMIUM_SCROLL_DAYS_LEFT_MAX => {
            return Ok(PremiumScrollOutcome::LimitReached);
        }
        Some(_) => {}
    }
    let tuple = tx.tuple();
    if let ItemUseOutcome::AlreadyCommitted { .. } = write(tx, fence, request, tuple).await? {
        return Ok(PremiumScrollOutcome::AlreadyCommitted);
    }
    let written = sqlx::query(
        "INSERT INTO game_premium_scroll_grants(receipt_id,account_id,character_id,world_id, \
           item_instance_id,days) \
         SELECT encode($1,'hex')::uuid,r.account_id,r.character_id,r.world_id,encode($2,'hex')::uuid,$3 \
         FROM game_character_roots r WHERE r.character_id=encode($4,'hex')::uuid",
    )
    .bind(request.transaction_id.as_slice())
    .bind(request.source_item_instance_id.as_slice())
    .bind(PREMIUM_SCROLL_DAYS as i16)
    .bind(fence.character_id.as_bytes().as_slice())
    .execute(&mut ***tx)
    .await?;
    if written.rows_affected() != 1 {
        return Err(ItemUseError::StaleState);
    }
    Ok(PremiumScrollOutcome::Requested)
}

/// The premium days of the holder's account as Crystal counts them
/// (`Account::getPremiumRemainingDays`: whole days, at least one while any time is left), from
/// Game's latest accepted evidence plus the scrolls that evidence cannot hold yet. `None` without
/// evidence, or with a conflict. The evidence may be older than its lease: Platform decides last.
async fn days_left(
    tx: &mut Type2Transaction<'_>,
    fence: &CurrentCharacterItemFence,
) -> Result<Option<i64>> {
    Ok(sqlx::query_scalar(
        "SELECT CASE WHEN e.entitlement_state=1 AND e.effective_until_us>n.now_us \
             THEN greatest(1::bigint,(e.effective_until_us-n.now_us)/86400000000) ELSE 0::bigint END \
           +(SELECT coalesce(sum(g.days),0)::bigint FROM game_premium_scroll_grants g \
              WHERE g.account_id=f.account_id AND (g.state=1 \
                OR (g.state=2 AND g.answered_at_ms*1000>e.authority_issued_at_us))) \
         FROM game_character_roots r JOIN game_premium_account_fence f ON f.account_id=r.account_id \
         JOIN game_premium_evidence e ON e.account_id=f.account_id \
           AND e.authority_revision=f.authority_revision \
         CROSS JOIN (SELECT floor(extract(epoch FROM statement_timestamp())*1000000)::bigint AS now_us) n \
         WHERE r.character_id=encode($1,'hex')::uuid AND f.conflict_authority_revision IS NULL \
           AND NOT EXISTS(SELECT 1 FROM game_premium_account_conflict c WHERE c.account_id=f.account_id)",
    )
    .bind(fence.character_id.as_bytes().as_slice())
    .fetch_optional(&mut ***tx)
    .await?)
}
