//! Native VIP transaction owner. Recovery precedes immutable replay; fresh work additionally
//! proves the current session/lease/scope/node. All mutations run through installed definers.
use super::character_authority::{ReconciledCharacterAuthority, assert_recovery_fence};
use super::character_progression::{assert_session_fence, uuid_text};
use super::db::{
    begin_semantic_transaction, commit_semantic_transaction, lock_admission_relations,
};
use super::item_transfer::CurrentCharacterItemFence;
use super::runtime_scope_assignment::NodeIncarnationProof;
use super::{DurabilityError, DurabilityRoot};
use crate::character_recovery_fence::CharacterRecoveryFenceV1;
use crate::domain::premium::PremiumStatus;
use oteryn_protocol_oteryn::vip::{self as wire, Operation, Request};
use serde_json::{Value, json};
use sqlx::{Acquire, Postgres, Row, Transaction};

mod account;

type Result<T> = std::result::Result<T, DurabilityError>;

pub enum VipPrepared {
    Replayed(Value),
    Fresh(Box<VipWrite>),
}
/// An owned proposal, never an authority token: commit independently rechecks every fence.
pub struct VipWrite {
    pub account: [u8; 16],
    root: DurabilityRoot,
    recovery: CharacterRecoveryFenceV1,
    node: NodeIncarnationProof,
    fence: CurrentCharacterItemFence,
    command: u64,
    request: Value,
    operation: Operation,
}

fn canonical(request: &Request) -> Value {
    let icon = crate::domain::vip::icon(request.icon);
    let text = match request.operation {
        Operation::Edit => crate::domain::vip::metadata(&request.text, icon, &request.groups),
        Operation::GroupAdd | Operation::GroupRename => {
            crate::domain::vip::group_name(&request.text)
        }
        _ => Some(request.text.clone()),
    };
    let valid_setting = request.operation.valid_friend_setting(
        request.number,
        (request.operation == Operation::FriendInvitationBlock || !request.text.is_empty())
            .then_some(request.text.as_str()),
        &request.groups,
    );
    let mut groups = request.groups.clone();
    if request.operation == Operation::FriendDisclosure {
        groups.sort_unstable();
    }
    // Retain the original canonical fields for immutable receipts.
    json!({"op":request.operation as u8,"number":request.number,"text":text.as_deref().unwrap_or(&request.text),
        "icon":icon,"notify":request.notify,"groups":groups,"valid":valid_setting && text.is_some() && request.number <= i64::MAX as u64})
}
fn rejected() -> Value {
    json!({"code":10,"revision":0,"number":0,"wait":0})
}
/// Produce the normal VIP wire payload from an immutable durable result.
pub fn encode_receipt(result: &Value) -> Option<Vec<u8>> {
    wire::encode_result(
        u8::try_from(result.get("code")?.as_u64()?).ok()?,
        result.get("revision")?.as_u64()?,
        result.get("number")?.as_u64()?,
        u8::try_from(result.get("wait")?.as_u64()?).ok()?,
        &result
            .get("view")
            .map(serde_json::Value::to_string)
            .unwrap_or_default(),
    )
    .ok()
}

async fn replay(
    tx: &mut Transaction<'_, Postgres>,
    fence: &CurrentCharacterItemFence,
    command: u64,
    request: &Value,
) -> Result<Option<Value>> {
    let row = sqlx::query("SELECT v.character_id=encode($1,'hex')::uuid AND v.binding=sha256(convert_to($4::jsonb::text,'UTF8')) AS matches,v.result FROM game_vip_command_receipts v JOIN game_character_roots r ON r.account_id=v.account_id AND r.world_id=v.world_id WHERE r.character_id=encode($1,'hex')::uuid AND v.world_id=encode($5,'hex')::uuid AND v.game_session_id=encode($2,'hex')::uuid AND v.command_id=$3::text::numeric")
        .bind(fence.character_id.as_bytes().as_slice()).bind(fence.game_session_id.as_bytes().as_slice()).bind(command.to_string()).bind(request).bind(fence.runtime_scope.world_id().as_bytes().as_slice()).fetch_optional(&mut **tx).await?;
    row.map(|row| {
        Ok(if row.try_get::<bool, _>("matches")? {
            row.try_get("result")?
        } else {
            rejected()
        })
    })
    .transpose()
}
async fn lock_command(
    tx: &mut Transaction<'_, Postgres>,
    session: crate::foundation::GameSessionId,
    command: u64,
) -> Result<()> {
    let mut key = [0; 24];
    key[..16].copy_from_slice(session.as_bytes());
    key[16..].copy_from_slice(&command.to_be_bytes());
    sqlx::query(
        "SELECT pg_advisory_xact_lock(hashtextextended('oteryn:vip-command:'||encode($1,'hex'),0))",
    )
    .bind(key.as_slice())
    .execute(&mut **tx)
    .await?;
    Ok(())
}

