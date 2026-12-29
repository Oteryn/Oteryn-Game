//! Game-owned, account-scoped persistent bans. Account UUIDs come exclusively
//! from authenticated admission and are checked under the controller fence.
use super::*;
use crate::durability::character_progression::{assert_session_fence, uuid_text};
use crate::durability::db::{commit_semantic_read, lock_admission_relations};
use crate::durability::fresh_admission::FreshAdmissionStore;
use crate::durability::house_hireling::fence::active_house_session_account;
use crate::durability::item_transfer::CurrentCharacterItemFence;
use crate::foundation::{
    AuthenticatedTransportRefV1, GameSessionAuthoritySnapshot, GameSessionState,
};
impl DurabilityRoot {
    pub async fn cast_account_banned(
        &self,
        node: &NodeIncarnationProof,
        owner: [u8; 16],
        subject: [u8; 16],
    ) -> Result<bool, DurabilityError> {
        let node = node.clone();
        self.issue_semantic_pass_in_turn().await?.run(move |holder,deadline| Box::pin(async move {
            let mut tx=begin_semantic_transaction(holder,deadline).await?;
            if !prove_current_incarnation(&mut tx,&node).await? {return Err(DurabilityError::Unavailable);}
            // A join must wait for an in-flight ban's outcome before reading absence.
            sqlx::query("SELECT pg_advisory_xact_lock_shared(hashtextextended(encode($1,'hex'),1095))").bind(owner.as_slice()).execute(&mut *tx).await?;
            let banned=sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM game_cast_account_bans WHERE owner_account=$1 AND subject_account=$2)").bind(owner.as_slice()).bind(subject.as_slice()).fetch_one(&mut *tx).await?;
            commit_semantic_read(tx,deadline).await?;Ok(banned)
        })).await
    }
    /// Ban and its immutable audit event commit together, before active viewers
    /// are disconnected. Retrying an existing ban emits no duplicate event.
    pub async fn ban_cast_account(
        &self,
        node: &NodeIncarnationProof,
        controller: GameSessionAuthoritySnapshot<AuthenticatedTransportRefV1>,
        owner: [u8; 16],
        subject: [u8; 16],
        record: CastAuditRecord,
    ) -> Result<(), DurabilityError> {
        if owner == [0; 16]
            || subject == [0; 16]
            || owner == subject
            || record.kind != 12
            || record.subject_account.as_deref() != Some(subject.as_slice())
            || record.target_session.as_slice() != controller.current_game_session_id().as_bytes()
            || controller.session_state() != GameSessionState::Active
            || controller.current_transport().is_none()
            || record.cast_id.len() != 16
        {
            return Err(DurabilityError::InvalidStoredState);
        }
        let fence = CurrentCharacterItemFence {
            character_id: crate::domain::CharacterId::from_bytes(
                *controller.commit().character_id().as_bytes(),
            )
            .map_err(|_| DurabilityError::InvalidStoredState)?,
            game_session_id: controller.current_game_session_id(),
            connection_generation: controller.current_connection_generation(),
            character_lease_generation: controller.current_character_lease().generation(),
            runtime_scope: controller.current_runtime_scope(),
            scope_ownership_generation: controller.current_scope_generation(),
        };
        let sessions = FreshAdmissionStore::from_root(self.clone());
        let node = node.clone();
        self.issue_semantic_pass_in_turn().await?.run(move |holder,deadline| Box::pin(async move {
            let mut tx=begin_semantic_transaction(holder,deadline).await?;
            lock_admission_relations(&mut tx).await?;
            let account=match assert_session_fence(&mut tx,&fence,&node).await? {
                Ok(account)=>account,
                Err(_)=>active_house_session_account(&mut tx,&node,&fence).await?
                    .ok_or(DurabilityError::CommitRejected)?,
            };
            if uuid_text(&account)? != owner
                || sessions.current_session_in_transaction(&mut tx,fence.game_session_id).await? != controller
            {
                return Err(DurabilityError::CommitRejected);
            }
            sqlx::query("SELECT pg_advisory_xact_lock(hashtextextended(encode($1,'hex'),1095))").bind(owner.as_slice()).execute(&mut *tx).await?;
            let exists:bool=sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM game_cast_account_bans WHERE owner_account=$1 AND subject_account=$2)").bind(owner.as_slice()).bind(subject.as_slice()).fetch_one(&mut *tx).await?;
            if !exists {
                let count:i64=sqlx::query_scalar("SELECT count(*) FROM game_cast_account_bans WHERE owner_account=$1").bind(owner.as_slice()).fetch_one(&mut *tx).await?;
                if count>=512 {return Err(DurabilityError::InvalidStoredState);}
                sqlx::query("INSERT INTO game_cast_account_bans(owner_account,subject_account) VALUES($1,$2)").bind(owner.as_slice()).bind(subject.as_slice()).execute(&mut *tx).await?;
                let raw:Vec<u8>=sqlx::query_scalar("SELECT uuid_send(game_character_uuid_v7())").fetch_one(&mut *tx).await?;
                let incarnation=raw.try_into().map_err(|_|DurabilityError::InvalidStoredState)?;
                let record=CastAuditRecord {ordinal:1,..record};
                write_batch(&mut tx,&node,incarnation,vec![record]).await?;
            }
            commit_semantic_transaction(tx,deadline).await?;Ok(())
        })).await
    }
}
