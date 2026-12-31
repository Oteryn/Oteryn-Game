//! HOUSE-ITEM-WIRE-1: atomic fenced furniture conversion and custody.
use super::consume_transform::HouseActionContext;
use super::db::{
    begin_semantic_transaction, commit_semantic_transaction, lock_admission_relations,
};
use super::house_scope_handoff::HouseId;
use super::item_transfer::CurrentCharacterItemFence;
use super::runtime_scope_assignment::{NodeIncarnationProof, prove_current_incarnation};
use super::{DurabilityError, DurabilityRoot};
use oteryn_protocol_oteryn::house_wrap::{Action, Refusal, Reply, Request};
use sqlx::Row;

#[cfg(any(test, feature = "test-support"))]
tokio::task_local! {
    static LOSE_WRAP_COMMIT: std::sync::Arc<std::sync::atomic::AtomicBool>;
    static STALL_WRAP_COMMIT_RESPONSE: std::cell::Cell<bool>;
}

#[cfg(any(test, feature = "test-support"))]
pub async fn with_house_wrap_commit_transport_loss<F: std::future::Future>(
    armed: std::sync::Arc<std::sync::atomic::AtomicBool>,
    operation: F,
) -> F::Output {
    LOSE_WRAP_COMMIT.scope(armed, operation).await
}

/// Withhold the response to the wrap writer's successful COMMIT.
#[cfg(any(test, feature = "test-support"))]
pub async fn with_house_wrap_stalled_commit_response<F: std::future::Future>(
    operation: F,
) -> (F::Output, bool) {
    STALL_WRAP_COMMIT_RESPONSE
        .scope(std::cell::Cell::new(false), async {
            let result = operation.await;
            (
                result,
                STALL_WRAP_COMMIT_RESPONSE.with(std::cell::Cell::get),
            )
        })
        .await
}

mod purchased_kit;
pub(crate) use purchased_kit::{record_purchased_kit, record_shop_kits};
mod catalogue;
pub use catalogue::{HouseFurnitureCandidate, HouseFurnitureCatalogue};

pub struct HouseWrapCommand {
    pub house: HouseId,
    pub command: u64,
    pub request: Request,
    /// Fenced House actor position for a capability 737 click.
    pub reach_origin: Option<[i32; 3]>,
}

fn wrap_refusal(error: sqlx::Error) -> Result<Reply, DurabilityError> {
    let refusal = match error.as_database_error().map(|e| e.message()) {
        Some("PODIUM_STALE_SESSION" | "WRAP_STALE") => Refusal::Stale,
        Some("WRAP_NO_ACCESS") => Refusal::NoAccess,
        Some("WRAP_NOT_WRAPABLE") => Refusal::NotWrapable,
        Some("WRAP_BLOCKED") => Refusal::Blocked,
        Some("WRAP_INVENTORY_FULL") => Refusal::InventoryFull,
        _ => return Err(error.into()),
    };
    Ok(Reply::Refused(refusal))
}

impl DurabilityRoot {
    /// Read the exact wrap occurrence under its original House fence.
    pub async fn read_house_wrap_receipt(
        &self,
        node: &NodeIncarnationProof,
        fence: CurrentCharacterItemFence,
        house: HouseId,
        command: u64,
        request: Request,
    ) -> Result<Option<Reply>, DurabilityError> {
        if fence.runtime_scope != house.runtime_scope()? {
            return Ok(Some(Reply::Refused(Refusal::NotInHouse)));
        }
        let node_for_replay = node.clone();
        self.issue_semantic_pass_in_turn().await?.run(move |holder, deadline| Box::pin(async move {
            let mut tx = begin_semantic_transaction(holder, deadline).await?;
            // Match the writer's bounded lock so a brief conflict does not make
            // the live probe fail and a recovery miss still fences the writer.
            lock_admission_relations(&mut tx).await?;
            let fact = node_for_replay.fact();
            let receipt: Option<String> = match sqlx::query_scalar("SELECT game_house_furniture_wrap_replay(encode($1,'hex')::uuid,encode($2,'hex')::uuid,$3::text::numeric,$4::text::numeric,$5::text::numeric,encode($6,'hex')::uuid,$7::text::numeric,encode($8,'hex')::uuid,$9,$10::text::numeric,encode($11,'hex')::uuid,$12::text::numeric,$13::smallint,$14)::text")
                .bind(fence.game_session_id.as_bytes().as_slice()).bind(fence.character_id.as_bytes().as_slice())
                .bind(fence.connection_generation.get().to_string()).bind(fence.character_lease_generation.to_string())
                .bind(fence.scope_ownership_generation.get().to_string()).bind(fact.node_id().as_bytes().as_slice())
                .bind(fact.registration_revision().to_string()).bind(house.world_id().as_bytes().as_slice())
                .bind(house.house_key()).bind(command.to_string()).bind(request.item.as_slice())
                .bind(request.acl_revision.to_string()).bind(request.action as i16).bind(request.encode())
                .fetch_one(&mut *tx).await
            {
                Ok(receipt) => receipt,
                Err(error) => return wrap_refusal(error).map(Some),
            };
            let result = if let Some(receipt) = receipt {
                if super::runtime_scope_assignment::observe_current_incarnation(&mut tx, &node_for_replay).await? {
                    Some(Reply::Committed(receipt.parse().map_err(|_| DurabilityError::InvalidStoredState)?))
                } else {
                    Some(Reply::Refused(Refusal::Stale))
                }
            } else {
                None
            };
            super::command_replay::finish_receipt_read(tx, deadline).await?;
            Ok(result)
        })).await
    }