impl DurabilityRoot {
    /// Resolve the original result after the writer's command transaction settles.
    pub async fn read_vip_receipt(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        fence: CurrentCharacterItemFence,
        reference: crate::foundation::CommandRef,
        request: Request,
    ) -> Result<Option<Value>> {
        if reference.game_session_id() != fence.game_session_id {
            return Err(DurabilityError::InvalidStoredState);
        }
        let recovery = authority
            .record_for(self)
            .map_err(|_| DurabilityError::Unavailable)?;
        let command = reference.command_id().get();
        let request = canonical(&request);
        self.issue_semantic_pass_in_turn()
            .await?
            .run(move |holder, deadline| {
                Box::pin(async move {
                    let mut tx = begin_semantic_transaction(holder, deadline).await?;
                    assert_recovery_fence(&mut tx, &recovery).await?;
                    lock_command(&mut tx, fence.game_session_id, command).await?;
                    let receipt =
                        match account::replay_account(&mut tx, &fence, command, &request).await? {
                            Some(result) => Some(result),
                            None => replay(&mut tx, &fence, command, &request).await?,
                        };
                    super::db::commit_semantic_read(tx, deadline).await?;
                    Ok(receipt)
                })
            })
            .await
    }

    /// Resolve current authority or replay a retained result without consulting Premium/live state.
    pub async fn prepare_vip(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        node: &NodeIncarnationProof,
        fence: CurrentCharacterItemFence,
        command: u64,
        request: Request,
    ) -> Result<VipPrepared> {
        if command == 0 {
            return Ok(VipPrepared::Replayed(rejected()));
        }
        let recovery = authority
            .record_for(self)
            .map_err(|_| DurabilityError::Unavailable)?;
        let root = self.clone();
        let node = node.clone();
        let operation = request.operation;
        let request = canonical(&request);
        self.issue_semantic_pass_in_turn()
            .await?
            .run(move |holder, deadline| {
                Box::pin(async move {
                    let mut tx = begin_semantic_transaction(holder, deadline).await?;
                    assert_recovery_fence(&mut tx, &recovery).await?;
                    if let Some(result) =
                        account::replay_account(&mut tx, &fence, command, &request).await?
                    {
                        commit_semantic_transaction(tx, deadline).await?;
                        return Ok(VipPrepared::Replayed(result));
                    }
                    if !operation.is_query()
                        && let Some(result) = replay(&mut tx, &fence, command, &request).await?
                    {
                        commit_semantic_transaction(tx, deadline).await?;
                        return Ok(VipPrepared::Replayed(result));
                    }
                    let Ok(account) = super::character_progression::lock_and_assert_session_fence(
                        &mut tx, &fence, &node,
                    )
                    .await?
                    else {
                        return Ok(VipPrepared::Replayed(rejected()));
                    };
                    let account = uuid_text(&account)?;
                    commit_semantic_transaction(tx, deadline).await?;
                    Ok(VipPrepared::Fresh(Box::new(VipWrite {
                        account,
                        root,
                        recovery,
                        node,
                        fence,
                        command,
                        request,
                        operation,
                    })))
                })
            })
            .await
    }
}
impl VipWrite {
    /// Retain a listener-down refusal through the same per-operation SQL owner.
    /// The denial-only allowance selector changes no request/hash binding and
    /// preserves recovery, replay, session, node, lease and scope checks.
    pub async fn refuse_unavailable(self) -> Result<Value> {
        if self.operation.is_query() {
            return Err(DurabilityError::Unavailable);
        }
        self.root
            .issue_semantic_pass_in_turn()
            .await?
            .run(move |holder, deadline| {
                Box::pin(async move {
                    let mut tx = begin_semantic_transaction(holder, deadline).await?;
                    let result = self.execute(&mut tx, false, true).await?;
                    commit_semantic_transaction(tx, deadline).await?;
                    Ok(result)
                })
            })
            .await
    }

