//! G-3 v2 decisions: admission then portfolio, immutable operation binding and atomic projections.
use super::character_authority::{
    ReconciledCharacterAuthority, Security, account_security, assert_recovery_fence, uuid_text,
};
use super::db::{begin_semantic_transaction, commit_semantic_transaction};
use super::runtime_scope_assignment::{NodeIncarnationProof, prove_current_incarnation};
use super::{DurabilityError, DurabilityRoot};
use crate::domain::character_name::CharacterName;
use crate::domain::character_name_policy::check_new_name;
use crate::native_admission_source::character_commands::{
    Decision, Input, character_service_command_enabled, source_authority_valid, uuid_v7,
};
use crate::native_admission_source::character_services_v2::{
    CharacterCommandIntentV2, MAX_INTENT_TTL_SECONDS, PublishCharacterCommandReceiptV2,
};
use crate::native_admission_source::transfer_placement::WORLD_TRANSFER_COMMAND;
use serde_json::{Value, json};
use sqlx::Row;

mod paid_world_transfer_receipt;
mod placement;
pub mod staff_rename;
pub use placement::{PreparedPlacement, placement_lock_busy};
mod world_transfer;

type Tx<'a> = sqlx::Transaction<'a, sqlx::Postgres>;
/// Game policy, independent of the intent's technical TTL.
pub const DELETION_GRACE_SECONDS: i64 = 60 * 24 * 60 * 60;
/// D183: even the previous owner cannot reclaim a released name during this interval.
pub const RELEASED_NAME_HOLD_SECONDS: i64 = 30 * 24 * 60 * 60;

const FINALIZATION_PAGE_SIZE: usize = 64;

#[derive(sqlx::FromRow)]
struct DeletionSchedule {
    effective_at: i64,
    character_id: String,
    account_id: String,
    operation_id: String,
    offline_fence: Option<String>,
}

/// Last schedule visited, including schedules skipped for a pending cancel or obligation.
pub struct DeletionCursor {
    effective_at: i64,
    character_id: String,
}

pub struct DeletionFinalizationPage {
    pub next: Option<DeletionCursor>,
    pub finalized: usize,
    pub failed: usize,
}

impl DurabilityRoot {
    /// A dependency failure commits neither mutation nor receipt. Replay returns the original bytes.
    pub async fn decide_character_service(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        proof: &NodeIncarnationProof,
        source: &str,
        entry: (&str, &str, u64),
        input: Input<'_>,
    ) -> Decision {
        let route = if character_service_command_enabled(entry.0) {
            Route::Open
        } else {
            Route::Closed
        };
        self.decide_listed_service(authority, proof, source, entry, input, route)
            .await
    }

    /// Decide a fresh standard World transfer. The general entry above refuses this command; the
    /// caller must have found no retained decision for the operation, and a retained one is
    /// published by its reconciliation only, so finding one here is `Transient`.
    pub async fn decide_world_transfer(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        proof: &NodeIncarnationProof,
        source: &str,
        (operation, source_revision): (&str, u64),
        input: Input<'_>,
    ) -> Decision {
        let entry = (WORLD_TRANSFER_COMMAND, operation, source_revision);
        self.decide_listed_service(authority, proof, source, entry, input, Route::WorldTransfer)
            .await
    }

    async fn decide_listed_service(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        proof: &NodeIncarnationProof,
        source: &str,
        entry: (&str, &str, u64),
        input: Input<'_>,
        route: Route,
    ) -> Decision {
        let (command, operation, listed_source_revision) = entry;
        if !source_authority_valid(source) || !uuid_v7(operation) {
            return Decision::Transient;
        }
        let Ok(recovery) = authority.record_for(self) else {
            return Decision::Transient;
        };
        let raw = match input {
            Input::Intent(raw) if raw.len() <= 4096 => raw.to_vec(),
            Input::Intent(_) | Input::Oversized => return Decision::Conflict,
            _ => return Decision::Transient,
        };
        let source = source.to_owned();
        let command = command.to_owned();
        let operation = operation.to_owned();
        let proof = proof.clone();
        let durability = self.clone();
        let Ok(pass) = self.issue_semantic_pass_in_turn().await else {
            return Decision::Transient;
        };
        let result = pass
            .run(move |holder, deadline| {
                Box::pin(async move {
                    let mut tx = begin_semantic_transaction(holder, deadline).await?;
                    assert_recovery_fence(&mut tx, &recovery).await?;
                    if !prove_current_incarnation(&mut tx, &proof).await? {
                        return Err(DurabilityError::Unavailable);
                    }
                    let listed = ListedCommand {
                        source: &source,
                        command: &command,
                        operation: &operation,
                        source_revision: listed_source_revision,
                        raw: &raw,
                        route,
                    };
                    let result =
                        decide(&durability, &mut tx, &listed, recovery.recovery_generation).await?;
                    if matches!(result, Decision::Publish { .. }) {
                        commit_semantic_transaction(tx, deadline).await?;
                    }
                    Ok(result)
                })
            })
            .await;
        match result {
            Ok(decision) => decision,
            _ => Decision::Transient,
        }
    }

