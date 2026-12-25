//! Durable House sleeper, owner wake and terminal session transitions.
//!
//! This is the durable participant, not a map/reservation or offline-training
//! authority. A House runtime must supply its resolved head, native sex and
//! reserved skill. The Channel composition supplies no such owner. In particular,
//! a stored coordinate or a client handle must never construct this context.

use super::character_authority::{ReconciledCharacterAuthority, assert_recovery_fence};
use super::character_last_position::{
    FinalLastPosition, HouseLastPosition, LastPositionKey, LastPositionWrite,
    upsert_scoped_last_position,
};
use super::db::{
    begin_semantic_transaction, commit_semantic_transaction, lock_admission_relations,
};
use super::house_scope_handoff::HouseId;
use super::item_transfer::CurrentCharacterItemFence;
use super::runtime_scope_assignment::{NodeIncarnationProof, prove_current_incarnation};
use super::spell_house_abi::HousePresenceProof;
use super::{DurabilityError, DurabilityRoot};
use crate::content::LogicalCell;
use crate::domain::appearance::Sex;
use crate::foundation::{AuthenticatedTransportRefV1, ChannelId, CommandId};
use tokio::time::Instant;

/// Immutable intent from the owning House runtime; all durable fences and ACLs
/// are independently read at commit. These fields do not prove placement.
#[derive(Debug, Clone)]
pub struct BedSleepRequest {
    pub fence: CurrentCharacterItemFence,
    pub transport: AuthenticatedTransportRefV1,
    pub command_id: u64,
    pub house: HouseId,
    pub head: LogicalCell,
    pub sex: Sex,
    pub skill: u8,
    /// Final living actor capture, committed with the terminal sleep. Legacy producers
    /// without a capture cannot receive bed regeneration.
    pub final_position: Option<FinalLastPosition>,
}

/// Available only on an authority with the current House owner context. Keeping
/// the recovery authority borrowed prevents detached historical recovery claims.
pub struct BedSleepOwner<'a, 'f, 's> {
    pub root: &'a DurabilityRoot,
    pub recovery: &'a ReconciledCharacterAuthority<'f, 's>,
    pub node: &'a NodeIncarnationProof,
    pub presence: &'a (dyn HousePresenceProof + Sync),
    pub request: BedSleepRequest,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BedSleepOutcome {
    Slept,
    Stale,
    Denied,
    Occupied,
    Conflict,
}