    /// Commit in the Premium owner's physical transaction before delivery, or a fresh native
    /// semantic transaction for a delivered status. A savepoint rolls back every partial write.
    pub async fn commit(
        self,
        status: PremiumStatus<'_>,
        tx: Option<&mut Transaction<'_, Postgres>>,
    ) -> Result<Value> {
        let premium = !matches!(status, PremiumStatus::NotCurrent);
        if let Some(tx) = tx {
            if !matches!(status, PremiumStatus::NotActivated(_)) {
                return Err(DurabilityError::Unavailable);
            }
            let mut savepoint = tx.begin().await?;
            let result = self.execute(&mut savepoint, premium, false).await;
            match result {
                Ok(result) => {
                    savepoint.commit().await?;
                    Ok(result)
                }
                Err(error) => {
                    savepoint.rollback().await?;
                    Err(error)
                }
            }
        } else {
            if matches!(status, PremiumStatus::NotActivated(_)) {
                return Err(DurabilityError::Unavailable);
            }
            self.root
                .issue_semantic_pass_in_turn()
                .await?
                .run(move |holder, deadline| {
                    Box::pin(async move {
                        let mut tx = begin_semantic_transaction(holder, deadline).await?;
                        let result = self.execute(&mut tx, premium, false).await?;
                        commit_semantic_transaction(tx, deadline).await?;
                        Ok(result)
                    })
                })
                .await
        }
    }
    async fn execute(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        premium: bool,
        unavailable: bool,
    ) -> Result<Value> {
        assert_recovery_fence(tx, &self.recovery).await?;
        {
            lock_command(tx, self.fence.game_session_id, self.command).await?;
            if let Some(result) =
                account::replay_account(tx, &self.fence, self.command, &self.request).await?
            {
                return Ok(result);
            }
        }
        if !self.operation.is_query()
            && let Some(result) = replay(tx, &self.fence, self.command, &self.request).await?
        {
            return Ok(result);
        }
        lock_admission_relations(tx).await?;
        if !self.operation.is_query()
            && let Some(result) = replay(tx, &self.fence, self.command, &self.request).await?
        {
            return Ok(result);
        }
        if assert_session_fence(tx, &self.fence, &self.node)
            .await?
            .is_err()
        {
            return Ok(rejected());
        }
        if self.operation.is_account() {
            return account::execute(tx, self, unavailable).await;
        }
        let record = &self.recovery;
        let hex = |bytes: &[u8]| bytes.iter().map(|b| format!("{b:02x}")).collect::<String>();
        let recovery = json!({"scope":record.authority_scope_id,"generation":record.recovery_generation.to_string(),"event":uuid(&record.recovery_event_id),
            "predecessor":record.predecessor_generation.to_string(),"digest":hex(&record.predecessor_digest),"issued":record.issued_at.to_string(),"issuer":record.issuer_identity});
        let crate::foundation::RuntimeScopeRefV1::Channel {
            world_id,
            channel_id,
        } = self.fence.runtime_scope
        else {
            return Ok(rejected());
        };
        let fact = self.node.fact();
        let fence = json!({"actor":uuid(self.fence.character_id.as_bytes()),"session":uuid(self.fence.game_session_id.as_bytes()),"world":uuid(world_id.as_bytes()),"channel":uuid(channel_id.as_bytes()),
            "connection":self.fence.connection_generation.get().to_string(),"lease":self.fence.character_lease_generation.to_string(),"scope_generation":self.fence.scope_ownership_generation.get().to_string(),
            "node":uuid(fact.node_id().as_bytes()),"node_revision":fact.registration_revision().to_string()});
        let function = match self.operation {
            Operation::Add => "add",
            Operation::Remove => "remove",
            Operation::Edit => "edit",
            Operation::GroupAdd => "group_add",
            Operation::GroupRename => "group_rename",
            Operation::GroupRemove => "group_remove",
            Operation::Accept => "accept",
            Operation::Reject => "reject",
            Operation::Revoke => "revoke",
            Operation::Withdraw => "withdraw",
            Operation::Status => "status",
            Operation::Query => "query",
            _ => return Ok(rejected()),
        };
        // Migration 0716 admits zero only as a denial selector for a write. It
        // cannot grow a list, grant Premium or bypass any original SQL fence.
        let (cap, groups) = if unavailable {
            (0, 0)
        } else {
            vip_caps(premium)
        };
        let result = sqlx::query_scalar(sqlx::AssertSqlSafe(format!(
            "SELECT game_vip_{function}($1,$2,$3::text::numeric,$4,$5,$6)"
        )))
        .bind(recovery)
        .bind(fence)
        .bind(self.command.to_string())
        .bind(&self.request)
        .bind(cap)
        .bind(groups)
        .fetch_one(&mut **tx)
        .await?;
        if self.operation.is_query() {
            account::retain_result(tx, self, &result).await?;
        }
        Ok(result)
    }
}
fn uuid(bytes: &[u8; 16]) -> String {
    let h: String = bytes.iter().map(|b| format!("{b:02x}")).collect();
    format!(
        "{}-{}-{}-{}-{}",
        &h[..8],
        &h[8..12],
        &h[12..16],
        &h[16..20],
        &h[20..]
    )
}
/// (buddy entries, custom groups) the SQL owner admits for a free or premium account.
fn vip_caps(premium: bool) -> (i32, i32) {
    if premium { (100, 5) } else { (20, 0) }
}
#[cfg(test)]
mod crystal_parity_tests {
    /// PAR-S04: Crystal `player_vip.cpp:31-46` admits 20 buddies for a free account and
    /// 100 for premium, and 8 groups for premium only (3 default + 5 custom), 0 for free.
    #[test]
    fn s04_crystal_vip_caps() {
        let crystal_default_groups = 3;
        for (premium, entries, groups) in [(false, 20, 0), (true, 100, 8)] {
            let (cap, custom) = super::vip_caps(premium);
            assert_eq!(cap, entries);
            assert_eq!(
                if premium {
                    custom + crystal_default_groups
                } else {
                    custom
                },
                groups
            );
        }
    }
}