    /// Replay immutable outcomes before fetching fresh eligibility evidence.
    /// A first, timely cancel is retained against its exact schedule before that fetch.
    pub async fn replay_character_service(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        proof: &NodeIncarnationProof,
        command: &str,
        operation: &str,
        listed_source_revision: u64,
        input: Input<'_>,
    ) -> Result<Option<Decision>, DurabilityError> {
        if !uuid_v7(operation) {
            return Err(DurabilityError::Unavailable);
        }
        let raw = match input {
            Input::Intent(raw) if raw.len() <= 4096 => raw.to_vec(),
            Input::Intent(_) | Input::Oversized => return Ok(Some(Decision::Conflict)),
            Input::ReadConflict => return Ok(Some(Decision::Conflict)),
            Input::Unsupported => return Ok(None),
        };
        let Ok(binding) = CharacterCommandIntentV2::binding(&raw) else {
            return Ok(Some(Decision::Conflict));
        };
        if binding.command != command
            || binding.operation_id != operation
            || binding.source_revision != listed_source_revision.to_string()
        {
            return Ok(Some(Decision::Conflict));
        }
        let recovery = authority
            .record_for(self)
            .map_err(|_| DurabilityError::Unavailable)?;
        let proof = proof.clone();
        let command = command.to_owned();
        let operation = operation.to_owned();
        self.issue_semantic_pass_in_turn()
            .await?
            .run(move |holder, deadline| {
                Box::pin(async move {
                    let mut tx = begin_semantic_transaction(holder, deadline).await?;
                    assert_recovery_fence(&mut tx, &recovery).await?;
                    if !prove_current_incarnation(&mut tx, &proof).await? {
                        return Err(DurabilityError::Unavailable);
                    }
                    let decision = replay_receipt(
                        &mut tx,
                        &command,
                        &operation,
                        listed_source_revision,
                        &raw,
                        recovery.recovery_generation,
                    )
                    .await?;
                    if decision.is_none()
                        && command == "CancelCharacterDeletion"
                        && let Ok(intent) = CharacterCommandIntentV2::decode(&raw)
                        && !operation_decided_by_another_profile(&mut tx, &operation).await?
                        && record_pending_cancel(
                            &mut tx,
                            &intent,
                            &raw,
                            recovery.recovery_generation > 1,
                        )
                        .await?
                    {
                        commit_semantic_transaction(tx, deadline).await?;
                    }
                    Ok(decision)
                })
            })
            .await
    }

    /// A refused publication stops this exact immutable receipt across restarts.
    pub async fn stop_character_service_receipt(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        proof: &NodeIncarnationProof,
        operation: &str,
        receipt: &[u8],
    ) -> Result<(), DurabilityError> {
        let recovery = authority
            .record_for(self)
            .map_err(|_| DurabilityError::Unavailable)?;
        let proof = proof.clone();
        let operation = operation.to_owned();
        let receipt = receipt.to_vec();
        self.issue_semantic_pass_in_turn().await?.run(move |holder,deadline|Box::pin(async move {
            let mut tx=begin_semantic_transaction(holder,deadline).await?;
            assert_recovery_fence(&mut tx,&recovery).await?;
            if !prove_current_incarnation(&mut tx,&proof).await? {return Err(DurabilityError::Unavailable);}
            sqlx::query("INSERT INTO game_character_service_receipt_stops(operation_id,receipt_sha256,recovery_generation,stopped_at) SELECT operation_id,sha256(receipt),$3::numeric,game_character_service_now() FROM game_character_service_receipts WHERE operation_id=$1::uuid AND receipt=$2 ON CONFLICT DO NOTHING")
                .bind(operation).bind(receipt).bind(recovery.recovery_generation.to_string()).execute(&mut *tx).await?;
            commit_semantic_transaction(tx,deadline).await
        })).await
    }

    /// Visit one keyset page, skipping the `held` characters. Each candidate has its own transaction and lock lifetime.
    pub async fn finalize_character_service_deletion_page(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        proof: &NodeIncarnationProof,
        after: Option<&DeletionCursor>,
        held: &std::collections::BTreeSet<String>,
    ) -> Result<DeletionFinalizationPage, DurabilityError> {
        let recovery = authority
            .record_for(self)
            .map_err(|_| DurabilityError::Unavailable)?;
        let after = after.map(|cursor| (cursor.effective_at, cursor.character_id.clone()));
        let candidates = self.issue_semantic_pass_in_turn().await?.run(move |holder, deadline| Box::pin(async move {
            let mut tx = begin_semantic_transaction(holder, deadline).await?;
            let (after_time, after_character) = after.as_ref().map_or(
                (0, "00000000-0000-0000-0000-000000000000"),
                |(time, character)| (*time, character.as_str()),
            );
            Ok(sqlx::query_as::<_, DeletionSchedule>(
                "SELECT effective_at,character_id::text,account_id::text,operation_id::text,
                        game_character_deletion_offline_fence(character_id, account_id) AS offline_fence
                 FROM game_character_service_deletions
                 WHERE finalized_at IS NULL
                   AND effective_at <= game_character_service_now() - $1
                   AND (effective_at, character_id) > ($2, $3::uuid)
                 ORDER BY effective_at, game_character_service_deletions.character_id LIMIT $4",
            )
            .bind(MAX_INTENT_TTL_SECONDS as i64)
            .bind(after_time)
            .bind(after_character)
            .bind(FINALIZATION_PAGE_SIZE as i64)
            .fetch_all(&mut *tx).await?)
        })).await?;

        let mut page = DeletionFinalizationPage {
            next: None,
            finalized: 0,
            failed: 0,
        };
        let full = candidates.len() == FINALIZATION_PAGE_SIZE;
        for schedule in candidates {
            if full {
                page.next = Some(DeletionCursor {
                    effective_at: schedule.effective_at,
                    character_id: schedule.character_id.clone(),
                });
            }
            if held.contains(&schedule.character_id) {
                continue;
            }
            match self
                .finalize_character_service_deletion(&recovery, proof, schedule)
                .await
            {
                Ok(true) => page.finalized += 1,
                Ok(false) => {}
                Err(_) => page.failed += 1,
            }
        }
        Ok(page)
    }

