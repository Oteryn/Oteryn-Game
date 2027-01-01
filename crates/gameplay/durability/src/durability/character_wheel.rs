//! Durable Wheel of Destiny allocation (WHEEL-W1, migration 0070).
//!
//! `docs/architecture/reviews/OTERYN_GAME_WHEEL0_WHEEL_OF_DESTINY_DELIVERY_DECISION_2026-09-30.md`
//! §4 on the Wheel state candidate §3.2-§3.4: each Character's 36 slot points, pinned to the
//! Wheel ruleset revision they were validated under.
//!
//! [`DurabilityRoot::commit_character_wheel`] commits one full replacement of the slot vector as
//! one CharacterRevision with one `ALLOCATION` receipt, or writes nothing and returns a
//! [`WheelRefusal`]. It is fenced exactly like `commit_character_experience` (composition rule 2:
//! the session fence, then `character_root` FOR UPDATE, then the Wheel rows). The request carries
//! the expected `wheel_revision`, not the CharacterRevision: a stale one is `STALE_REVISION`, and
//! the binding excludes the CharacterRevision, so a `CharacterRevisionMismatch` reloads the cursor
//! and retries once in the revision slot. The receipt is keyed by (Character, occurrence) and
//! binds the request only: the same occurrence and binding replay the first outcome without
//! reacquiring session authority; another binding conflicts.
//!
//! [`DurabilityRoot::reset_character_wheel`] is the admission Wheel reset (WHEEL0-RST-1): when a
//! `RESET` revision lies after the stored revision up to the active one, one `RULESET_RESET`
//! receipt clears the allocation under the active revision. Its occurrence is derived from the
//! Character and both revisions, so a replay finds the stored revision active and writes
//! nothing. Runtime callers reach both writers only through a
//! [`RevisionSlot`](super::character_revision_sequencer::RevisionSlot) (CHAR-REV-SEQ-1).
//!
//! [`DurabilityRoot::read_character_wheel`] loads the allocation for the runtime actor, and
//! [`WheelStages::derive`] turns it into the stages a cast reads (WHEEL0-EL-1): from the cached
//! allocation and the eligibility read at that moment, never a cached stage.
//!
//! The Wheel ruleset is the embedded `rulesets/progression/wheel-of-destiny/wheel.json`
//! catalogue ([`WheelRuleset::from_catalogue`]); its revision and its 36 capacities must be the
//! ones migration 0070 (or a later W-R migration) registered, or the allocation fails closed.

use crate::durability::db::commit_semantic_read;
use std::collections::{BTreeMap, BTreeSet};

use super::character_authority::{ReconciledCharacterAuthority, assert_recovery_fence};
use super::character_progression::{
    CharacterProgressionError, CurrentCharacterGameplayFence, assert_gameplay_fence, numeric_u64,
    state_matches_root, uuid_text,
};
use super::character_revision_sequencer::CharacterRevisionSequencer;
use super::db::{
    begin_semantic_transaction, commit_semantic_transaction, lock_admission_relations,
};
use super::runtime_scope_assignment::NodeIncarnationProof;
use super::{DurabilityError, DurabilityRoot};
use crate::domain::{CharacterId, CharacterRevision};
use crate::foundation::RuntimeScopeRefV1;
use oteryn_gameplay_content::content::spell_wheel_profile::assignment_follows_source_order;
use sha2::{Digest, Sha256};
use sqlx::Row;

type Result<T> = std::result::Result<T, CharacterProgressionError>;
type Transaction<'a> = sqlx::Transaction<'a, sqlx::Postgres>;

const BINDING_VERSION: u8 = 1;

pub use oteryn_gameplay_progression::wheel::*;

// The indices are durable refusal bytes. Append new codes without renumbering old ones.
const VESSEL_REFUSALS: [WheelRefusal; 12] = [
    WheelRefusal::Exhausted,
    WheelRefusal::NotEligible(WheelIneligibility::NoVocation),
    WheelRefusal::NotEligible(WheelIneligibility::Level),
    WheelRefusal::NotEligible(WheelIneligibility::NotPromoted),
    WheelRefusal::NotEligible(WheelIneligibility::NotPremium),
    WheelRefusal::OverCapacity,
    WheelRefusal::OverPoints,
    WheelRefusal::NotAdjacent,
    WheelRefusal::RemovalNotAtTemple,
    WheelRefusal::RulesetNotCurrent,
    WheelRefusal::StaleRevision,
    WheelRefusal::NoChange,
];

#[path = "character_wheel/presentation.rs"]
mod presentation;
pub(super) use presentation::read_in_transaction as read_presentation_in_transaction;
pub use presentation::{WheelPointBudget, WheelPresentationRead};
#[path = "character_wheel/capacity.rs"]
mod capacity;
#[path = "character_wheel/gift.rs"]
mod gift;
pub(super) use capacity::read_capacity_bonus_in_transaction;

impl From<WheelInputError> for CharacterProgressionError {
    fn from(_: WheelInputError) -> Self {
        Self::InvalidInput
    }
}

/// A Wheel read made under the cast's already checked physical Character/Item transaction.
/// The private constructor prevents the admission cache from masquerading as a current read.
pub struct CurrentWheelCastRead {
    raw: super::character_equipment::RawCastDurableFacts,
    allocation: WheelAllocation,
    atelier: Option<oteryn_gameplay_progression::atelier::AtelierState>,
    ruleset_revision: String,
    promoted: bool,
}
impl CurrentWheelCastRead {
    pub fn atelier(&self) -> Option<&oteryn_gameplay_progression::atelier::AtelierState> {
        self.atelier.as_ref()
    }
    pub fn promoted(&self) -> bool {
        self.promoted
    }
    pub fn raw(&self) -> &super::character_equipment::RawCastDurableFacts {
        &self.raw
    }
    pub fn allocation(&self) -> &WheelAllocation {
        &self.allocation
    }
    pub fn ruleset_revision(&self) -> &str {
        &self.ruleset_revision
    }
    /// The same allocation beside `raw`, for a later command of the same session that the
    /// Channel answers from memory. `None` when `raw` names another owner or equipment.
    pub fn beside(&self, raw: &super::character_equipment::RawCastDurableFacts) -> Option<Self> {
        (raw.fence == self.raw.fence
            && raw.account == self.raw.account
            && raw.equipment == self.raw.equipment)
            .then(|| Self {
                raw: raw.clone(),
                allocation: self.allocation.clone(),
                atelier: self.atelier.clone(),
                ruleset_revision: self.ruleset_revision.clone(),
                promoted: self.promoted,
            })
    }
}

/// Reuses the actual equipment proof: its reader checks the physical transaction identity and
/// holds the Character root lock that every allocation/reset writer also takes. No independent
/// transaction, admission cache, write or guessed Wheel revision supplies cast authority.
pub async fn read_current_allocation_in_transaction(
    tx: &mut Transaction<'_>,
    authority: &super::character_equipment::EquipmentAuthority,
    ruleset: &WheelRuleset,
) -> std::result::Result<CurrentWheelCastRead, DurabilityError> {
    let raw = super::character_equipment::read_raw_cast_facts_in_transaction(tx, authority)
        .await
        .map_err(|_| DurabilityError::Unavailable)?;
    allocation_beside(tx, raw, ruleset).await
}

/// The allocation beside `raw`, which this transaction has read. It takes no lock of its own: the
/// caller holds the Character root lock, or reads both from one snapshot.
pub(super) async fn allocation_beside(
    tx: &mut Transaction<'_>,
    raw: super::character_equipment::RawCastDurableFacts,
    ruleset: &WheelRuleset,
) -> std::result::Result<CurrentWheelCastRead, DurabilityError> {
    let promoted =
        super::character_promotion::read_durable_promotion(tx, raw.fence.character_id).await?;
    let stored = read_wheel_state(tx, raw.fence.character_id, false).await?;
    let allocation = allocation_from_stored(tx, stored, ruleset).await?;
    // Atelier writers use the Character root lock too, so vessel/grade effects and allocation
    // are one current snapshot.
    let atelier = super::character_atelier::load_in_transaction(tx, raw.fence.character_id).await?;
    Ok(CurrentWheelCastRead {
        raw,
        allocation,
        atelier,
        ruleset_revision: ruleset.revision().to_owned(),
        promoted,
    })
}

