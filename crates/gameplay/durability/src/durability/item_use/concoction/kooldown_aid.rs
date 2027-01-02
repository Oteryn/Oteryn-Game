//! W09 Kooldown Aid: one canonical item-use burn and its activation receipt.
//! Crystal 201189f8 `data/scripts/systems/concoctions.lua:12-17` and
//! `data/libs/systems/concoctions.lua:179-205`: instant effect, per-kind 24h cooldown.
//! Receipt reads are historical evidence, never permission to reset current actor state.

use crate::durability::character_progression::assert_item_only_fence;
use crate::durability::character_authority::assert_recovery_fence;
use crate::durability::db::pass_locks::PassKeys;
use super::super::super::db::{
    begin_semantic_transaction, commit_semantic_read, lock_admission_relations,
};
use super::super::*;
use crate::durability::command_replay::encode_receipt_fence;
use crate::foundation::CommandRef;
use sha2::{Digest, Sha256};

oteryn_gameplay_domain::content_profile!(include_str!("../../../../../../../content/items/kooldown-aid-use.json"),
    kooldown_aid_key: Key,
);

pub const KOOLDOWN_AID_KEY: &str = PROFILE.kooldown_aid_key;

impl DurabilityRoot {
    /// Read the exact original intent before resolving a possibly consumed source handle.
    pub async fn read_kooldown_aid_receipt(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        fence: CurrentCharacterItemFence,
        command: CommandRef,
        wire: Vec<u8>,
    ) -> Result<bool> {
        self.find_kooldown_aid_receipt(authority, fence, command, wire, None)
            .await
    }

    /// Live settlement proves the receipt and current item authority in the same pass.
    pub async fn read_current_kooldown_aid_receipt(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        node: &NodeIncarnationProof,
        fence: CurrentCharacterItemFence,
        command: CommandRef,
        wire: Vec<u8>,
    ) -> Result<bool> {
        self.find_kooldown_aid_receipt(authority, fence, command, wire, Some(node.clone()))
            .await
    }

    /// Settle a retained write under its original receipt binding, after the writer lock.
    pub async fn read_retained_kooldown_aid_receipt(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        fence: CurrentCharacterItemFence,
        command: CommandRef,
        wire: Vec<u8>,
    ) -> Result<bool> {
        if command.game_session_id() != fence.game_session_id {
            return Err(ItemUseError::InvalidInput);
        }
        read_fenced_use(self, authority, None, fence, move |connection| {
            Box::pin(async move { read_receipt(connection, fence, command, &wire).await })
        }).await
    }

    async fn find_kooldown_aid_receipt(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        fence: CurrentCharacterItemFence,
        command: CommandRef,
        wire: Vec<u8>,
        live_node: Option<NodeIncarnationProof>,
    ) -> Result<bool> {
        if command.game_session_id() != fence.game_session_id {
            return Err(ItemUseError::InvalidInput);
        }
        let recovery = authority
            .record_for(self)
            .map_err(|_| ItemUseError::AuthorityRejected)?;
        self.issue_owned_pass_in_turn(PassKeys::of_character(fence.character_id))
            .await?
            .run(move |holder, deadline| {
                Box::pin(async move {
                    let mut tx = begin_semantic_transaction(holder, deadline).await?;
                    assert_recovery_fence(&mut tx, &recovery).await?;
                    lock_admission_relations(&mut tx).await?;
                    if let Some(node) = live_node {
                        match assert_item_only_fence(&mut tx, &fence, &node).await? {
                            Ok(_) => {}
                            Err(CharacterProgressionError::Unavailable(error)) => {
                                return Err(error);
                            }
                            Err(_) => return Ok(Err(ItemUseError::AuthorityRejected)),
                        }
                    } else {
                        crate::durability::db::lock_session_writers(
                            &mut tx,
                            command.game_session_id(),
                        )
                        .await?;
                    }
                    let result = read_receipt(&mut tx, fence, command, &wire).await;
                    if let Err(ItemUseError::Unavailable(error)) = result {
                        return Err(error);
                    }
                    commit_semantic_read(tx, deadline).await?;
                    Ok(result)
                })
            })
            .await?
    }