    async fn finalize_character_service_deletion(
        &self,
        recovery: &crate::character_recovery_fence::CharacterRecoveryFenceV1,
        proof: &NodeIncarnationProof,
        schedule: DeletionSchedule,
    ) -> Result<bool, DurabilityError> {
        let DeletionSchedule {
            character_id: character,
            account_id: account,
            operation_id: operation,
            effective_at,
            offline_fence: Some(offline_fence),
        } = schedule
        else {
            return Ok(false);
        };
        let recovery = recovery.clone();
        let proof = proof.clone();
        self.issue_semantic_pass_in_turn().await?.run(move |holder, deadline| Box::pin(async move {
            let mut tx = begin_semantic_transaction(holder, deadline).await?;
            assert_recovery_fence(&mut tx, &recovery).await?;
            if !prove_current_incarnation(&mut tx, &proof).await? { return Err(DurabilityError::Unavailable); }
            portfolio(&mut tx, &account).await?;
            let root = sqlx::query("SELECT name,lifecycle,character_revision::text FROM game_character_roots WHERE character_id=$1::uuid AND account_id=$2::uuid FOR UPDATE")
                .bind(&character).bind(&account).fetch_optional(&mut *tx).await?.ok_or(DurabilityError::Unavailable)?;
            let schedule = sqlx::query(
                "SELECT pending_cancel_issued_at FROM game_character_service_deletions
                 WHERE character_id=$1::uuid AND account_id=$2::uuid AND operation_id=$3::uuid
                   AND effective_at=$4 AND finalized_at IS NULL FOR UPDATE",
            ).bind(&character).bind(&account).bind(&operation).bind(effective_at)
                .fetch_optional(&mut *tx).await?;
            let Some(schedule) = schedule else { return Ok(false); };
            let now = trusted_now(&mut tx, Some(&account)).await?;
            // Any unseen intent issued before effective_at has expired by
            // this point. A timely intent already recorded under these locks wins.
            // The migration 4250 CHECK allows recorded cancels at effective_at.
            if root.try_get::<i16,_>("lifecycle")? != 3
                || now - (MAX_INTENT_TTL_SECONDS as i64) < effective_at
                || schedule.try_get::<Option<i64>, _>("pending_cancel_issued_at")?
                    .is_some_and(|issued| issued <= effective_at)
            {
                return Ok(false);
            }
            let revision: String = root.try_get("character_revision")?;
            let closing:bool=sqlx::query_scalar("SELECT game_account_closure_closed($1::uuid)").bind(&account).fetch_one(&mut *tx).await?;
            // The portfolio acquisition locks the admission relations through commit.
            let current_fence: Option<String> =
                sqlx::query_scalar("SELECT game_character_deletion_offline_fence($1::uuid, $2::uuid)")
                    .bind(&character).bind(&account).fetch_one(&mut *tx).await?;
            if closing || current_fence.as_deref() != Some(offline_fence.as_str())
                || deletion_blocked(&mut tx, &character).await?
            {
                return Ok(false);
            }
            sqlx::query("UPDATE game_character_service_deletions SET finalized_at=$2 WHERE character_id=$1::uuid")
                .bind(&character).bind(now).execute(&mut *tx).await?;
            change(&mut tx, Change { character: &character, operation: None, purpose: "FINALIZE", store_purchase: None, sex_change: None, revision: &revision, old_name: &root.try_get::<String,_>("name")?, new_name: &root.try_get::<String,_>("name")?, old_lifecycle: 3, new_lifecycle: 4, worlds: None, now }).await?;
            commit_semantic_transaction(tx, deadline).await?;
            Ok(true)
        })).await
    }
}

pub(super) async fn trusted_now(
    tx: &mut Tx<'_>,
    account: Option<&str>,
) -> Result<i64, DurabilityError> {
    let now: Option<i64> = sqlx::query_scalar("SELECT game_character_service_now()")
        .fetch_one(&mut **tx)
        .await?;
    let now = now.filter(|n| *n > 0).ok_or(DurabilityError::Unavailable)?;
    if let Some(account) = account {
        // The service projection writer and decision clock both use Unix seconds.
        let future: bool = sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM game_character_service_revisions WHERE account_id=$1::uuid AND revised_at>$2)")
            .bind(account).bind(now).fetch_one(&mut **tx).await?;
        if future {
            return Err(DurabilityError::Unavailable);
        }
    }
    Ok(now)
}
async fn portfolio(tx: &mut Tx<'_>, account: &str) -> Result<(), DurabilityError> {
    super::fresh_admission::lock_admission_portfolios(tx, &[account], true, false).await
}
pub(super) async fn in_session(
    tx: &mut Tx<'_>,
    character: &str,
    account: &str,
) -> Result<bool, DurabilityError> {
    Ok(sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM game_durability_reconnect_sessions WHERE character_id=$1::uuid AND session_state IN(1,2)) OR EXISTS(SELECT 1 FROM game_durability_admission_character_guards WHERE character_id=$1::uuid AND holder_game_session_id IS NOT NULL) OR EXISTS(SELECT 1 FROM game_durability_admission_account_guards WHERE account_id=$2::uuid AND presence_character_id=$1::uuid)")
        .bind(character).bind(account).fetch_one(&mut **tx).await?)
}