/// Read a passive party conviction after the caller has proved the colocated current
/// actor/session and strong World membership in this transaction. The Character root
/// lock serializes the allocation/promotion/build snapshot with their existing writers.
pub async fn read_party_guiding_presence_in_transaction(
    tx: &mut Transaction<'_>,
    character: CharacterId,
    ruleset: &WheelRuleset,
) -> std::result::Result<bool, DurabilityError> {
    let root = sqlx::query("SELECT character_id FROM game_character_roots WHERE character_id=encode($1,'hex')::uuid FOR SHARE")
        .bind(character.as_bytes().as_slice()).fetch_optional(&mut **tx).await?;
    if root.is_none() {
        return Err(DurabilityError::InvalidStoredState);
    }
    let row = sqlx::query("SELECT b.vocation, p.level FROM game_character_build_state b JOIN game_character_progression_state p USING(character_id) WHERE b.character_id=encode($1,'hex')::uuid")
        .bind(character.as_bytes().as_slice()).fetch_optional(&mut **tx).await?;
    let Some(row) = row else {
        return Ok(false);
    };
    let vocation: String = row.try_get("vocation")?;
    let level = u32::try_from(row.try_get::<i64, _>("level")?)
        .map_err(|_| DurabilityError::InvalidStoredState)?;
    let promoted = super::character_promotion::read_durable_promotion(tx, character).await?;
    let stored = read_wheel_state(tx, character, false).await?;
    let allocation = allocation_from_stored(tx, stored, ruleset).await?;
    Ok(
        WheelStages::derive(ruleset, &allocation, &vocation, level, promoted)
            .conviction_count("guiding_presence")
            > 0,
    )
}

/// The idempotency identity of one allocation change (UUIDv7), issued once by the caller.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct WheelOccurrence([u8; 16]);

impl WheelOccurrence {
    pub fn from_bytes(bytes: [u8; 16]) -> Result<Self> {
        if bytes[6] >> 4 != 7 || bytes[8] & 0xc0 != 0x80 {
            return Err(CharacterProgressionError::InvalidInput);
        }
        Ok(Self(bytes))
    }

    #[must_use]
    pub const fn as_bytes(&self) -> &[u8; 16] {
        &self.0
    }
}

/// The ordered Gem Vessel slots (`atelier::vessels`); migration 2770 converted the former
/// four domain cells.
pub type WheelVessels = oteryn_gameplay_progression::atelier::vessels::GemVessels;

/// A receipt's vessel vector as recorded: four domain cells before migration 2770, the
/// ordered slots after it.
pub type RecordedWheelVessels = Vec<Option<[u8; 16]>>;

/// The vessel change a client asked for, bound exactly as sent (§4). The writer resolves it
/// against the stored slots only after the receipt lookup, so a retry of a committed
/// occurrence replays its receipt whatever has changed since.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WheelVesselIntent {
    /// Every slot, replaced atomically.
    Slots(WheelVessels),
    /// A capability 148 client's four legacy cells; bound like the pre-2770 four-cell vector.
    LegacyCells([Option<[u8; 16]>; 4]),
    /// Replace Vessel: one slot changes and the allocation is kept.
    Place { slot: u8, gem: Option<[u8; 16]> },
}

/// `WHEEL_INTENT set_allocation` (§7.1): a full replacement.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WheelChangeRequest {
    pub occurrence: WheelOccurrence,
    pub expected_wheel_revision: u64,
    /// Ignored for [`WheelVesselIntent::Place`], which keeps the stored allocation.
    pub slots: WheelSlots,
    /// None preserves the current vessels.
    pub vessels: Option<WheelVesselIntent>,
}

/// Runtime removal permission; permanent promotion is read under the writer's own fence.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WheelChangeFacts {
    /// Compatibility name: true when logout's combat lock does not hold the actor,
    /// including on a protection-zone tile. Oteryn owner decision (2026-11-05)
    /// diverges from Crystal player_wheel.cpp:2151's temple requirement.
    pub at_temple: bool,
}