    /// Compose the activation with the existing canonical burn and audit, never a second
    /// inventory mutation. Unknown commit outcomes retain this exact request at the caller.
    pub async fn commit_kooldown_aid(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        node: &NodeIncarnationProof,
        fence: CurrentCharacterItemFence,
        request: ItemUseRequest,
        wire: Vec<u8>,
    ) -> Result<ItemUseOutcome> {
        request.validate()?;
        if request.kind != ItemUseKind::Concoction
            || request.source_definition.family != "Item"
            || request.source_definition.production_key != KOOLDOWN_AID_KEY
            || !matches!(request.flask, ItemUseFlaskPlan::None)
        {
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
                    let mut tx = begin_type2_transaction(holder, deadline).await?;
                    assert_recovery_fence(&mut tx, &recovery).await?;
                    lock_admission_relations(&mut tx).await?;
                    let root = match assert_item_only_fence(&mut tx, &fence, &node).await? {
                        Ok(root) => root,
                        Err(CharacterProgressionError::Unavailable(error)) => return Err(error),
                        Err(_) => return Ok(Err(ItemUseError::AuthorityRejected)),
                    };
                    if root.content_revision != request.content_revision
                        || root.ruleset_revision != request.ruleset_revision
                    {
                        return Ok(Err(ItemUseError::StaleState));
                    }
                    match super::receipt_matches(&mut tx, &fence, &request, &wire).await {
                        Ok(_) => {}
                        Err(ItemUseError::Unavailable(error)) => return Err(error),
                        Err(error) => return Ok(Err(error)),
                    }
                    match replay(&mut tx, &fence, &request).await {
                        Ok(Some(outcome)) => {
                            tx.commit(deadline).await?;
                            return Ok(Ok(outcome));
                        }
                        Ok(None) => {}
                        Err(ItemUseError::Unavailable(error)) => return Err(error),
                        Err(error) => return Ok(Err(error)),
                    }
                    let cooling: bool = sqlx::query_scalar(
                        "SELECT EXISTS(SELECT 1 FROM game_character_concoction_effects \
                          WHERE character_id=encode($1,'hex')::uuid AND concoction='kooldown_aid' \
                            AND started_at+interval '24 hours'>public.game_daily_effect_now())",
                    )
                    .bind(fence.character_id.as_bytes().as_slice())
                    .fetch_one(&mut **tx)
                    .await?;
                    if cooling {
                        return Ok(Err(ItemUseError::Cooldown));
                    }
                    let tuple = tx.tuple();
                    let outcome = match write(&mut tx, &fence, &request, tuple).await {
                        Ok(outcome) => outcome,
                        Err(ItemUseError::Unavailable(error)) => return Err(error),
                        Err(error) => return Ok(Err(error)),
                    };
                    sqlx::query(
                        "INSERT INTO game_character_concoction_effects \
                         (transaction_id,character_id,concoction,started_at,expires_at,wire_binding,wire_intent,original_fence) \
                         SELECT encode($1,'hex')::uuid,encode($2,'hex')::uuid, \
                                'kooldown_aid',at,at,$3,$4,$5 \
                           FROM (SELECT public.game_daily_effect_now() AS at) instant",
                    )
                    .bind(request.transaction_id.as_slice())
                    .bind(fence.character_id.as_bytes().as_slice())
                    .bind(Sha256::digest(&wire).as_slice())
                    .bind(wire)
                    .bind(encode_receipt_fence(fence))
                    .execute(&mut **tx)
                    .await?;
                    tx.commit(deadline).await?;
                    Ok(Ok(outcome))
                })
            })
            .await?
    }
}


async fn read_receipt(
    connection: &mut PgConnection,
    fence: CurrentCharacterItemFence,
    command: CommandRef,
    wire: &[u8],
) -> Result<bool> {
                    let matches: Option<bool> = sqlx::query_scalar(
                        "SELECT (u.character_id=encode($3,'hex')::uuid AND e.original_fence=$4
                                   AND e.wire_intent=$5) IS TRUE
                           FROM game_item_use_records u
                           LEFT JOIN game_character_concoction_effects e USING(transaction_id)
                          WHERE u.game_session_id=encode($1,'hex')::uuid
                            AND u.command_id=$2::text::numeric AND u.cause_kind=527
                            AND u.source_definition_production_key=$6",
    )
    .bind(command.game_session_id().as_bytes().as_slice())
    .bind(command.command_id().get().to_string())
    .bind(fence.character_id.as_bytes().as_slice())
    .bind(encode_receipt_fence(fence))
    .bind(wire)
    .bind(KOOLDOWN_AID_KEY)
    .fetch_optional(connection)
    .await?;
    match matches {
        None => Ok(false),
        Some(true) => Ok(true),
        Some(false) => Err(ItemUseError::ConflictingCommand),
    }
}