fn deletion_obligations() -> String {
    use world_transfer::{HOUSING_OBLIGATIONS, UNFINISHED_PREY_OR_CHARM};

    format!(
        "{HOUSING_OBLIGATIONS} OR {UNFINISHED_PREY_OR_CHARM}
         OR EXISTS (SELECT 1 FROM game_hireling_store_reservations
                    WHERE character_id=subject.character_id AND state=1)
         OR EXISTS (SELECT 1 FROM game_store_item_reservations reserved
                    JOIN store_purchase_requests bought USING(purchase_request_id)
                    WHERE reserved.character_id=subject.character_id
                      AND COALESCE(game_store_open_operations(bought.answer),1)>0)
         OR EXISTS (SELECT 1 FROM game_store_character_service_reservations
                    WHERE character_id=subject.character_id AND state=1)"
    )
}

async fn deletion_blocked(tx: &mut Tx<'_>, character: &str) -> Result<bool, DurabilityError> {
    let obligations = deletion_obligations();
    Ok(sqlx::query_scalar(sqlx::AssertSqlSafe(format!(
        "SELECT game_character_service_has_house(subject.character_id) OR {obligations}
         FROM (VALUES($1::uuid)) AS subject(character_id)",
    )))
    .bind(character)
    .fetch_one(&mut **tx)
    .await?)
}

fn text<'a>(intent: &'a CharacterCommandIntentV2, key: &str) -> Result<&'a str, DurabilityError> {
    intent
        .field(key)
        .and_then(Value::as_str)
        .ok_or(DurabilityError::Unavailable)
}
async fn lock_service_operation(tx: &mut Tx<'_>, operation: &str) -> Result<(), DurabilityError> {
    sqlx::query("SELECT pg_advisory_xact_lock(hashtextextended('oteryn:character-operation:'||replace($1,'-',''),0))")
        .bind(operation).execute(&mut **tx).await?;
    Ok(())
}

async fn replay_receipt(
    tx: &mut Tx<'_>,
    command: &str,
    operation: &str,
    listed_source_revision: u64,
    raw: &[u8],
    recovery: u64,
) -> Result<Option<Decision>, DurabilityError> {
    lock_service_operation(tx, operation).await?;
    if let Some(stored) = sqlx::query("SELECT command,source_revision::text,intent,receipt,result_code FROM game_character_service_receipts WHERE operation_id=$1::uuid")
        .bind(operation).fetch_optional(&mut **tx).await? {
        let stopped:bool=sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM game_character_service_receipt_stops WHERE operation_id=$1::uuid AND recovery_generation>=$2::numeric)").bind(operation).bind(recovery.to_string()).fetch_one(&mut **tx).await?;
        if stopped {return Ok(Some(Decision::Conflict));}
        return Ok(Some(if stored.try_get::<String,_>("command")? == command && stored.try_get::<Option<String>,_>("source_revision")?.as_deref() == Some(&listed_source_revision.to_string()) && stored.try_get::<Vec<u8>,_>("intent")? == raw {
            Decision::Publish { receipt: stored.try_get("receipt")?, result_code: stored.try_get("result_code")? }
        } else { Decision::Conflict }));
    }
    Ok(None)
}

async fn service_revision_decided(
    tx: &mut Tx<'_>,
    variant: &str,
    source_revision: &str,
) -> Result<bool, DurabilityError> {
    sqlx::query("SELECT pg_advisory_xact_lock(hashtextextended('oteryn:character-service-revision:'||$1||':'||$2,0))")
        .bind(variant).bind(source_revision).execute(&mut **tx).await?;
    Ok(sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM game_character_service_receipts WHERE variant=$1 AND source_revision=$2::numeric AND result_code<>'CHAR_CMD_OPERATION_CONFLICT')")
        .bind(variant).bind(source_revision).fetch_one(&mut **tx).await?)
}

async fn record_pending_cancel(
    tx: &mut Tx<'_>,
    intent: &CharacterCommandIntentV2,
    raw: &[u8],
    restored: bool,
) -> Result<bool, DurabilityError> {
    let character = text(intent, "character_id")?;
    let account = text(intent, "account_id")?;
    portfolio(tx, account).await?;
    let locked = sqlx::query(
        "SELECT 1 FROM game_character_roots
         WHERE character_id=$1::uuid AND account_id=$2::uuid AND lifecycle=3
           AND character_revision=$3::numeric FOR UPDATE",
    )
    .bind(character)
    .bind(account)
    .bind(text(intent, "expected_character_revision")?)
    .fetch_optional(&mut **tx)
    .await?
    .is_some();
    if !locked {
        return Ok(false);
    }
    let now = trusted_now(tx, Some(account)).await? as u64;
    let issued = text(intent, "issued_at_source")?
        .parse::<u64>()
        .map_err(|_| DurabilityError::InvalidStoredState)?;
    let expires = text(intent, "expires_at_source")?
        .parse::<u64>()
        .map_err(|_| DurabilityError::InvalidStoredState)?;
    if issued > now.saturating_add(5)
        || (!restored && expires <= now)
        || service_revision_decided(
            tx,
            text(intent, "variant")?,
            text(intent, "source_revision")?,
        )
        .await?
    {
        return Ok(false);
    }
    let issued = i64::try_from(issued).map_err(|_| DurabilityError::Unavailable)?;
    let result = sqlx::query(
        "UPDATE game_character_service_deletions SET pending_cancel_issued_at=$3,pending_cancel_sha256=sha256($4)
         WHERE character_id=$1::uuid AND operation_id=$2::uuid AND finalized_at IS NULL
           AND $3 < effective_at AND (pending_cancel_issued_at IS NULL OR $3 < pending_cancel_issued_at)",
    )
    .bind(character).bind(text(intent, "deletion_operation_id")?).bind(issued).bind(raw)
    .execute(&mut **tx).await?;
    Ok(result.rows_affected() != 0)
}