/// One ordinary USE against a pair resolved by the native House owner.
#[derive(Clone)]
pub struct BedUseRequest {
    pub context: super::consume_transform::HouseActionContext,
    pub origin_channel: ChannelId,
    pub transport: AuthenticatedTransportRefV1,
    pub command_id: u64,
    pub placement: BedUsePlacement,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BedUsePlacement {
    pub bundle_digest: [u8; 32],
    pub head: BedUsePart,
    pub foot: BedUsePart,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BedUsePart {
    pub placement_key: u64,
    pub revision: u64,
}

#[derive(Debug, PartialEq, Eq)]
pub enum BedUseReceipt {
    Vacant,
    Occupied,
    Woken,
    Absent,
    BindingMismatch,
    Unfenced,
}

pub enum BedUseOutcome {
    Vacant(BedAccessEvidence),
    Occupied,
    Woken,
    Denied,
    Stale,
    RolledBack,
}

/// The native grant used to open a bed dialog. Skill selection checks it again
/// under the current session and ACL locks before committing a sleep.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BedAccessEvidence {
    pub acl_revision: u64,
    pub guild_revisions: Option<serde_json::Value>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BedReservation {
    pub placement: BedUsePlacement,
    pub access: BedAccessEvidence,
}

async fn read_bed_access(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    house: &HouseId,
    fence: CurrentCharacterItemFence,
) -> Result<Option<BedAccessEvidence>, DurabilityError> {
    let row: Option<(String, Option<serde_json::Value>)> = sqlx::query_as(
        "SELECT acl_revision::text,guild_revisions FROM game_house_bed_access(\
         encode($1,'hex')::uuid,$2,encode($3,'hex')::uuid)",
    )
    .bind(house.world_id().as_bytes().as_slice())
    .bind(house.house_key())
    .bind(fence.character_id.as_bytes().as_slice())
    .fetch_optional(&mut **tx)
    .await?;
    row.map(|(revision, guild_revisions)| {
        Ok(BedAccessEvidence {
            acl_revision: revision
                .parse()
                .map_err(|_| DurabilityError::InvalidStoredState)?,
            guild_revisions,
        })
    })
    .transpose()
}

impl DurabilityRoot {
    pub async fn use_house_bed(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        node: &NodeIncarnationProof,
        request: BedUseRequest,
        deadline: Instant,
    ) -> Result<BedUseOutcome, DurabilityError> {
        let Ok(recovery) = authority.record_for(self) else {
            return Ok(BedUseOutcome::Stale);
        };
        let pass = self.try_issue_semantic_pass_by(deadline)?;
        let node = node.clone();
        let mut commit_started = false;
        let result = pass
            .run_with_context(&mut commit_started, move |holder, deadline, commit_started| {
                Box::pin(async move {
                    let mut tx = begin_semantic_transaction(holder, deadline).await?;
                    assert_recovery_fence(&mut tx, &recovery).await?;
                    lock_admission_relations(&mut tx).await?;
                    let fence = request.context.fence();
                    let house = request.context.house();
                    if super::house_hireling::fence::assert_house_custody_fence(
                        &mut tx,
                        &node,
                        &fence,
                        *request.origin_channel.as_bytes(),
                    )
                    .await?
                    .as_ref()
                        != Some(house)
                    {
                        super::db::commit_semantic_read(tx, deadline).await?;
                        return Ok(BedUseOutcome::Stale);
                    }
                    let fact = node.fact();
                    let value: String = sqlx::query_scalar(
                        "SELECT game_house_bed_use(encode($1,'hex')::uuid,encode($2,'hex')::uuid,\
                         encode($3,'hex')::uuid,$4,$5::text::numeric,$6::text::numeric,$7::text::numeric,\
                         $8,$9::text::numeric,$10,$11::text::numeric,$12::text::numeric,\
                         $13::text::numeric,$14::text::numeric,encode($15,'hex')::uuid,$16::text::numeric)",
                    )
                    .bind(fence.game_session_id.as_bytes().as_slice())
                    .bind(fence.character_id.as_bytes().as_slice())
                    .bind(house.world_id().as_bytes().as_slice())
                    .bind(house.house_key())
                    .bind(fence.connection_generation.get().to_string())
                    .bind(fence.character_lease_generation.to_string())
                    .bind(fence.scope_ownership_generation.get().to_string())
                    .bind(request.transport.to_bytes().as_slice())
                    .bind(request.command_id.to_string())
                    .bind(request.placement.bundle_digest.as_slice())
                    .bind(request.placement.head.placement_key.to_string())
                    .bind(request.placement.head.revision.to_string())
                    .bind(request.placement.foot.placement_key.to_string())
                    .bind(request.placement.foot.revision.to_string())
                    .bind(fact.node_id().as_bytes().as_slice())
                    .bind(fact.registration_revision().to_string())
                    .fetch_one(&mut *tx)
                    .await?;
                    let outcome = match value.as_str() {
                        "denied" => BedUseOutcome::Denied,
                        "stale" => BedUseOutcome::Stale,
                        "vacant" => match read_bed_access(&mut tx, house, fence).await? {
                            Some(access) => BedUseOutcome::Vacant(access),
                            None => BedUseOutcome::Denied,
                        },
                        "occupied" => BedUseOutcome::Occupied,
                        "woken" => BedUseOutcome::Woken,
                        _ => return Err(DurabilityError::InvalidStoredState),
                    };
                    *commit_started = matches!(value.as_str(), "vacant" | "occupied" | "woken");
                    if *commit_started {
                        super::db::house_command_ordinal_issued(fence.game_session_id, request.command_id);
                        commit_semantic_transaction(tx, deadline).await?;
                    } else {
                        super::db::commit_semantic_read(tx, deadline).await?;
                    }
                    Ok(outcome)
                })
            })
            .await;
        match result {
            Err(DurabilityError::CommitRejected | DurabilityError::CommitTransactionTimeout) => {
                Ok(BedUseOutcome::RolledBack)
            }
            // Dropping a pass before COMMIT rolls back the sleeper and receipt together.
            Err(_) if !commit_started => Ok(BedUseOutcome::RolledBack),
            result => result,
        }
    }

    pub async fn read_house_bed_use_receipt(
        &self,
        fence: CurrentCharacterItemFence,
        transport: AuthenticatedTransportRefV1,
        command: CommandId,
        deadline: Instant,
    ) -> Result<BedUseReceipt, DurabilityError> {
        self.try_issue_semantic_pass_by(deadline)?
            .run(move |holder, _| {
                Box::pin(async move {
                    let value: String = sqlx::query_scalar(
                        "SELECT game_house_bed_use_receipt(encode($1,'hex')::uuid,\
                         encode($2,'hex')::uuid,$3::text::numeric,$4::text::numeric,\
                         $5::text::numeric,$6,$7::text::numeric)",
                    )
                    .bind(fence.game_session_id.as_bytes().as_slice())
                    .bind(fence.character_id.as_bytes().as_slice())
                    .bind(fence.connection_generation.get().to_string())
                    .bind(fence.character_lease_generation.to_string())
                    .bind(fence.scope_ownership_generation.get().to_string())
                    .bind(transport.to_bytes().as_slice())
                    .bind(command.get().to_string())
                    .fetch_one(&mut **holder)
                    .await?;
                    match value.as_str() {
                        "vacant" => Ok(BedUseReceipt::Vacant),
                        "occupied" => Ok(BedUseReceipt::Occupied),
                        "woken" => Ok(BedUseReceipt::Woken),
                        "absent" => Ok(BedUseReceipt::Absent),
                        "binding_mismatch" => Ok(BedUseReceipt::BindingMismatch),
                        "unfenced" => Ok(BedUseReceipt::Unfenced),
                        _ => Err(DurabilityError::InvalidStoredState),
                    }
                })
            })
            .await
    }
}

impl BedSleepOwner<'_, '_, '_> {
    /// Commit the sleeper, receipt and terminal House session together. A retry
    /// returns the first receipt; a changed intent, stale fence or occupied bed
    /// cannot write. This transaction emits no type-2 audit event.
    pub async fn commit(self) -> Result<BedSleepOutcome, DurabilityError> {
        self.commit_with_house_position(None).await
    }

    /// Native House capture retains its origin routing metadata in the same transaction.
    pub async fn commit_with_house_position(
        self,
        final_house: Option<(HouseLastPosition, String)>,
    ) -> Result<BedSleepOutcome, DurabilityError> {
        self.commit_with_house_reservation(final_house, None).await
    }

    pub async fn commit_with_house_reservation(
        self,
        final_house: Option<(HouseLastPosition, String)>,
        reservation: Option<BedReservation>,
    ) -> Result<BedSleepOutcome, DurabilityError> {
        let (final_house, account) = match final_house {
            Some((house, account)) => (Some(house), Some(account)),
            None => (None, None),
        };
        let request = self.request;
        if request.final_position.is_some_and(|final_position| {
            final_position.write_sequence == 0
                || final_position.record.world_id != request.house.world_id()
                || final_position.record.rest.is_none()
        }) || final_house
            .as_ref()
            .is_some_and(|house| request.final_position.is_none() || house.house != request.house)
            || request.command_id == 0
            || !(1..=6).contains(&request.skill)
            || request.fence.runtime_scope != request.house.runtime_scope()?
            || self.presence.world() != request.house.world_id()
            || self.presence.house_key() != request.house.house_key()
            || self.presence.actor_session() != request.fence.game_session_id
            || self.presence.scope_generation() != request.fence.scope_ownership_generation.get()
        {
            return Ok(BedSleepOutcome::Denied);
        }
        let recovery = self
            .recovery
            .record_for(self.root)
            .map_err(|_| DurabilityError::Unavailable)?;
        let node = self.node.clone();
        let plan = BedSleepPlan {
            request,
            recovery,
            node,
            final_house,
            reservation,
        };
        if let Some(account) = account {
            let store = super::fresh_admission::FreshAdmissionStore::from_root(self.root.clone())
                .with_house_release_owner(&plan.node);
            let (current, now) = store
                .current_session_at(plan.request.fence.game_session_id)
                .await?;
            if current.session_state() != crate::foundation::GameSessionState::Active
                || current.current_transport() != Some(plan.request.transport)
            {
                return Ok(BedSleepOutcome::Stale);
            }
            let Some(transition) =
                Box::pin(store.prepare_current_claims_release(current, now, &account)).await?
            else {
                return Ok(BedSleepOutcome::Stale);
            };
            let (_, outcome) = Box::pin(store.release_with_bed(&transition, Some(plan))).await?;
            return outcome.ok_or(DurabilityError::InvalidStoredState);
        }
        self.root
            .issue_semantic_pass_in_turn()
            .await?
            .run(move |holder, deadline| {
                Box::pin(async move {
                    let mut tx = begin_semantic_transaction(holder, deadline).await?;
                    let outcome = plan.apply(&mut tx).await?;
                    commit_semantic_transaction(tx, deadline).await?;
                    Ok(outcome)
                })
            })
            .await
    }
}

/// Owned transaction participant; only the validated BedSleepOwner constructs it.
pub(in crate::durability) struct BedSleepPlan {
    request: BedSleepRequest,
    recovery: crate::character_recovery_fence::CharacterRecoveryFenceV1,
    node: NodeIncarnationProof,
    final_house: Option<HouseLastPosition>,
    reservation: Option<BedReservation>,
}
impl BedSleepPlan {
    pub(in crate::durability) async fn apply(
        self,
        tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    ) -> Result<BedSleepOutcome, DurabilityError> {
        let request = &self.request;
        let recovery = &self.recovery;
        let node = &self.node;
        assert_recovery_fence(tx, recovery).await?;
        lock_admission_relations(tx).await?;
        if !prove_current_incarnation(tx, node).await? {
            return Ok(BedSleepOutcome::Stale);
        }
        // Serialize the historical-receipt check with the SQL sleep owner.
        sqlx::query("SELECT 1 FROM game_durability_reconnect_sessions WHERE game_session_id=encode($1,'hex')::uuid FOR UPDATE")
        .bind(request.fence.game_session_id.as_bytes().as_slice()).fetch_optional(&mut **tx).await?;
        let replayed: bool = sqlx::query_scalar(
            "SELECT game_house_bed_sleep_receipted(encode($1,'hex')::uuid,$2::text::numeric)",
        )
        .bind(request.fence.game_session_id.as_bytes().as_slice())
        .bind(request.command_id.to_string())
        .fetch_one(&mut **tx)
        .await?;
        if !replayed
            && let Some(house) = &self.final_house
            && super::house_hireling::fence::assert_house_custody_fence(
                tx,
                node,
                &request.fence,
                *house.origin_channel.as_bytes(),
            )
            .await?
            .as_ref()
                != Some(&request.house)
        {
            return Ok(BedSleepOutcome::Stale);
        }
        if !replayed && let Some(reserved) = self.reservation {
            let revoked: bool =
                sqlx::query_scalar("SELECT game_security_session_revoked(encode($1,'hex')::uuid)")
                    .bind(request.fence.game_session_id.as_bytes().as_slice())
                    .fetch_one(&mut **tx)
                    .await?;
            if revoked {
                return Ok(BedSleepOutcome::Stale);
            }
            // The native owner authorizes the current revision, including
            // grants that changed after USE but still admit this character.
            let Some(current) = read_bed_access(tx, &request.house, request.fence).await? else {
                return Ok(BedSleepOutcome::Denied);
            };
            if current != reserved.access {
                use oteryn_error_codes::{FieldValue, Level, Line, emit};
                emit(
                    "oteryn-game-server",
                    &Line::new(Level::Debug, "durability", "bed_access_revalidated")
                        .field(
                            "reserved_acl_revision",
                            FieldValue::U64(reserved.access.acl_revision),
                        )
                        .field(
                            "current_acl_revision",
                            FieldValue::U64(current.acl_revision),
                        ),
                );
            }
            let placement = reserved.placement;
            let current_placement: bool = sqlx::query_scalar(
                "SELECT game_house_bed_placement_current(encode($1,'hex')::uuid,\
                 $2,$3,$4::text::numeric,$5::text::numeric,$6::text::numeric,$7::text::numeric)",
            )
            .bind(request.house.world_id().as_bytes().as_slice())
            .bind(request.house.house_key())
            .bind(placement.bundle_digest.as_slice())
            .bind(placement.head.placement_key.to_string())
            .bind(placement.head.revision.to_string())
            .bind(placement.foot.placement_key.to_string())
            .bind(placement.foot.revision.to_string())
            .fetch_one(&mut **tx)
            .await?;
            if !current_placement {
                return Ok(BedSleepOutcome::Stale);
            }
        }
        let fact = node.fact();
        let value: String = sqlx::query_scalar(
            "SELECT game_house_bed_sleep(encode($1,'hex')::uuid,\
         encode($2,'hex')::uuid,encode($3,'hex')::uuid,$4,\
         $5::text::numeric,$6::text::numeric,$7::text::numeric,\
         $8,$9::text::numeric,$10,$11,$12,$13,$14,\
         encode($15,'hex')::uuid,$16::text::numeric)",
        )
        .bind(request.fence.game_session_id.as_bytes().as_slice())
        .bind(request.fence.character_id.as_bytes().as_slice())
        .bind(request.house.world_id().as_bytes().as_slice())
        .bind(request.house.house_key())
        .bind(request.fence.connection_generation.get().to_string())
        .bind(request.fence.character_lease_generation.to_string())
        .bind(request.fence.scope_ownership_generation.get().to_string())
        .bind(request.transport.to_bytes().as_slice())
        .bind(request.command_id.to_string())
        .bind(request.head.x)
        .bind(request.head.y)
        .bind(request.head.z)
        .bind(match request.sex {
            Sex::Female => "female",
            Sex::Male => "male",
        })
        .bind(i32::from(request.skill))
        .bind(fact.node_id().as_bytes().as_slice())
        .bind(fact.registration_revision().to_string())
        .fetch_one(&mut **tx)
        .await?;
        let outcome = match value.as_str() {
            "slept" => BedSleepOutcome::Slept,
            "stale" => BedSleepOutcome::Stale,
            "denied" => BedSleepOutcome::Denied,
            "occupied" => BedSleepOutcome::Occupied,
            "conflict" => BedSleepOutcome::Conflict,
            _ => return Err(DurabilityError::InvalidStoredState),
        };
        if outcome == BedSleepOutcome::Slept
            && !replayed
            && let Some(final_position) = request.final_position
        {
            let key = LastPositionKey {
                character_lease_generation: request.fence.character_lease_generation,
                write_sequence: final_position.write_sequence,
            };
            if upsert_scoped_last_position(
                tx,
                request.fence.character_id.as_bytes(),
                key,
                &final_position.record,
                self.final_house.as_ref(),
            )
            .await?
                != LastPositionWrite::Written
            {
                return Err(DurabilityError::InvalidStoredState);
            }
        }
        Ok(outcome)
    }
}

impl DurabilityRoot {
    /// A historical key can select evidence only through the current controller's custody.
    pub async fn read_bed_sleep_receipt(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        node: &NodeIncarnationProof,
        fence: CurrentCharacterItemFence,
        house_origin: Option<crate::foundation::ChannelId>,
        transport: AuthenticatedTransportRefV1,
        original: crate::foundation::CommandRef,
    ) -> Result<Option<u64>, DurabilityError> {
        let recovery = authority
            .record_for(self)
            .map_err(|_| DurabilityError::Unavailable)?;
        let node = node.clone();
        self.issue_semantic_pass_in_turn().await?
            .run(move |holder, deadline| Box::pin(async move {
                let mut tx = begin_semantic_transaction(holder, deadline).await?;
                assert_recovery_fence(&mut tx, &recovery).await?;
                if !super::weapon_proficiency_state::command_receipt_fence(
                    &mut tx, &node, &fence, house_origin,
                ).await? {
                    return Err(DurabilityError::Unavailable);
                }
                let stamp: Option<i64> = sqlx::query_scalar(
                    "SELECT game_house_bed_sleep_receipt_read(encode($1,'hex')::uuid,
                        encode($2,'hex')::uuid,encode($3,'hex')::uuid,$4::text::numeric,
                        $5::text::numeric,$6::text::numeric,$7,encode($8,'hex')::uuid,$9::text::numeric)",
                )
                .bind(fence.game_session_id.as_bytes().as_slice())
                .bind(fence.character_id.as_bytes().as_slice())
                .bind(fence.runtime_scope.world_id().as_bytes().as_slice())
                .bind(fence.connection_generation.get().to_string())
                .bind(fence.character_lease_generation.to_string())
                .bind(fence.scope_ownership_generation.get().to_string())
                .bind(transport.to_bytes().as_slice())
                .bind(original.game_session_id().as_bytes().as_slice())
                .bind(original.command_id().get().to_string())
                .fetch_one(&mut *tx).await?;
                super::db::commit_semantic_read(tx, deadline).await?;
                stamp.map(|value| u64::try_from(value).map_err(|_| DurabilityError::InvalidStoredState))
                    .transpose()
            })).await
    }
}