    /// Recover a terminal wrap under the original session fence. The encoded
    /// intent binds the original ACL revision, which may have since advanced.
    pub async fn recover_house_wrap_receipt(
        &self,
        node: &NodeIncarnationProof,
        fence: CurrentCharacterItemFence,
        house: &HouseId,
        command: u64,
        request: Request,
    ) -> Result<Option<Reply>, DurabilityError> {
        if fence.runtime_scope != house.runtime_scope()? {
            return Ok(Some(Reply::Refused(Refusal::NotInHouse)));
        }
        let node = node.clone();
        let house = house.clone();
        self.issue_semantic_pass_in_turn().await?.run(move |holder, deadline| Box::pin(async move {
            let mut tx = begin_semantic_transaction(holder, deadline).await?;
            // Serialize a missing receipt with the House item writer.
            lock_admission_relations(&mut tx).await?;
            sqlx::query("SELECT pg_advisory_xact_lock(hashtextextended('oteryn:house-items:'||encode($1,'hex')::uuid::text||':'||$2,0))")
                .bind(house.world_id().as_bytes().as_slice())
                .bind(house.house_key())
                .execute(&mut *tx)
                .await?;
            let fact = node.fact();
            let receipt: Option<Option<String>> = sqlx::query_scalar(
                "SELECT CASE WHEN character_id=encode($2,'hex')::uuid
                          AND world_id=encode($8,'hex')::uuid AND house_key=$9
                          AND item_instance_id=encode($11,'hex')::uuid AND action=$12 AND intent=$13
                          AND game_item_action_observe_house_current(
                              game_session_id,character_id,$3::text::numeric,$4::text::numeric,
                              $5::text::numeric,encode($6,'hex')::uuid,$7::text::numeric,world_id,house_key)
                        THEN ((before_item->>'state_revision')::numeric+1)::text END
                 FROM game_house_furniture_wrap_evidence
                 WHERE game_session_id=encode($1,'hex')::uuid AND command_id=$10::text::numeric",
            )
            .bind(fence.game_session_id.as_bytes().as_slice())
            .bind(fence.character_id.as_bytes().as_slice())
            .bind(fence.connection_generation.get().to_string())
            .bind(fence.character_lease_generation.to_string())
            .bind(fence.scope_ownership_generation.get().to_string())
            .bind(fact.node_id().as_bytes().as_slice())
            .bind(fact.registration_revision().to_string())
            .bind(house.world_id().as_bytes().as_slice())
            .bind(house.house_key())
            .bind(command.to_string())
            .bind(request.item.as_slice())
            .bind(request.action as i16)
            .bind(request.encode())
            .fetch_optional(&mut *tx)
            .await?;
            let reply = match receipt {
                None => None,
                Some(Some(revision)) if super::runtime_scope_assignment::observe_current_incarnation(&mut tx, &node).await? => {
                    Some(Reply::Committed(revision.parse().map_err(|_| DurabilityError::InvalidStoredState)?))
                }
                Some(_) => Some(Reply::Refused(Refusal::Stale)),
            };
            super::command_replay::finish_receipt_read(tx, deadline).await?;
            Ok(reply)
        })).await
    }