async fn operation_decided_by_another_profile(
    tx: &mut Tx<'_>,
    operation: &str,
) -> Result<bool, DurabilityError> {
    let occupied: bool = sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM game_character_command_receipts WHERE operation_id=$1::uuid UNION ALL SELECT 1 FROM game_character_operation_receipts WHERE operation_id=$1::uuid UNION ALL SELECT 1 FROM game_character_placement_commits WHERE operation_id=$1::uuid UNION ALL SELECT 1 FROM game_bazaar_decisions WHERE issuer='OTERYN_PLATFORM_CHARACTER_AUTHORITY' AND operation_id=$1::uuid)")
        .bind(operation).fetch_one(&mut **tx).await?;
    Ok(occupied
        || super::character_command::account_deletion::operation_exists(tx, &uuid_text(operation)?)
            .await?)
}

struct ListedCommand<'a> {
    source: &'a str,
    command: &'a str,
    operation: &'a str,
    source_revision: u64,
    raw: &'a [u8],
    route: Route,
}

/// Whether the entry that listed a command may execute it.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Route {
    Closed,
    Open,
    WorldTransfer,
}

async fn decide(
    durability: &DurabilityRoot,
    tx: &mut Tx<'_>,
    listed: &ListedCommand<'_>,
    recovery: u64,
) -> Result<Decision, DurabilityError> {
    let ListedCommand {
        source,
        command,
        operation,
        source_revision: listed_source_revision,
        raw,
        route,
    } = *listed;
    let Ok(binding) = CharacterCommandIntentV2::binding(raw) else {
        return Ok(Decision::Conflict);
    };
    let listed_source_revision_text = listed_source_revision.to_string();
    if binding.operation_id != operation
        || binding.command != command
        || binding.source_revision != listed_source_revision_text
    {
        return Ok(Decision::Conflict);
    }
    if let Some(stored) = replay_receipt(
        tx,
        command,
        operation,
        listed_source_revision,
        raw,
        recovery,
    )
    .await?
    {
        return Ok(if route == Route::WorldTransfer {
            Decision::Transient
        } else {
            stored
        });
    }
    if operation_decided_by_another_profile(tx, operation).await? {
        return Ok(Decision::Conflict);
    }
    // V2 cannot prove freshness after restore. A cancel can still consume the
    // exact pending schedule if it passes the normal locked eligibility checks.
    let restored = recovery > 1;
    if restored && command != "CancelCharacterDeletion" {
        return Ok(Decision::Transient);
    }
    let enabled = route != Route::Closed;
    let intent = CharacterCommandIntentV2::decode(raw).ok();
    let mut code = if intent.is_some() {
        "CHAR_CMD_UNSUPPORTED"
    } else {
        "CHAR_CMD_INTENT_INVALID"
    };
    let mut facts = Vec::new();
    let variant = binding.variant.as_str();
    let source_revision = binding.source_revision.as_str();
    let (account, root, now) = if let Some(intent) = intent.as_ref() {
        let account = text(intent, "account_id")?;
        let root = if enabled {
            let character = text(intent, "character_id")?;
            portfolio(tx, account).await?;
            sqlx::query("SELECT account_id::text,world_id::text,name,name_key,lifecycle,sex,character_revision::text FROM game_character_roots WHERE character_id=$1::uuid FOR UPDATE")
                .bind(character).fetch_optional(&mut **tx).await?
        } else {
            None
        };
        let now = trusted_now(tx, Some(account)).await?;
        (Some(account), root, now)
    } else {
        (
            binding.account_id.as_deref(),
            None,
            trusted_now(tx, binding.account_id.as_deref()).await?,
        )
    };
    if service_revision_decided(tx, variant, source_revision).await? {
        return Ok(Decision::Conflict);
    }
    if enabled && let Some(intent) = intent.as_ref() {
        let account = account.ok_or(DurabilityError::Unavailable)?;
        let issued = text(intent, "issued_at_source")?
            .parse::<u64>()
            .map_err(|_| DurabilityError::Unavailable)?;
        let expires = text(intent, "expires_at_source")?
            .parse::<u64>()
            .map_err(|_| DurabilityError::Unavailable)?;
        let retained = if command == "CancelCharacterDeletion" {
            sqlx::query_scalar::<_, bool>(
                "SELECT EXISTS (SELECT FROM game_character_service_deletions
                 WHERE character_id=$1::uuid AND account_id=$2::uuid AND operation_id=$3::uuid
                   AND finalized_at IS NULL AND pending_cancel_sha256=sha256($4))",
            )
            .bind(text(intent, "character_id")?)
            .bind(account)
            .bind(text(intent, "deletion_operation_id")?)
            .bind(raw)
            .fetch_one(&mut **tx)
            .await?
        } else {
            false
        };
        code = if issued > (now as u64).saturating_add(5) {
            "CHAR_CMD_INTENT_INVALID"
        } else if expires <= now as u64 && !retained {
            "CHAR_CMD_INTENT_EXPIRED"
        } else if sqlx::query_scalar::<_, bool>("SELECT game_account_closure_closed($1::uuid)")
            .bind(account)
            .fetch_one(&mut **tx)
            .await?
        {
            "CHAR_CMD_ACCOUNT_NOT_ELIGIBLE"
        } else {
            match account_security(tx, &uuid_text(account)?, now).await? {
                Security::Unknown => return Err(DurabilityError::Unavailable),
                Security::Refused => "CHAR_CMD_ACCOUNT_NOT_ELIGIBLE",
                Security::Allowed => {
                    if let Some(root) = root.as_ref() {
                        if root.try_get::<String, _>("account_id")? != account {
                            "CHAR_CMD_OWNER_MISMATCH"
                        } else {
                            execute(durability, tx, intent, root, now, retained, &mut facts).await?
                        }
                    } else {
                        "CHAR_CMD_CHARACTER_NOT_FOUND"
                    }
                }
            }
        };
        if retained && !restored && code != "CHAR_CMD_OK" {
            sqlx::query(
                "UPDATE game_character_service_deletions
                 SET pending_cancel_issued_at=NULL,pending_cancel_sha256=NULL
                 WHERE character_id=$1::uuid AND operation_id=$2::uuid
                   AND pending_cancel_sha256=sha256($3)",
            )
            .bind(text(intent, "character_id")?)
            .bind(text(intent, "deletion_operation_id")?)
            .bind(raw)
            .execute(&mut **tx)
            .await?;
        }
    }
    // A failed cancel did not consume the schedule. Leave its outcome pending
    // after restore so it cannot replace a lost decision with a new refusal.
    if restored && code != "CHAR_CMD_OK" {
        return Ok(Decision::Transient);
    }
    let mut fields = vec![
        ("contract_version".into(), json!(2)),
        (
            "operation".into(),
            json!("PublishCharacterCommandReceiptV2"),
        ),
        ("source_authority".into(), json!(source)),
        ("command".into(), json!(command)),
        ("operation_id".into(), json!(operation)),
        (
            "outcome".into(),
            json!(if code == "CHAR_CMD_OK" {
                "COMMITTED"
            } else {
                "REJECTED"
            }),
        ),
        ("result_code".into(), json!(code)),
    ];
    fields.extend(facts);
    fields.extend([
        ("recovery_generation".into(), json!(recovery.to_string())),
        ("decided_at".into(), json!(now.to_string())),
    ]);
    let receipt = PublishCharacterCommandReceiptV2::from_fields(fields)
        .and_then(|v| v.encode())
        .map_err(|_| DurabilityError::Unavailable)?;
    sqlx::query("INSERT INTO game_character_service_receipts(operation_id,command,variant,source_revision,intent,receipt,result_code,recovery_generation,decided_at) VALUES($1::uuid,$2,$3,$4::numeric,$5,$6,$7,$8::numeric,$9)")
        .bind(operation).bind(command).bind(variant).bind(source_revision).bind(raw).bind(&receipt).bind(code).bind(recovery.to_string()).bind(now).execute(&mut **tx).await?;
    Ok(Decision::Publish {
        receipt,
        result_code: code.into(),
    })
}