/// The native Premium owner resolves permission in the allocation's physical transaction.
/// The pre-delivery exception must hold the shared activation latch lock until commit.
pub trait WheelPremiumGate: Sync {
    fn allocation_permitted(
        &self,
        tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
        account: [u8; 16],
    ) -> impl std::future::Future<Output = std::result::Result<bool, DurabilityError>> + Send;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WheelReceiptKind {
    Allocation,
    RulesetReset,
}

impl WheelReceiptKind {
    const fn as_str(self) -> &'static str {
        match self {
            Self::Allocation => "ALLOCATION",
            Self::RulesetReset => "RULESET_RESET",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommittedWheelChange {
    pub occurrence: [u8; 16],
    pub kind: WheelReceiptKind,
    pub character_id: CharacterId,
    pub original_character_revision: CharacterRevision,
    pub committed_character_revision: CharacterRevision,
    pub before_wheel_revision: u64,
    pub after_wheel_revision: u64,
    pub vessels_before: RecordedWheelVessels,
    pub vessels_after: RecordedWheelVessels,
    pub before: WheelSlots,
    pub after: WheelSlots,
    pub before_wheel_ruleset_revision: String,
    pub wheel_ruleset_revision: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WheelCommitOutcome {
    Committed(CommittedWheelChange),
    AlreadyCommitted(CommittedWheelChange),
    Refused(WheelRefusal),
    RecordedVesselRefusal {
        reason: WheelRefusal,
        reply: Option<Vec<u8>>,
    },
}

pub type EncodeVesselRefusal<'a> = dyn Fn(WheelPresentationRead) -> Option<Vec<u8>> + Sync + 'a;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WheelResetOutcome {
    Reset(Box<CommittedWheelChange>),
    /// Nothing to reset: no row, the active revision, or only value-only revisions after it.
    Current,
    /// The stored or active revision is not registered in that order (a newer stored revision,
    /// an unregistered active one or other capacities): nothing is written and the allocation
    /// fails closed.
    Unresolved,
}

pub use oteryn_gameplay_progression::wheel_read::{
    Currency, derive_currency, read_allocation, revision_range,
};

impl DurabilityRoot {
    /// Commit one full replacement of the Character's slot vector. Exact occurrence replay
    /// returns the retained receipt without reacquiring session authority; another binding of
    /// the occurrence conflicts. Replace Vessel also retains its refusal under the same
    /// occurrence lock, without advancing Wheel or Character state.
    /// Runtime callers reach it only through a
    /// [`RevisionSlot`](super::character_revision_sequencer::RevisionSlot) (CHAR-REV-SEQ-1).
    #[allow(clippy::too_many_arguments)]
    pub async fn commit_character_wheel<G: WheelPremiumGate>(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        node: &NodeIncarnationProof,
        fence: CurrentCharacterGameplayFence,
        request: WheelChangeRequest,
        ruleset: std::sync::Arc<WheelRuleset>,
        facts: WheelChangeFacts,
        gate: &G,
    ) -> Result<WheelCommitOutcome> {
        self.commit_character_wheel_with_admission(
            authority,
            node,
            fence,
            request,
            ruleset,
            facts,
            gate,
            &|| true,
            None,
        )
        .await
    }

    /// The Channel may refuse a fresh mutation after the locked immutable receipt
    /// lookup. This hook grants no authority and performs no asynchronous work.
    #[allow(clippy::too_many_arguments)]
    pub async fn commit_character_wheel_with_admission<G: WheelPremiumGate>(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        node: &NodeIncarnationProof,
        fence: CurrentCharacterGameplayFence,
        request: WheelChangeRequest,
        ruleset: std::sync::Arc<WheelRuleset>,
        facts: WheelChangeFacts,
        gate: &G,
        admit: &(impl Fn() -> bool + Sync),
        encode_refusal: Option<&EncodeVesselRefusal<'_>>,
    ) -> Result<WheelCommitOutcome> {
        let pilgrimage_points = oteryn_gameplay_quests::quest::monk_shrines::final_points()
            .ok_or(CharacterProgressionError::InvalidInput)?;
        if fence.character_lease_generation == 0
            || !matches!(fence.runtime_scope, RuntimeScopeRefV1::Channel { .. })
        {
            return Err(CharacterProgressionError::InvalidInput);
        }
        let binding = request_binding(fence.character_id, &request);
        let recovery = authority
            .record_for(self)
            .map_err(|_| CharacterProgressionError::AuthorityRejected)?;
        let node = node.clone();

        let mut context = (gate, admit, encode_refusal);
        self.issue_semantic_pass_in_turn()
            .await?
            .run_with_context(&mut context, move |holder, deadline, context| {
                let (gate, admit, encode_refusal) = *context;
                Box::pin(async move {
                    let mut tx = begin_semantic_transaction(holder, deadline).await?;
                    assert_recovery_fence(&mut tx, &recovery).await?;
                    lock_admission_relations(&mut tx).await?;
                    lock_occurrence(&mut tx, &request.occurrence.0).await?;

                    if let Some(row) =
                        load_receipt(&mut tx, fence.character_id, &request.occurrence.0).await?
                    {
                        let stored: Vec<u8> = row.try_get("request_binding")?;
                        if stored != binding {
                            return Ok(Err(CharacterProgressionError::ConflictingOccurrence));
                        }
                        let committed = decode_receipt(&row)?;
                        commit_semantic_transaction(tx, deadline).await?;
                        return Ok(Ok(WheelCommitOutcome::AlreadyCommitted(committed)));
                    }

                    if let Some(row) = sqlx::query(
                        "SELECT request_binding, refusal, board_reply
                           FROM game_character_vessel_refusal_receipts
                         WHERE character_id=encode($1,'hex')::uuid AND operation_id=encode($2,'hex')::uuid",
                    )
                    .bind(fence.character_id.as_bytes().as_slice())
                    .bind(request.occurrence.as_bytes().as_slice())
                    .fetch_optional(&mut *tx)
                    .await?
                    {
                        if row.try_get::<Vec<u8>, _>("request_binding")? != binding {
                            return Ok(Err(CharacterProgressionError::ConflictingOccurrence));
                        }
                        let bytes: Vec<u8> = row.try_get("refusal")?;
                        let [code] = bytes.as_slice() else {
                            return Err(DurabilityError::InvalidStoredState);
                        };
                        let refusal = *VESSEL_REFUSALS
                            .get(usize::from(*code))
                            .ok_or(DurabilityError::InvalidStoredState)?;
                        let outcome = if encode_refusal.is_some() {
                            WheelCommitOutcome::RecordedVesselRefusal {
                                reason: refusal,
                                reply: row.try_get("board_reply")?,
                            }
                        } else {
                            WheelCommitOutcome::Refused(refusal)
                        };
                        commit_semantic_read(tx, deadline).await?;
                        return Ok(Ok(outcome));
                    }

                    let replace_vessel = matches!(request.vessels, Some(WheelVesselIntent::Place { .. }));
                    let exhausted = !admit();
                    if exhausted && !replace_vessel {
                        return Ok(Ok(WheelCommitOutcome::Refused(WheelRefusal::Exhausted)));
                    }
                    // Match promotion's lock order: the Premium latch precedes the
                    // Character root, so activation cannot deadlock with a purchase that
                    // already holds the shared latch and is waiting for this Character.
                    let Some(account) = sqlx::query_scalar::<_, String>(
                        "SELECT account_id::text FROM game_character_roots \
                         WHERE character_id = encode($1,'hex')::uuid",
                    )
                    .bind(fence.character_id.as_bytes().as_slice())
                    .fetch_optional(&mut *tx)
                    .await?
                    else {
                        return Ok(Err(CharacterProgressionError::AuthorityRejected));
                    };
                    let premium_permitted = gate
                        .allocation_permitted(&mut tx, uuid_text(&account)?)
                        .await?;
                    let root = match assert_gameplay_fence(&mut tx, &fence, &node).await? {
                        Ok(root) => root,
                        Err(error) => return Ok(Err(error)),
                    };
                    // The Premium read cannot authorize a different Account if ownership
                    // changed before the current fence acquired the root lock.
                    let current_account: String = sqlx::query_scalar(
                        "SELECT account_id::text FROM game_character_roots \
                         WHERE character_id = encode($1,'hex')::uuid",
                    )
                    .bind(fence.character_id.as_bytes().as_slice())
                    .fetch_one(&mut *tx)
                    .await?;
                    if current_account != account {
                        return Ok(Err(CharacterProgressionError::AuthorityRejected));
                    }
                    let state = match lock_progression_state(&mut tx, fence.character_id).await? {
                        Some(state) => state,
                        None => {
                            return Ok(Err(CharacterProgressionError::MissingProgressionState));
                        }
                    };
                    if numeric_u64(&state, "character_revision")? != root.revision {
                        return Err(DurabilityError::InvalidStoredState);
                    }
                    if !state_matches_root(&state, &root) {
                        return Ok(Err(CharacterProgressionError::ProgressionContextMismatch));
                    }
                    let level = u32::try_from(state.try_get::<i64, _>("level")?)
                        .map_err(|_| DurabilityError::InvalidStoredState)?;
                    let refuse = async |mut tx: Transaction<'_>, refusal| -> std::result::Result<Result<WheelCommitOutcome>, DurabilityError> {
                        if replace_vessel {
                            let code = VESSEL_REFUSALS.iter().position(|stored| *stored == refusal)
                                .and_then(|index| u8::try_from(index).ok())
                                .ok_or(DurabilityError::InvalidStoredState)?;
                            let reply = if let Some(encode) = encode_refusal {
                                let board = read_presentation_in_transaction(
                                    &mut tx, fence.character_id, &ruleset, level, premium_permitted,
                                    pilgrimage_points,
                                ).await?;
                                Some(encode(board).ok_or(DurabilityError::InvalidStoredState)?)
                            } else {
                                None
                            };
                            sqlx::query(
                                "INSERT INTO game_character_vessel_refusal_receipts
                                   (character_id, operation_id, request_binding, refusal, board_reply)
                                 VALUES (encode($1,'hex')::uuid, encode($2,'hex')::uuid, $3, $4, $5)",
                            )
                            .bind(fence.character_id.as_bytes().as_slice())
                            .bind(request.occurrence.as_bytes().as_slice())
                            .bind(&binding)
                            .bind([code].as_slice())
                            .bind(reply.as_deref())
                            .execute(&mut *tx)
                            .await?;
                            commit_semantic_transaction(tx, deadline).await?;
                            if let Some(reply) = reply {
                                return Ok(Ok(WheelCommitOutcome::RecordedVesselRefusal {
                                    reason: refusal, reply: Some(reply),
                                }));
                            }
                        }
                        Ok(Ok(WheelCommitOutcome::Refused(refusal)))
                    };
                    if exhausted {
                        return refuse(tx, WheelRefusal::Exhausted).await;
                    }
                    let stored = lock_wheel_state(&mut tx, fence.character_id).await?;

                    let currency = match &stored {
                        Some(stored) => {
                            currency(&mut tx, &stored.wheel_ruleset_revision, &ruleset).await?
                        }
                        None => match currency(&mut tx, ruleset.revision(), &ruleset).await? {
                            Currency::Current => Currency::Current,
                            _ => Currency::Unresolved,
                        },
                    };
                    if currency != Currency::Current {
                        return refuse(tx, WheelRefusal::RulesetNotCurrent).await;
                    }
                    let (before_revision, before) =
                        stored.as_ref().map_or((0, WheelSlots::ZERO), |stored| {
                            (stored.wheel_revision, stored.slots)
                        });
                    if request.expected_wheel_revision != before_revision {
                        return refuse(tx, WheelRefusal::StaleRevision).await;
                    }
                    let vessels_before = read_vessels(&mut tx, fence.character_id).await?;
                    let atelier =
                        super::character_atelier::load_in_transaction(&mut tx, fence.character_id)
                            .await?;
                    let slots = match request.vessels {
                        Some(WheelVesselIntent::Place { .. }) => before,
                        _ => request.slots,
                    };
                    let requested = match request.vessels {
                        None => None,
                        Some(WheelVesselIntent::Slots(vessels)) => Some(vessels),
                        Some(WheelVesselIntent::Place { slot, gem }) => {
                            match oteryn_gameplay_progression::atelier::vessels::place(
                                &vessels_before,
                                usize::from(slot),
                                gem,
                            ) {
                                Some(vessels) => Some(vessels),
                                None => return refuse(tx, WheelRefusal::RulesetNotCurrent).await,
                            }
                        }
                        // A vector that cannot be placed into the ordered slots is a rule
                        // refusal, like an invalid slot vector, and writes nothing.
                        Some(WheelVesselIntent::LegacyCells(cells)) => {
                            match oteryn_gameplay_progression::atelier::vessels::from_legacy_cells(
                                &vessels_before,
                                &cells,
                                |id| {
                                    atelier
                                        .as_ref()?
                                        .gems
                                        .get(&u128::from_be_bytes(id))
                                        .map(|gem| gem.quality)
                                },
                            ) {
                                Some(vessels) => Some(vessels),
                                None => return refuse(tx, WheelRefusal::RulesetNotCurrent).await,
                            }
                        }
                    };
                    let vessels_after = requested.unwrap_or(vessels_before);
                    if slots == before && vessels_after == vessels_before {
                        return refuse(tx, WheelRefusal::NoChange).await;
                    }
                    let vocation = read_vocation(&mut tx, fence.character_id).await?;
                    let promoted = super::character_promotion::read_durable_promotion(
                        &mut tx,
                        fence.character_id,
                    )
                    .await?;
                    if let Err(reason) =
                        eligibility(&ruleset, &vocation, level, promoted, premium_permitted)
                    {
                        return refuse(tx, WheelRefusal::NotEligible(reason)).await;
                    }
                    if let Some(vessels) = requested
                        && !valid_vessels(
                            &vessels_before,
                            &vessels,
                            atelier.as_ref(),
                            &ruleset,
                            (&slots, &vocation, level, promoted),
                        )
                    {
                        return refuse(tx, WheelRefusal::RulesetNotCurrent).await;
                    }
                    let budget = presentation::read_budget(
                        &mut tx,
                        fence.character_id,
                        level,
                        atelier.as_ref(),
                        ruleset.revision(),
                        pilgrimage_points,
                    )
                    .await?;
                    // Grade IV points increase spendable points without unlocking new rings.
                    let available = budget.available;
                    let unlock_points = budget.unlock_points;
                    if let Err(refusal) = ruleset.validate_with_unlock_points(
                        &before,
                        &slots,
                        available,
                        unlock_points,
                        facts.at_temple,
                    ) {
                        return refuse(tx, refusal).await;
                    }
                    // Mixed saves must also be reachable through the ordered refunds and
                    // spends. The live validator above owns ring thresholds and removal.
                    let mut changes = slots.points().iter().zip(before.points());
                    if changes.clone().any(|(after, before)| after > before)
                        && changes.any(|(after, before)| after < before)
                        && !assignment_follows_source_order(
                            before.points(),
                            slots.points(),
                            available,
                            |i| {
                                let slot = &ruleset.slots()[i];
                                (slot.capacity, slot.unlock_from.as_slice())
                            },
                        )
                    {
                        return refuse(tx, WheelRefusal::NotAdjacent).await;
                    }
                    // An allocation keeps its pinned revision; a first row takes the active one.
                    let pinned = stored.as_ref().map_or_else(
                        || ruleset.revision().to_owned(),
                        |stored| stored.wheel_ruleset_revision.clone(),
                    );
                    let change = PlannedChange {
                        occurrence: request.occurrence.0,
                        kind: WheelReceiptKind::Allocation,
                        binding: binding.clone(),
                        original: root.revision,
                        before_wheel_revision: before_revision,
                        before,
                        after: slots,
                        before_ruleset: pinned.clone(),
                        after_ruleset: pinned,
                        first: stored.is_none(),
                        vessels: requested,
                    };
                    let committed = write_change(&mut tx, fence.character_id, &change).await?;
                    commit_semantic_transaction(tx, deadline).await?;
                    Ok(Ok(WheelCommitOutcome::Committed(committed)))
                })
            })
            .await?
    }

    /// The admission Wheel reset (WHEEL0-RST-1): after the admission's own session fence and
    /// `character_root` FOR UPDATE, clear an allocation whose revision has a `RESET` revision
    /// after it up to the active one, with one `RULESET_RESET` receipt. Free; no eligibility,
    /// points or combat-lock rule applies. Runtime callers reach it only through a
    /// [`RevisionSlot`](super::character_revision_sequencer::RevisionSlot).
    pub async fn reset_character_wheel(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        node: &NodeIncarnationProof,
        fence: CurrentCharacterGameplayFence,
        ruleset: std::sync::Arc<WheelRuleset>,
    ) -> Result<WheelResetOutcome> {
        if fence.character_lease_generation == 0
            || !matches!(fence.runtime_scope, RuntimeScopeRefV1::Channel { .. })
        {
            return Err(CharacterProgressionError::InvalidInput);
        }
        let recovery = authority
            .record_for(self)
            .map_err(|_| CharacterProgressionError::AuthorityRejected)?;
        let node = node.clone();

        self.issue_semantic_pass_in_turn()
            .await?
            .run(move |holder, deadline| {
                Box::pin(async move {
                    let mut tx = begin_semantic_transaction(holder, deadline).await?;
                    assert_recovery_fence(&mut tx, &recovery).await?;
                    lock_admission_relations(&mut tx).await?;
                    let root = match assert_gameplay_fence(&mut tx, &fence, &node).await? {
                        Ok(root) => root,
                        Err(error) => return Ok(Err(error)),
                    };
                    // No allocation means there is nothing to reset, including for a
                    // bootstrap Character whose optional progression row does not exist yet.
                    // The gameplay fence above still locks and validates the Character root.
                    let Some(stored) = lock_wheel_state(&mut tx, fence.character_id).await? else {
                        commit_semantic_transaction(tx, deadline).await?;
                        return Ok(Ok(WheelResetOutcome::Current));
                    };
                    let state = match lock_progression_state(&mut tx, fence.character_id).await? {
                        Some(state) => state,
                        None => {
                            return Ok(Err(CharacterProgressionError::MissingProgressionState));
                        }
                    };
                    if numeric_u64(&state, "character_revision")? != root.revision {
                        return Err(DurabilityError::InvalidStoredState);
                    }
                    if !state_matches_root(&state, &root) {
                        return Ok(Err(CharacterProgressionError::ProgressionContextMismatch));
                    }
                    let outcome =
                        match currency(&mut tx, &stored.wheel_ruleset_revision, &ruleset).await? {
                            Currency::Current => WheelResetOutcome::Current,
                            Currency::Unresolved => WheelResetOutcome::Unresolved,
                            Currency::NeedsReset => {
                                let occurrence = reset_occurrence(
                                    fence.character_id,
                                    &stored.wheel_ruleset_revision,
                                    ruleset.revision(),
                                );
                                let change = PlannedChange {
                                    occurrence,
                                    kind: WheelReceiptKind::RulesetReset,
                                    vessels: None,
                                    binding: reset_binding(
                                        fence.character_id,
                                        &stored.wheel_ruleset_revision,
                                        ruleset.revision(),
                                    ),
                                    original: root.revision,
                                    before_wheel_revision: stored.wheel_revision,
                                    before: stored.slots,
                                    after: WheelSlots::ZERO,
                                    before_ruleset: stored.wheel_ruleset_revision.clone(),
                                    after_ruleset: ruleset.revision().to_owned(),
                                    first: false,
                                };
                                WheelResetOutcome::Reset(Box::new(
                                    write_change(&mut tx, fence.character_id, &change).await?,
                                ))
                            }
                        };
                    commit_semantic_transaction(tx, deadline).await?;
                    Ok(Ok(outcome))
                })
            })
            .await?
    }

    /// Read a retained change after a lost response. This proves only what committed for the
    /// occurrence and never reacquires gameplay authority.
    pub async fn reconcile_character_wheel(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        character_id: CharacterId,
        occurrence: WheelOccurrence,
    ) -> Result<Option<CommittedWheelChange>> {
        let recovery = authority
            .record_for(self)
            .map_err(|_| CharacterProgressionError::AuthorityRejected)?;
        self.issue_semantic_pass_in_turn()
            .await?
            .run(move |holder, deadline| {
                Box::pin(async move {
                    let mut tx = begin_semantic_transaction(holder, deadline).await?;
                    assert_recovery_fence(&mut tx, &recovery).await?;
                    let record = load_receipt(&mut tx, character_id, &occurrence.0)
                        .await?
                        .as_ref()
                        .map(decode_receipt)
                        .transpose()?;
                    commit_semantic_read(tx, deadline).await?;
                    Ok(Ok(record))
                })
            })
            .await?
    }

    /// The allocation a new runtime actor caches (§4 "Load"). No row reads every slot 0 under
    /// the active revision. A slot above its capacity under the stored revision, a total that is
    /// not the sum of the slots, or an unknown stored revision fails the load closed with
    /// `Unavailable(InvalidStoredState)`.
    /// Read both live projections under one root lock. This also waits for a
    /// writer whose commit acknowledgement was lost to settle before reloading.
    pub async fn read_character_gem_build(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        character: CharacterId,
        ruleset: std::sync::Arc<WheelRuleset>,
    ) -> Result<(
        WheelAllocation,
        Option<oteryn_gameplay_progression::atelier::AtelierState>,
    )> {
        let recovery = authority
            .record_for(self)
            .map_err(|_| CharacterProgressionError::AuthorityRejected)?;
        self.issue_semantic_pass_in_turn()
            .await?
            .run(move |holder, deadline| {
                Box::pin(async move {
                    let mut tx = begin_semantic_transaction(holder, deadline).await?;
                    assert_recovery_fence(&mut tx, &recovery).await?;
                    sqlx::query(
                        "SELECT character_id FROM game_character_roots
                         WHERE character_id=encode($1,'hex')::uuid FOR SHARE",
                    )
                    .bind(character.as_bytes().as_slice())
                    .fetch_one(&mut *tx)
                    .await?;
                    let stored = read_wheel_state(&mut tx, character, false).await?;
                    let allocation = allocation_from_stored(&mut tx, stored, &ruleset).await?;
                    let atelier =
                        super::character_atelier::load_in_transaction(&mut tx, character).await?;
                    commit_semantic_read(tx, deadline).await?;
                    Ok(Ok((allocation, atelier)))
                })
            })
            .await?
    }

    pub async fn read_character_wheel(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        character_id: CharacterId,
        ruleset: std::sync::Arc<WheelRuleset>,
    ) -> Result<WheelAllocation> {
        let recovery = authority
            .record_for(self)
            .map_err(|_| CharacterProgressionError::AuthorityRejected)?;
        self.issue_semantic_pass_in_turn()
            .await?
            .run(move |holder, deadline| {
                Box::pin(async move {
                    let mut tx = begin_semantic_transaction(holder, deadline).await?;
                    assert_recovery_fence(&mut tx, &recovery).await?;
                    let stored = read_wheel_state(&mut tx, character_id, false).await?;
                    let allocation = allocation_from_stored(&mut tx, stored, &ruleset).await?;
                    commit_semantic_read(tx, deadline).await?;
                    Ok(Ok(allocation))
                })
            })
            .await?
    }
}

/// The admission step of fresh admission and resume (§4 "Wheel reset" and "Load"): the Wheel
/// reset in the Character's revision slot, then the load. An error when the load failed: Wheel
/// actions of the session then fail closed, and login does not. A reset that did not commit
/// defers the load, so no allocation is published as current before a successful reset.
pub async fn admit_character_wheel(
    sequencer: &CharacterRevisionSequencer,
    root: &DurabilityRoot,
    authority: &ReconciledCharacterAuthority<'_, '_>,
    node: &NodeIncarnationProof,
    fence: CurrentCharacterGameplayFence,
    ruleset: &std::sync::Arc<WheelRuleset>,
) -> Result<WheelAllocation> {
    let mut slot = sequencer.acquire(fence.character_id).await;
    let reset = slot
        .reset_wheel(root, authority, node, fence, std::sync::Arc::clone(ruleset))
        .await;
    drop(slot);
    if let Err(error) = reset {
        oteryn_error_codes::emit(
            "oteryn-game-server",
            &oteryn_error_codes::Line::new(
                oteryn_error_codes::Level::Warn,
                "durability",
                "wheel_reset_refused",
            )
            .field(
                "reason",
                oteryn_error_codes::FieldValue::Owned(error.to_string()),
            ),
        );
        return Err(error);
    }
    root.read_character_wheel(
        authority,
        fence.character_id,
        std::sync::Arc::clone(ruleset),
    )
    .await
}

/// One stored Wheel state row with its slots.
struct StoredWheel {
    wheel_ruleset_revision: String,
    wheel_revision: u64,
    slots: WheelSlots,
}

/// One change to write: the receipt and the row successor.
struct PlannedChange {
    occurrence: [u8; 16],
    kind: WheelReceiptKind,
    binding: Vec<u8>,
    original: u64,
    before_wheel_revision: u64,
    before: WheelSlots,
    after: WheelSlots,
    before_ruleset: String,
    after_ruleset: String,
    first: bool,
    vessels: Option<WheelVessels>,
}

async fn lock_occurrence(
    tx: &mut Transaction<'_>,
    occurrence: &[u8; 16],
) -> std::result::Result<(), DurabilityError> {
    sqlx::query(
        "SELECT pg_advisory_xact_lock(hashtextextended(\
         'oteryn:character-wheel:' || encode($1, 'hex'), 0))",
    )
    .bind(occurrence.as_slice())
    .execute(&mut **tx)
    .await?;
    Ok(())
}

async fn lock_progression_state(
    tx: &mut Transaction<'_>,
    character_id: CharacterId,
) -> std::result::Result<Option<sqlx::postgres::PgRow>, DurabilityError> {
    Ok(sqlx::query(
        "SELECT character_revision::text, level, profile_revision, ruleset_revision, \
                content_revision \
           FROM game_character_progression_state \
          WHERE character_id = encode($1,'hex')::uuid FOR UPDATE",
    )
    .bind(character_id.as_bytes().as_slice())
    .fetch_optional(&mut **tx)
    .await?)
}

async fn lock_wheel_state(
    tx: &mut Transaction<'_>,
    character_id: CharacterId,
) -> std::result::Result<Option<StoredWheel>, DurabilityError> {
    read_wheel_state(tx, character_id, true).await
}

async fn read_wheel_state(
    tx: &mut Transaction<'_>,
    character_id: CharacterId,
    for_update: bool,
) -> std::result::Result<Option<StoredWheel>, DurabilityError> {
    let query = if for_update {
        "SELECT wheel_ruleset_revision, wheel_revision::text, allocated_total \
           FROM game_character_wheel_state \
          WHERE character_id = encode($1,'hex')::uuid FOR UPDATE"
    } else {
        "SELECT wheel_ruleset_revision, wheel_revision::text, allocated_total \
           FROM game_character_wheel_state \
          WHERE character_id = encode($1,'hex')::uuid"
    };
    let Some(row) = sqlx::query(query)
        .bind(character_id.as_bytes().as_slice())
        .fetch_optional(&mut **tx)
        .await?
    else {
        return Ok(None);
    };
    let rows = sqlx::query(
        "SELECT slot, points FROM game_character_wheel_slots \
          WHERE character_id = encode($1,'hex')::uuid",
    )
    .bind(character_id.as_bytes().as_slice())
    .fetch_all(&mut **tx)
    .await?;
    let mut points = [0_u16; WHEEL_SLOTS];
    for slot in rows {
        let index = usize::try_from(slot.try_get::<i16, _>("slot")?)
            .ok()
            .and_then(|slot| slot.checked_sub(1))
            .filter(|index| *index < WHEEL_SLOTS)
            .ok_or(DurabilityError::InvalidStoredState)?;
        points[index] = u16::try_from(slot.try_get::<i16, _>("points")?)
            .map_err(|_| DurabilityError::InvalidStoredState)?;
    }
    let slots = WheelSlots::new(points).map_err(|_| DurabilityError::InvalidStoredState)?;
    let total = u32::try_from(row.try_get::<i32, _>("allocated_total")?)
        .map_err(|_| DurabilityError::InvalidStoredState)?;
    if total != slots.total() {
        return Err(DurabilityError::InvalidStoredState);
    }
    Ok(Some(StoredWheel {
        wheel_ruleset_revision: row.try_get("wheel_ruleset_revision")?,
        wheel_revision: numeric_u64(&row, "wheel_revision")?,
        slots,
    }))
}

async fn allocation_from_stored(
    tx: &mut Transaction<'_>,
    stored: Option<StoredWheel>,
    ruleset: &WheelRuleset,
) -> std::result::Result<WheelAllocation, DurabilityError> {
    let stored = match stored {
        None => None,
        Some(stored) => {
            let capacities = stored_capacities(tx, &stored.wheel_ruleset_revision).await?;
            Some((
                stored.wheel_ruleset_revision,
                stored.wheel_revision,
                stored.slots,
                capacities,
            ))
        }
    };
    let mut allocation =
        read_allocation(stored, false).map_err(|_| DurabilityError::InvalidStoredState)?;
    allocation.current = currency(
        tx,
        allocation
            .wheel_ruleset_revision
            .as_deref()
            .unwrap_or(ruleset.revision()),
        ruleset,
    )
    .await?
        == Currency::Current;
    Ok(allocation)
}

/// The Character's vocation key; `none` without a build row.
async fn read_vocation(
    tx: &mut Transaction<'_>,
    character_id: CharacterId,
) -> std::result::Result<String, DurabilityError> {
    Ok(sqlx::query_scalar(
        "SELECT vocation FROM game_character_build_state \
          WHERE character_id = encode($1,'hex')::uuid",
    )
    .bind(character_id.as_bytes().as_slice())
    .fetch_optional(&mut **tx)
    .await?
    .unwrap_or_else(|| "none".to_owned()))
}

async fn stored_capacities(
    tx: &mut Transaction<'_>,
    revision: &str,
) -> std::result::Result<[u16; WHEEL_SLOTS], DurabilityError> {
    let rows = sqlx::query(
        "SELECT slot, capacity FROM game_wheel_ruleset_slot_capacities \
          WHERE wheel_ruleset_revision = $1",
    )
    .bind(revision)
    .fetch_all(&mut **tx)
    .await?;
    let mut capacities = [0_u16; WHEEL_SLOTS];
    let mut seen = BTreeSet::new();
    for row in rows {
        let slot = usize::try_from(row.try_get::<i16, _>("slot")?)
            .ok()
            .filter(|slot| (1..=WHEEL_SLOTS).contains(slot))
            .ok_or(DurabilityError::InvalidStoredState)?;
        capacities[slot - 1] = u16::try_from(row.try_get::<i16, _>("capacity")?)
            .map_err(|_| DurabilityError::InvalidStoredState)?;
        seen.insert(slot);
    }
    if seen.len() != WHEEL_SLOTS {
        return Err(DurabilityError::InvalidStoredState);
    }
    Ok(capacities)
}

/// The stored revision `stored` against the active `ruleset` (§4 WHEEL0-RST-1, §5.1). The active
/// revision must be registered with the ruleset's own capacities, and no later than nothing.
async fn currency(
    tx: &mut Transaction<'_>,
    stored: &str,
    ruleset: &WheelRuleset,
) -> std::result::Result<Currency, DurabilityError> {
    let rows = sqlx::query(
        "SELECT wheel_ruleset_revision, ordinal, kind FROM game_wheel_ruleset_revisions",
    )
    .fetch_all(&mut **tx)
    .await?;
    let mut order = BTreeMap::new();
    for row in rows {
        order.insert(
            row.try_get::<String, _>("wheel_ruleset_revision")?,
            (
                row.try_get::<i32, _>("ordinal")?,
                row.try_get::<String, _>("kind")?,
            ),
        );
    }
    let Some((stored_ordinal, active_ordinal)) = revision_range(&order, stored, ruleset.revision())
    else {
        return Ok(Currency::Unresolved);
    };
    let capacities = stored_capacities(tx, ruleset.revision()).await?;
    Ok(derive_currency(
        &order,
        stored_ordinal,
        active_ordinal,
        capacities == ruleset.capacities(),
    ))
}

/// Write one planned change: the root and typed-state successor, the receipt, the state row and
/// the changed slot rows, in that order.
async fn write_change(
    tx: &mut Transaction<'_>,
    character_id: CharacterId,
    change: &PlannedChange,
) -> std::result::Result<CommittedWheelChange, DurabilityError> {
    let vessels_before = read_vessels(tx, character_id).await?;
    let vessels_after = change.vessels.unwrap_or(vessels_before);
    let character = character_id.as_bytes().as_slice();
    let committed_revision = change
        .original
        .checked_add(1)
        .ok_or(DurabilityError::InvalidStoredState)?;
    let after_wheel_revision = change
        .before_wheel_revision
        .checked_add(1)
        .ok_or(DurabilityError::InvalidStoredState)?;
    let root_update = sqlx::query(
        "UPDATE game_character_roots SET character_revision = $2::text::numeric(20,0) \
          WHERE character_id = encode($1,'hex')::uuid \
            AND character_revision = $3::text::numeric(20,0)",
    )
    .bind(character)
    .bind(committed_revision.to_string())
    .bind(change.original.to_string())
    .execute(&mut **tx)
    .await?;
    let state_update = sqlx::query(
        "UPDATE game_character_progression_state \
            SET character_revision = $2::text::numeric(20,0) \
          WHERE character_id = encode($1,'hex')::uuid \
            AND character_revision = $3::text::numeric(20,0)",
    )
    .bind(character)
    .bind(committed_revision.to_string())
    .bind(change.original.to_string())
    .execute(&mut **tx)
    .await?;
    if root_update.rows_affected() != 1 || state_update.rows_affected() != 1 {
        return Err(DurabilityError::InvalidStoredState);
    }
    let receipt = sqlx::query(
        "INSERT INTO game_character_wheel_receipts(\
           character_id, wheel_occurrence_id, kind, request_binding, before_wheel_revision, \
           after_wheel_revision, slots_before, slots_after, before_wheel_ruleset_revision, \
           wheel_ruleset_revision, original_character_revision, committed_character_revision, \
           level_before, level_after, experience_before, experience_after, profile_revision, \
           ruleset_revision, content_revision, simulation_revision, evidence_revision, \
           declaration_revision, policy_revision, reward_revision, committed_at, gem_vessels_before, gem_vessels_after) \
         SELECT s.character_id, encode($2,'hex')::uuid, $3, $4, $5::text::numeric(20,0), \
           $6::text::numeric(20,0), $7, $8, $9, $10, $11::text::numeric(20,0), \
           $12::text::numeric(20,0), s.level, s.level, s.total_experience, \
           s.total_experience, s.profile_revision, s.ruleset_revision, s.content_revision, \
           s.simulation_revision, s.evidence_revision, s.declaration_revision, \
           s.policy_revision, s.reward_revision, \
           floor(extract(epoch FROM statement_timestamp())*1000)::bigint, $13, $14 \
           FROM game_character_progression_state s \
          WHERE s.character_id = encode($1,'hex')::uuid",
    )
    .bind(character)
    .bind(change.occurrence.as_slice())
    .bind(change.kind.as_str())
    .bind(&change.binding)
    .bind(change.before_wheel_revision.to_string())
    .bind(after_wheel_revision.to_string())
    .bind(slot_columns(&change.before))
    .bind(slot_columns(&change.after))
    .bind(&change.before_ruleset)
    .bind(&change.after_ruleset)
    .bind(change.original.to_string())
    .bind(committed_revision.to_string())
    .bind(serde_json::to_value(vessels_before).map_err(|_|DurabilityError::InvalidStoredState)?)
    .bind(serde_json::to_value(vessels_after).map_err(|_|DurabilityError::InvalidStoredState)?)
    .execute(&mut **tx)
    .await?;
    if receipt.rows_affected() != 1 {
        return Err(DurabilityError::InvalidStoredState);
    }
    sqlx::query("INSERT INTO game_character_wheel_vessels(character_id,vessels,last_wheel_occurrence_id) VALUES(encode($1,'hex')::uuid,$2,encode($3,'hex')::uuid) ON CONFLICT(character_id) DO UPDATE SET vessels=excluded.vessels,last_wheel_occurrence_id=excluded.last_wheel_occurrence_id")
        .bind(character).bind(serde_json::to_value(vessels_after).map_err(|_|DurabilityError::InvalidStoredState)?).bind(change.occurrence.as_slice()).execute(&mut **tx).await?;
    let total =
        i32::try_from(change.after.total()).map_err(|_| DurabilityError::InvalidStoredState)?;
    let row = if change.first {
        sqlx::query(
            "INSERT INTO game_character_wheel_state(character_id, wheel_ruleset_revision, \
               wheel_revision, allocated_total, committed_character_revision, \
               last_wheel_occurrence_id) \
             VALUES (encode($1,'hex')::uuid, $2, $3::text::numeric(20,0), $4, \
               $5::text::numeric(20,0), encode($6,'hex')::uuid)",
        )
    } else {
        sqlx::query(
            "UPDATE game_character_wheel_state SET wheel_ruleset_revision = $2, \
               wheel_revision = $3::text::numeric(20,0), allocated_total = $4, \
               committed_character_revision = $5::text::numeric(20,0), \
               last_wheel_occurrence_id = encode($6,'hex')::uuid \
             WHERE character_id = encode($1,'hex')::uuid",
        )
    }
    .bind(character)
    .bind(&change.after_ruleset)
    .bind(after_wheel_revision.to_string())
    .bind(total)
    .bind(committed_revision.to_string())
    .bind(change.occurrence.as_slice())
    .execute(&mut **tx)
    .await?;
    if row.rows_affected() != 1 {
        return Err(DurabilityError::InvalidStoredState);
    }
    // Only the slots that change: a slot at 0 has no row.
    let (mut kept_slots, mut kept_points) = (Vec::new(), Vec::new());
    for (index, points) in change.after.points().iter().enumerate() {
        if *points > 0 {
            kept_slots.push(i16::try_from(index + 1).unwrap_or(i16::MAX));
            kept_points.push(i16::try_from(*points).unwrap_or(i16::MAX));
        }
    }
    sqlx::query(
        "DELETE FROM game_character_wheel_slots \
          WHERE character_id = encode($1,'hex')::uuid AND NOT (slot = ANY($2))",
    )
    .bind(character)
    .bind(&kept_slots)
    .execute(&mut **tx)
    .await?;
    sqlx::query(
        "INSERT INTO game_character_wheel_slots(character_id, slot, points) \
         SELECT encode($1,'hex')::uuid, s.slot, s.points \
           FROM unnest($2::smallint[], $3::smallint[]) AS s(slot, points) \
         ON CONFLICT (character_id, slot) DO UPDATE SET points = EXCLUDED.points \
          WHERE game_character_wheel_slots.points <> EXCLUDED.points",
    )
    .bind(character)
    .bind(&kept_slots)
    .bind(&kept_points)
    .execute(&mut **tx)
    .await?;

    let revision =
        |value| CharacterRevision::new(value).map_err(|_| DurabilityError::InvalidStoredState);
    Ok(CommittedWheelChange {
        occurrence: change.occurrence,
        vessels_before: vessels_before.to_vec(),
        vessels_after: vessels_after.to_vec(),
        kind: change.kind,
        character_id,
        original_character_revision: revision(change.original)?,
        committed_character_revision: revision(committed_revision)?,
        before_wheel_revision: change.before_wheel_revision,
        after_wheel_revision,
        before: change.before,
        after: change.after,
        before_wheel_ruleset_revision: change.before_ruleset.clone(),
        wheel_ruleset_revision: change.after_ruleset.clone(),
    })
}

fn bound(semantic: &[u8]) -> Vec<u8> {
    let digest: [u8; 32] = Sha256::digest(semantic).into();
    let mut binding = Vec::with_capacity(33);
    binding.push(BINDING_VERSION);
    binding.extend_from_slice(&digest);
    binding
}

/// The request-only binding of a change (§4): occurrence, Character, expected Wheel revision and
/// slot vector. The CharacterRevision and every retry-local authority are excluded.
fn request_binding(character: CharacterId, request: &WheelChangeRequest) -> Vec<u8> {
    let mut semantic = vec![BINDING_VERSION, b'A'];
    semantic.extend_from_slice(&request.occurrence.0);
    semantic.extend_from_slice(character.as_bytes());
    semantic.extend_from_slice(&request.expected_wheel_revision.to_be_bytes());
    for points in *request.slots.points() {
        semantic.extend_from_slice(&points.to_be_bytes());
    }
    // Legacy cells keep the pre-2770 encoding of the four-cell vector, so a committed
    // occurrence from before the upgrade still replays.
    let (tag, vessels): (&[u8], &[Option<[u8; 16]>]) = match &request.vessels {
        None => return bound(&semantic),
        Some(WheelVesselIntent::LegacyCells(cells)) => (b"vessels".as_slice(), cells.as_slice()),
        Some(WheelVesselIntent::Slots(slots)) => (b"gem_vessels".as_slice(), slots.as_slice()),
        Some(WheelVesselIntent::Place { slot, gem }) => {
            return bound(&place_semantic(character, request, *slot, *gem));
        }
    };
    semantic.extend_from_slice(tag);
    for vessel in vessels {
        semantic.push(u8::from(vessel.is_some()));
        if let Some(id) = vessel {
            semantic.extend_from_slice(id);
        }
    }
    bound(&semantic)
}

/// Replace Vessel binds the slot and gem it names, never the allocation it keeps.
fn place_semantic(
    character: CharacterId,
    request: &WheelChangeRequest,
    slot: u8,
    gem: Option<[u8; 16]>,
) -> Vec<u8> {
    let mut semantic = vec![BINDING_VERSION, b'P'];
    semantic.extend_from_slice(&request.occurrence.0);
    semantic.extend_from_slice(character.as_bytes());
    semantic.extend_from_slice(&request.expected_wheel_revision.to_be_bytes());
    semantic.push(slot);
    semantic.push(u8::from(gem.is_some()));
    if let Some(id) = gem {
        semantic.extend_from_slice(&id);
    }
    semantic
}

fn reset_semantic(character: CharacterId, source: &str, destination: &str) -> Vec<u8> {
    let mut semantic = vec![BINDING_VERSION, b'R'];
    semantic.extend_from_slice(character.as_bytes());
    semantic.extend_from_slice(source.as_bytes());
    semantic.push(0);
    semantic.extend_from_slice(destination.as_bytes());
    semantic
}

fn reset_binding(character: CharacterId, source: &str, destination: &str) -> Vec<u8> {
    bound(&reset_semantic(character, source, destination))
}

/// The occurrence of a reset, derived from (Character, source, destination) (§13 item 3): a
/// version 8 UUID of the binding's digest.
fn reset_occurrence(character: CharacterId, source: &str, destination: &str) -> [u8; 16] {
    let mut semantic = b"oteryn:wheel-reset:".to_vec();
    semantic.extend_from_slice(&reset_semantic(character, source, destination));
    let digest: [u8; 32] = Sha256::digest(&semantic).into();
    let mut occurrence = [0_u8; 16];
    occurrence.copy_from_slice(&digest[..16]);
    occurrence[6] = (occurrence[6] & 0x0f) | 0x80;
    occurrence[8] = (occurrence[8] & 0x3f) | 0x80;
    occurrence
}

async fn load_receipt(
    tx: &mut Transaction<'_>,
    character_id: CharacterId,
    occurrence: &[u8; 16],
) -> std::result::Result<Option<sqlx::postgres::PgRow>, DurabilityError> {
    Ok(sqlx::query(
        "SELECT wheel_occurrence_id::text, kind, request_binding, character_id::text, \
                original_character_revision::text, committed_character_revision::text, \
                before_wheel_revision::text, after_wheel_revision::text, slots_before, \
                slots_after, coalesce(gem_vessels_before, vessels_before) AS vessels_before, \
                coalesce(gem_vessels_after, vessels_after) AS vessels_after, \
                before_wheel_ruleset_revision, wheel_ruleset_revision \
           FROM game_character_wheel_receipts \
          WHERE character_id = encode($1,'hex')::uuid \
            AND wheel_occurrence_id = encode($2,'hex')::uuid",
    )
    .bind(character_id.as_bytes().as_slice())
    .bind(occurrence.as_slice())
    .fetch_optional(&mut **tx)
    .await?)
}

fn decode_receipt(
    row: &sqlx::postgres::PgRow,
) -> std::result::Result<CommittedWheelChange, DurabilityError> {
    let invalid = |_| DurabilityError::InvalidStoredState;
    let kind = match row.try_get::<String, _>("kind")?.as_str() {
        "ALLOCATION" => WheelReceiptKind::Allocation,
        "RULESET_RESET" => WheelReceiptKind::RulesetReset,
        _ => return Err(DurabilityError::InvalidStoredState),
    };
    Ok(CommittedWheelChange {
        occurrence: uuid_text(row.try_get("wheel_occurrence_id")?)?,
        vessels_before: serde_json::from_value(row.try_get("vessels_before")?)
            .map_err(|_| DurabilityError::InvalidStoredState)?,
        vessels_after: serde_json::from_value(row.try_get("vessels_after")?)
            .map_err(|_| DurabilityError::InvalidStoredState)?,
        kind,
        character_id: CharacterId::from_bytes(uuid_text(row.try_get("character_id")?)?)
            .map_err(invalid)?,
        original_character_revision: CharacterRevision::new(numeric_u64(
            row,
            "original_character_revision",
        )?)
        .map_err(invalid)?,
        committed_character_revision: CharacterRevision::new(numeric_u64(
            row,
            "committed_character_revision",
        )?)
        .map_err(invalid)?,
        before_wheel_revision: numeric_u64(row, "before_wheel_revision")?,
        after_wheel_revision: numeric_u64(row, "after_wheel_revision")?,
        before: stored_slots(&row.try_get::<Vec<i16>, _>("slots_before")?)?,
        after: stored_slots(&row.try_get::<Vec<i16>, _>("slots_after")?)?,
        before_wheel_ruleset_revision: row.try_get("before_wheel_ruleset_revision")?,
        wheel_ruleset_revision: row.try_get("wheel_ruleset_revision")?,
    })
}

pub(super) async fn read_vessels(
    tx: &mut Transaction<'_>,
    character: CharacterId,
) -> std::result::Result<WheelVessels, DurabilityError> {
    let value: Option<serde_json::Value> = sqlx::query_scalar("SELECT vessels FROM game_character_wheel_vessels WHERE character_id=encode($1,'hex')::uuid")
        .bind(character.as_bytes().as_slice()).fetch_optional(&mut **tx).await?;
    value
        .map(|json| serde_json::from_value(json).map_err(|_| DurabilityError::InvalidStoredState))
        .transpose()
        .map(|v| v.unwrap_or(oteryn_gameplay_progression::atelier::vessels::NO_GEM_VESSELS))
}
/// A replacement slot vector is valid when every filled slot holds a distinct current gem of the
/// slot's quality and every slot changed to a gem is open under the requested allocation.
pub(super) fn valid_vessels(
    before: &WheelVessels,
    after: &WheelVessels,
    state: Option<&oteryn_gameplay_progression::atelier::AtelierState>,
    ruleset: &WheelRuleset,
    (slots, vocation, level, promoted): (&WheelSlots, &str, u32, bool),
) -> bool {
    use oteryn_gameplay_progression::atelier::vessels;
    let open = vessels::open_slots_for(ruleset, slots, vocation, level, promoted);
    vessels::valid_change(before, after, state, ruleset.revision(), open)
}

fn slot_columns(slots: &WheelSlots) -> Vec<i16> {
    // Each value is at most 200.
    slots
        .points()
        .iter()
        .map(|value| i16::try_from(*value).unwrap_or(i16::MAX))
        .collect()
}

fn stored_slots(values: &[i16]) -> std::result::Result<WheelSlots, DurabilityError> {
    let mut points = [0_u16; WHEEL_SLOTS];
    if values.len() != WHEEL_SLOTS {
        return Err(DurabilityError::InvalidStoredState);
    }
    for (slot, value) in points.iter_mut().zip(values) {
        *slot = u16::try_from(*value).map_err(|_| DurabilityError::InvalidStoredState)?;
    }
    WheelSlots::new(points).map_err(|_| DurabilityError::InvalidStoredState)
}

/// The Wheel facts one login of a promoted Character projects.
pub struct LoginWheel {
    pub allocation: WheelAllocation,
    pub atelier: Option<oteryn_gameplay_progression::atelier::AtelierState>,
}

impl DurabilityRoot {
    /// Allocation and gems in one snapshot from a read connection; none without a promotion or
    /// a current allocation. It is a projection: Wheel actions prove their own rows.
    pub async fn read_login_wheel(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        character: CharacterId,
        ruleset: std::sync::Arc<WheelRuleset>,
    ) -> Result<Option<LoginWheel>> {
        let recovery = authority
            .record_for(self)
            .map_err(|_| CharacterProgressionError::AuthorityRejected)?;
        Ok(self
            .run_pooled_read(&mut (), move |connection, deadline, ()| {
                Box::pin(async move {
                    let mut tx =
                        super::db::begin_observation_transaction(connection, deadline).await?;
                    super::character_authority::observe_recovery_fence(&mut tx, &recovery).await?;
                    let promoted =
                        super::character_promotion::read_durable_promotion(&mut tx, character)
                            .await?;
                    let mut wheel = None;
                    if promoted {
                        let stored = read_wheel_state(&mut tx, character, false).await?;
                        let allocation = allocation_from_stored(&mut tx, stored, &ruleset).await?;
                        if allocation.current {
                            let atelier =
                                super::character_atelier::load_in_transaction(&mut tx, character)
                                    .await?;
                            wheel = Some(LoginWheel {
                                allocation,
                                atelier,
                            });
                        }
                    }
                    commit_semantic_read(tx, deadline).await?;
                    Ok(wheel)
                })
            })
            .await?)
    }
}

#[cfg(test)]
#[allow(clippy::expect_used, clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn slots_and_occurrences_are_bounded() {
        let mut points = [0; WHEEL_SLOTS];
        points[0] = MAX_SLOT_POINTS;
        assert!(WheelSlots::new(points).is_ok());
        points[0] = MAX_SLOT_POINTS + 1;
        assert!(WheelSlots::new(points).is_err());
        assert!(stored_slots(&[0; 35]).is_err());
        assert!(stored_slots(&[-1; 36]).is_err());
        let mut v7 = [0x11; 16];
        v7[6] = 0x70;
        v7[8] = 0x80;
        assert!(WheelOccurrence::from_bytes(v7).is_ok());
        v7[6] = 0x40;
        assert!(WheelOccurrence::from_bytes(v7).is_err());
    }