    /// The callback drafts the deterministic conversion from the actual stored definition.
    /// SQL rechecks its pair, revision, custody, session and edit ACL under the write locks.
    pub async fn wrap_house_furniture<F, C>(
        &self,
        node: &NodeIncarnationProof,
        fence: CurrentCharacterItemFence,
        input: HouseWrapCommand,
        conversion: F,
        capacity: C,
    ) -> Result<Reply, DurabilityError>
    where
        F: FnOnce(&str) -> Option<String> + Send + 'static,
        C: FnOnce(&str) -> Option<u8> + Send + 'static,
    {
        let HouseWrapCommand {
            house,
            command,
            request,
            reach_origin,
        } = input;
        if fence.runtime_scope != house.runtime_scope()? {
            return Ok(Reply::Refused(Refusal::NotInHouse));
        }
        let replay = self
            .read_house_wrap_receipt(node, fence, house.clone(), command, request)
            .await?;
        if let Some(reply) = replay {
            return Ok(reply);
        }
        // Crystal src/items/decay/decay.cpp:29-54 runs deadlines independently
        // of map observers. Resolve the current phase before choosing wrapability.
        if !self
            .settle_house_timed_decorations(node, fence, house.clone())
            .await?
        {
            return Ok(Reply::Refused(Refusal::Stale));
        }
        let node = node.clone();
        self.issue_semantic_pass_in_turn().await?.run(move |holder, deadline| Box::pin(async move {
            let mut tx = begin_semantic_transaction(holder, deadline).await?;
            lock_admission_relations(&mut tx).await?;
            if !prove_current_incarnation(&mut tx, &node).await? {
                return Ok(Reply::Refused(Refusal::Stale));
            }
            let key: Option<String> = sqlx::query_scalar("SELECT definition_production_key FROM game_item_instances WHERE item_instance_id=encode($1,'hex')::uuid AND world_id=encode($2,'hex')::uuid")
                .bind(request.item.as_slice()).bind(house.world_id().as_bytes().as_slice()).fetch_optional(&mut *tx).await?;
            let after = key.as_deref().and_then(conversion).unwrap_or_default();
            let unwraps_snowman = request.action == Action::Unwrap && after == WRAP_RULES.snowman;
            // Crystal construction_kits.lua:122-131 counts a construction kit that is built.
            // The common decoration kit 23398 only unwraps finished furniture.
            let builds_kit = request.action == Action::Unwrap
                && key.as_deref() != Some(crate::durability::store::FURNITURE_KIT);
            let backpack: Option<String> = sqlx::query_scalar("SELECT i.definition_production_key FROM game_item_container_slots b JOIN game_item_instances i USING(item_instance_id,world_id) WHERE b.character_id=encode($1,'hex')::uuid AND b.world_id=encode($2,'hex')::uuid AND i.lifecycle=1 AND i.definition_family='Item' AND i.definition_revision_ref='definition-r1'")
                .bind(fence.character_id.as_bytes().as_slice()).bind(house.world_id().as_bytes().as_slice()).fetch_optional(&mut *tx).await?;
            let capacity = backpack.as_deref().and_then(capacity).map(i32::from);
            let fact = node.fact();
            let result = sqlx::query("SELECT game_house_furniture_wrap(encode($1,'hex')::uuid,encode($2,'hex')::uuid,$3::text::numeric,$4::text::numeric,$5::text::numeric,encode($6,'hex')::uuid,$7::text::numeric,encode($8,'hex')::uuid,$9,$10::text::numeric,encode($11,'hex')::uuid,$12::text::numeric,$13::text::numeric,$14::smallint,$15,$16,$17,$18,$19)::text")
                .bind(fence.game_session_id.as_bytes().as_slice()).bind(fence.character_id.as_bytes().as_slice())
                .bind(fence.connection_generation.get().to_string()).bind(fence.character_lease_generation.to_string())
                .bind(fence.scope_ownership_generation.get().to_string()).bind(fact.node_id().as_bytes().as_slice())
                .bind(fact.registration_revision().to_string()).bind(house.world_id().as_bytes().as_slice()).bind(house.house_key())
                .bind(command.to_string()).bind(request.item.as_slice()).bind(request.expected_revision.to_string())
                .bind(request.acl_revision.to_string()).bind(request.action as i16)
                .bind(request.position.iter().flat_map(|v| v.to_be_bytes()).collect::<Vec<_>>())
                .bind(request.encode()).bind(after).bind(capacity).bind(backpack).fetch_one(&mut *tx).await;
            let row = match result {
                Ok(row) => row,
                Err(error) => return wrap_refusal(error),
            };
            let revision = row.try_get::<String,_>(0)?.parse().map_err(|_| DurabilityError::InvalidStoredState)?;
            if let Some(origin) = reach_origin {
                // The fresh receipt captures the source tile for wrap or the
                // destination tile for unwrap under the House writer's locks.
                // Refusing here rolls back the conversion and its receipt.
                let (fresh, position): (bool, Option<Vec<u8>>) = sqlx::query_as(
                    "SELECT created_xact_id IS NOT DISTINCT FROM pg_current_xact_id_if_assigned(),
                            (house_location->>'spatial_position')::bytea
                     FROM game_house_furniture_wrap_receipts
                     WHERE game_session_id=encode($1,'hex')::uuid AND command_id=$2::text::numeric",
                )
                .bind(fence.game_session_id.as_bytes().as_slice())
                .bind(command.to_string())
                .fetch_one(&mut *tx)
                .await?;
                if fresh {
                    let tile = position
                        .as_deref()
                        .and_then(HouseActionContext::decode_spatial_position)
                        .ok_or(DurabilityError::InvalidStoredState)?;
                    if !HouseActionContext::within_reach(origin, tile) {
                        return Ok(Reply::Refused(Refusal::Blocked));
                    }
                }
            }
            if unwraps_snowman {
                // TibiaWiki page 90295, revision 984842 counts each time a Snowman
                // emerges from a package or kit. Only this transaction's receipt counts.
                let event: Option<Vec<u8>> = sqlx::query_scalar(
                    "SELECT uuid_send(transaction_id) FROM game_house_furniture_wrap_evidence \
                     WHERE game_session_id=encode($1,'hex')::uuid AND command_id=$2::text::numeric \
                       AND created_xact_id=pg_current_xact_id_if_assigned()",
                )
                .bind(fence.game_session_id.as_bytes().as_slice())
                .bind(command.to_string())
                .fetch_optional(&mut *tx)
                .await?;
                if let Some(event) = event {
                    let rule = oteryn_gameplay_progression::achievement_granters::THE_SNOWMAN;
                    super::account_achievement::add_progress(
                        &mut tx, fence.character_id, rule.key, rule.total, "oteryn:house-wrap", &event,
                    )
                    .await?;
                }
            }
            if builds_kit {
                // An oven can be wrapped into its kit again; only the first build counts.
                let event: Option<Vec<u8>> = sqlx::query_scalar(
                    "SELECT uuid_send(built.transaction_id) FROM game_house_furniture_wrap_evidence built \
                     WHERE built.game_session_id=encode($1,'hex')::uuid AND built.command_id=$2::text::numeric \
                       AND built.created_xact_id=pg_current_xact_id_if_assigned() \
                       AND NOT EXISTS(SELECT 1 FROM game_house_furniture_wrap_evidence earlier \
                         WHERE earlier.item_instance_id=built.item_instance_id \
                           AND earlier.transaction_id<>built.transaction_id)",
                )
                .bind(fence.game_session_id.as_bytes().as_slice())
                .bind(command.to_string())
                .fetch_optional(&mut *tx)
                .await?;
                if let Some(event) = event {
                    let rule = oteryn_gameplay_progression::achievement_granters::INTERIOR_DECORATOR;
                    super::account_achievement::add_progress(
                        &mut tx, fence.character_id, rule.key, rule.total, "oteryn:house-wrap", &event,
                    )
                    .await?;
                }
            }
            let commit = commit_semantic_transaction(tx, deadline);
            #[cfg(any(test, feature = "test-support"))]
            let commit = async {
                if let Ok(armed) = LOSE_WRAP_COMMIT.try_with(Clone::clone) {
                    super::db::with_commit_transport_loss(armed, commit).await
                } else if STALL_WRAP_COMMIT_RESPONSE.try_with(|_| ()).is_ok() {
                    let (result, stalled) = super::db::with_stalled_commit_response(commit).await;
                    STALL_WRAP_COMMIT_RESPONSE.with(|reached| reached.set(stalled));
                    result
                } else {
                    commit.await
                }
            };
            commit.await?;
            Ok(Reply::Committed(revision))
        })).await
    }
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct WrapRules {
    snowman: &'static str,
}

// Invalid embedded content is a build defect.
#[allow(clippy::expect_used)]
static WRAP_RULES: std::sync::LazyLock<WrapRules> = std::sync::LazyLock::new(|| {
    serde_json::from_str(include_str!("../../../../../content/items/house-wrap.json"))
        .expect("invalid items/house-wrap.json")
});

#[test]
fn loads_wrap_rules() {
    assert!(WRAP_RULES.snowman.starts_with("oteryn:item."));
}