async fn store_character_service_pending(
    tx: &mut Tx<'_>,
    character: &str,
) -> Result<bool, DurabilityError> {
    Ok(sqlx::query_scalar(
        "SELECT EXISTS(SELECT FROM game_store_character_service_reservations
                       WHERE character_id=$1::uuid AND state=1)",
    )
    .bind(character)
    .fetch_one(&mut **tx)
    .await?)
}

async fn execute(
    durability: &DurabilityRoot,
    tx: &mut Tx<'_>,
    intent: &CharacterCommandIntentV2,
    root: &sqlx::postgres::PgRow,
    now: i64,
    retained: bool,
    facts: &mut Vec<(String, Value)>,
) -> Result<&'static str, DurabilityError> {
    let command = text(intent, "command")?;
    let character = text(intent, "character_id")?;
    let account = text(intent, "account_id")?;
    let operation = text(intent, "operation_id")?;
    let revision: String = root.try_get("character_revision")?;
    let lifecycle: i16 = root.try_get("lifecycle")?;
    let name: String = root.try_get("name")?;
    if command == "CancelCharacterDeletion" && lifecycle == 4 {
        return Ok("CHAR_CMD_DELETION_WINDOW_CLOSED");
    }
    if revision != text(intent, "expected_character_revision")? {
        return Ok("CHAR_CMD_STALE_PRECONDITION");
    }
    if (command == "CancelCharacterDeletion" && lifecycle != 3)
        || (command != "CancelCharacterDeletion" && lifecycle != 1)
    {
        return Ok("CHAR_CMD_LIFECYCLE_CONFLICT");
    }
    if in_session(tx, character, account).await? {
        return Ok("CHAR_CMD_CHARACTER_IN_SESSION");
    }
    if store_character_service_pending(tx, character).await? {
        return Ok("CHAR_CMD_LIFECYCLE_CONFLICT");
    }
    let mut new_name = name.clone();
    let mut sex_change = None;
    let mut extra = Vec::new();
    let from_world: String = root.try_get("world_id")?;
    let mut worlds = None;
    let (purpose, new_lifecycle) = match command {
        "RenameCharacter" => {
            let requested = text(intent, "requested_name")?;
            if let Err(code) = check_rename(tx, root, requested, None, RenameRule::NewName).await? {
                return Ok(code);
            }
            new_name = requested.to_owned();
            extra.extend([
                ("previous_name".into(), json!(name)),
                ("name".into(), json!(new_name)),
            ]);
            ("RENAME", 1)
        }
        "ChangeCharacterSex" => {
            let requested = match intent.field("requested_sex").and_then(Value::as_u64) {
                Some(1) => 1,
                Some(2) => 2,
                _ => return Err(DurabilityError::Unavailable),
            };
            let Some((previous, requested)) = sex_transition(root, Some(requested))? else {
                return Ok("CHAR_CMD_SEX_CHANGE_NOT_ALLOWED");
            };
            // The persisted outfit and grants use shared keys. Appearance resolves
            // the sex-specific look from the same key when the character returns.
            sex_change = Some((previous, requested));
            extra.extend([
                ("previous_sex".into(), json!(previous)),
                ("sex".into(), json!(requested)),
            ]);
            ("SEX_CHANGE", 1)
        }
        "ScheduleCharacterDeletion" => {
            if deletion_blocked(tx, character).await? {
                return Ok("CHAR_CMD_LIFECYCLE_CONFLICT");
            }
            let effective = now
                .checked_add(DELETION_GRACE_SECONDS)
                .ok_or(DurabilityError::Unavailable)?;
            sqlx::query("INSERT INTO game_character_service_deletions(character_id,account_id,operation_id,scheduled_at,effective_at) VALUES($1::uuid,$2::uuid,$3::uuid,$4,$5)")
                .bind(character).bind(account).bind(operation).bind(now).bind(effective).execute(&mut **tx).await?;
            extra.extend([
                ("lifecycle".into(), json!("DELETION_PENDING")),
                ("deletion_operation_id".into(), json!(operation)),
                ("deletion_scheduled_at".into(), json!(now.to_string())),
                ("deletion_effective_at".into(), json!(effective.to_string())),
            ]);
            ("SCHEDULE", 3)
        }
        "CancelCharacterDeletion" => {
            let deletion = sqlx::query("SELECT operation_id::text,effective_at FROM game_character_service_deletions WHERE character_id=$1::uuid AND finalized_at IS NULL FOR UPDATE")
                .bind(character).fetch_optional(&mut **tx).await?.ok_or(DurabilityError::Unavailable)?;
            if deletion.try_get::<String, _>("operation_id")?
                != text(intent, "deletion_operation_id")?
            {
                return Ok("CHAR_CMD_STALE_PRECONDITION");
            }
            let issued_at = text(intent, "issued_at_source")?
                .parse::<u64>()
                .map_err(|_| DurabilityError::Unavailable)?;
            // The intent's authenticated submission time determines which side
            // of the deadline it belongs to. The deciding clock still enforces TTL.
            let effective_at = deletion.try_get::<i64, _>("effective_at")? as u64;
            if issued_at > effective_at || (issued_at == effective_at && !retained) {
                return Ok("CHAR_CMD_DELETION_WINDOW_CLOSED");
            }
            sqlx::query("DELETE FROM game_character_service_deletions WHERE character_id=$1::uuid")
                .bind(character)
                .execute(&mut **tx)
                .await?;
            extra.extend([
                ("lifecycle".into(), json!("ACTIVE")),
                (
                    "deletion_operation_id".into(),
                    json!(text(intent, "deletion_operation_id")?),
                ),
            ]);
            ("CANCEL", 1)
        }
        "TransferCharacterWorld" => {
            let target = text(intent, "target_world_id")?;
            if from_world != text(intent, "expected_from_world_id")? {
                return Ok("CHAR_CMD_STALE_PRECONDITION");
            }
            if let Some(code) =
                world_transfer::refusal(durability, tx, character, &from_world, target, now).await?
            {
                return Ok(code);
            }
            worlds = Some((from_world.as_str(), target));
            extra.extend([
                ("from_world_id".into(), json!(from_world)),
                ("world_id".into(), json!(target)),
            ]);
            ("WORLD_TRANSFER", 1)
        }
        _ => return Ok("CHAR_CMD_UNSUPPORTED"),
    };
    change(
        tx,
        Change {
            character,
            operation: Some(operation),
            purpose,
            store_purchase: None,
            sex_change,
            revision: &revision,
            old_name: &name,
            new_name: &new_name,
            old_lifecycle: lifecycle,
            new_lifecycle,
            worlds,
            now,
        },
    )
    .await?;
    if command == "RenameCharacter" {
        super::platform_streams::enforcement::namelock::lift_after_rename(tx, character, operation)
            .await?;
    }
    if let Some(worlds) = worlds {
        super::fresh_admission_composition::rebind_offline_world(
            tx, durability, account, character, worlds, now,
        )
        .await?;
    }
    let projection = sqlx::query("SELECT revision::text,(SELECT projection_epoch::text FROM game_character_account_projection_epoch WHERE epoch_scope=1) AS epoch FROM game_character_service_revisions WHERE account_id=$1::uuid")
        .bind(account).fetch_one(&mut **tx).await?;
    let new_revision = revision
        .parse::<u64>()
        .ok()
        .and_then(|v| v.checked_add(1))
        .ok_or(DurabilityError::Unavailable)?;
    facts.extend([
        ("character_id".into(), json!(character)),
        ("account_id".into(), json!(account)),
        ("character_revision".into(), json!(new_revision.to_string())),
        (
            "projection_epoch".into(),
            json!(projection.try_get::<String, _>("epoch")?),
        ),
        (
            "projection_revision".into(),
            json!(projection.try_get::<String, _>("revision")?),
        ),
    ]);
    facts.extend(extra);
    Ok("CHAR_CMD_OK")
}
/// Which naming rules a rename applies.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum RenameRule {
    /// A name that the Character may newly take, by the current naming policy.
    NewName,
    /// A name that was accepted and paid for, and that only a delivery can settle.
    /// The reserved and blocked names of policy revision 2 do not apply to it.
    PaidName,
}