    #[test]
    fn valid_vessels_accepts_a_gem_in_every_open_slot_of_its_quality_without_a_domain() {
        use oteryn_gameplay_progression::atelier::{
            AtelierState, Gem, GemQuality,
            vessels::{GEM_VESSEL_SLOT_QUALITIES, NO_GEM_VESSELS},
        };
        let ruleset = oteryn_gameplay_progression::wheel_gem_data::WheelGemData::embedded()
            .expect("embedded data")
            .wheel_ruleset()
            .expect("ruleset");
        let full = WheelSlots::new(ruleset.capacities()).expect("full Wheel");
        let gems = [
            (1, GemQuality::Lesser),
            (2, GemQuality::Regular),
            (3, GemQuality::Greater),
        ];
        let mut state = AtelierState::default();
        for (seed, quality) in gems {
            let id = u128::from_be_bytes([seed; 16]);
            state.gems.insert(
                id,
                Gem {
                    id,
                    quality,
                    mods: Vec::new(),
                    locked: false,
                    vessel: false,
                    slot: None,
                    ruleset_revision: ruleset.revision().into(),
                },
            );
        }
        // The eight slots accept gems by quality regardless of domain.
        let mut accepted = 0;
        for (seed, quality) in gems {
            for (slot, slot_quality) in GEM_VESSEL_SLOT_QUALITIES.iter().enumerate() {
                let mut after = NO_GEM_VESSELS;
                after[slot] = Some([seed; 16]);
                let valid = valid_vessels(
                    &NO_GEM_VESSELS,
                    &after,
                    Some(&state),
                    &ruleset,
                    (&full, "knight", 2_000, true),
                );
                assert_eq!(valid, *slot_quality == quality, "gem {seed} slot {slot}");
                accepted += usize::from(valid);
            }
        }
        assert_eq!(accepted, 8);
    }