pub(super) async fn check_rename(
    tx: &mut Tx<'_>,
    root: &sqlx::postgres::PgRow,
    requested: &str,
    store_purchase: Option<sqlx::types::Uuid>,
    rule: RenameRule,
) -> Result<Result<String, &'static str>, DurabilityError> {
    let Ok(parsed) = CharacterName::parse(requested) else {
        return Ok(Err("CHAR_CMD_NAME_INVALID"));
    };
    if rule == RenameRule::NewName && check_new_name(&parsed).is_err() {
        return Ok(Err("CHAR_CMD_NAME_INVALID"));
    }
    let key = parsed.comparison_key();
    if key == root.try_get::<String, _>("name_key")? {
        return Ok(Err("CHAR_CMD_NAME_UNAVAILABLE"));
    }
    sqlx::query("SELECT pg_advisory_xact_lock(hashtextextended('oteryn:character-name:'||$1,0))")
        .bind(&key)
        .execute(&mut **tx)
        .await?;
    sqlx::query("SELECT game_character_service_release_name($1)")
        .bind(&key)
        .execute(&mut **tx)
        .await?;
    let taken: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM game_character_name_reservations WHERE name_key=$1
                       UNION ALL
                       SELECT 1 FROM game_store_character_service_reservations
                       WHERE name_key=$1 AND state=1 AND purchase_request_id IS DISTINCT FROM $2)",
    )
    .bind(&key)
    .bind(store_purchase)
    .fetch_one(&mut **tx)
    .await?;
    if taken {
        Ok(Err("CHAR_CMD_NAME_UNAVAILABLE"))
    } else {
        Ok(Ok(key))
    }
}

pub(super) fn sex_transition(
    root: &sqlx::postgres::PgRow,
    requested: Option<i16>,
) -> Result<Option<(i16, i16)>, DurabilityError> {
    Ok(root.try_get::<Option<i16>, _>("sex")?.and_then(|previous| {
        let requested = requested.unwrap_or(3 - previous);
        (requested != previous).then_some((previous, requested))
    }))
}

pub(super) struct Change<'a> {
    pub(super) character: &'a str,
    pub(super) operation: Option<&'a str>,
    pub(super) store_purchase: Option<sqlx::types::Uuid>,
    pub(super) purpose: &'a str,
    pub(super) sex_change: Option<(i16, i16)>,
    pub(super) revision: &'a str,
    pub(super) old_name: &'a str,
    pub(super) new_name: &'a str,
    pub(super) old_lifecycle: i16,
    pub(super) new_lifecycle: i16,
    pub(super) worlds: Option<(&'a str, &'a str)>,
    pub(super) now: i64,
}
pub(super) async fn change(tx: &mut Tx<'_>, c: Change<'_>) -> Result<(), DurabilityError> {
    if let Some(worlds) = c.worlds {
        return world_transfer::commit(tx, &c, worlds, false).await;
    }
    let (old_sex, new_sex) = c.sex_change.unzip();
    sqlx::query("INSERT INTO game_character_service_changes(character_id,operation_id,purpose,old_revision,new_revision,old_name,new_name,old_lifecycle,new_lifecycle,occurred_at,old_sex,new_sex,store_purchase_request_id) VALUES($1::uuid,$2::uuid,$3,$4::numeric,$4::numeric+1,$5,$6,$7,$8,$9,$10,$11,$12)")
        .bind(c.character).bind(c.operation).bind(c.purpose).bind(c.revision).bind(c.old_name).bind(c.new_name).bind(c.old_lifecycle).bind(c.new_lifecycle).bind(c.now).bind(old_sex).bind(new_sex).bind(c.store_purchase).execute(&mut **tx).await?;
    let result = if let Some(sex) = new_sex {
        sqlx::query("UPDATE game_character_roots SET sex=$2,character_revision=character_revision+1 WHERE character_id=$1::uuid AND character_revision=$3::numeric")
            .bind(c.character).bind(sex).bind(c.revision).execute(&mut **tx).await?
    } else {
        sqlx::query("UPDATE game_character_roots SET name=$2,lifecycle=$3,character_revision=character_revision+1 WHERE character_id=$1::uuid AND character_revision=$4::numeric")
            .bind(c.character).bind(c.new_name).bind(c.new_lifecycle).bind(c.revision).execute(&mut **tx).await?
    };
    if result.rows_affected() != 1 {
        return Err(DurabilityError::InvalidStoredState);
    }
    Ok(())
}

#[cfg(test)]
mod lock_order_tests;