    #[test]
    fn a_reset_occurrence_is_derived_from_the_character_and_both_revisions() {
        let id = |seed: u8| {
            let mut bytes = [seed; 16];
            bytes[6] = 0x70;
            bytes[8] = 0x80;
            CharacterId::from_bytes(bytes).expect("character")
        };
        let (character, other) = (id(3), id(4));
        let occurrence = reset_occurrence(character, "r1", "r2");
        assert_eq!(occurrence, reset_occurrence(character, "r1", "r2"));
        assert_ne!(occurrence, reset_occurrence(other, "r1", "r2"));
        assert_ne!(occurrence, reset_occurrence(character, "r1", "r3"));
        assert_ne!(occurrence, reset_occurrence(character, "r1r", "2"));
        assert_eq!(occurrence[6] >> 4, 8);
        assert_eq!(occurrence[8] & 0xc0, 0x80);
        assert_eq!(reset_binding(character, "r1", "r2").len(), 33);
    }

    #[test]
    fn vessel_intents_bind_what_the_client_sent() {
        let mut bytes = [5; 16];
        bytes[6] = 0x70;
        bytes[8] = 0x80;
        let character = CharacterId::from_bytes(bytes).expect("character");
        let occurrence = WheelOccurrence::from_bytes(bytes).expect("occurrence");
        let request = |slots: WheelSlots, vessels| WheelChangeRequest {
            occurrence,
            expected_wheel_revision: 7,
            slots,
            vessels,
        };
        // A legacy four-cell save binds exactly as it did before migration 2770, so a
        // pre-upgrade receipt still replays; an empty vector included.
        let cells = [None, Some([9; 16]), None, None];
        let mut legacy = vec![BINDING_VERSION, b'A'];
        legacy.extend_from_slice(&bytes);
        legacy.extend_from_slice(&bytes);
        legacy.extend_from_slice(&7_u64.to_be_bytes());
        for points in *WheelSlots::ZERO.points() {
            legacy.extend_from_slice(&points.to_be_bytes());
        }
        let mut empty = legacy.clone();
        legacy.extend_from_slice(b"vessels");
        empty.extend_from_slice(b"vessels");
        for cell in cells {
            legacy.push(u8::from(cell.is_some()));
            if let Some(id) = cell {
                legacy.extend_from_slice(&id);
            }
        }
        empty.extend_from_slice(&[0; 4]);
        let legacy_cells = request(
            WheelSlots::ZERO,
            Some(WheelVesselIntent::LegacyCells(cells)),
        );
        assert_eq!(request_binding(character, &legacy_cells), bound(&legacy));
        let no_cells = request(
            WheelSlots::ZERO,
            Some(WheelVesselIntent::LegacyCells([None; 4])),
        );
        assert_eq!(request_binding(character, &no_cells), bound(&empty));
        // Twelve empty slots are another intent than four empty cells.
        let no_slots = request(
            WheelSlots::ZERO,
            Some(WheelVesselIntent::Slots(
                oteryn_gameplay_progression::atelier::vessels::NO_GEM_VESSELS,
            )),
        );
        assert_ne!(
            request_binding(character, &no_slots),
            request_binding(character, &no_cells)
        );
        // Replace Vessel binds its slot and gem, never the allocation it keeps.
        let mut points = [0_u16; WHEEL_SLOTS];
        points[0] = 1;
        let moved = WheelSlots::new(points).expect("points");
        let place = Some(WheelVesselIntent::Place {
            slot: 2,
            gem: Some([9; 16]),
        });
        assert_eq!(
            request_binding(character, &request(WheelSlots::ZERO, place)),
            request_binding(character, &request(moved, place))
        );
        assert_ne!(
            request_binding(character, &request(WheelSlots::ZERO, place)),
            request_binding(
                character,
                &request(
                    WheelSlots::ZERO,
                    Some(WheelVesselIntent::Place { slot: 2, gem: None })
                )
            )
        );
    }
}
