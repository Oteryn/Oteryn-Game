//! Current-session fenced observations of the existing proficiency owner; no writes.
use super::character_authority::{
    CharacterAuthorityError, ReconciledCharacterAuthority, assert_recovery_fence,
};
use super::db::{begin_semantic_transaction, commit_semantic_read, lock_admission_relations};
use super::item_transfer::CurrentCharacterItemFence;
use super::runtime_scope_assignment::NodeIncarnationProof;
use super::{DurabilityError, DurabilityRoot};
use crate::domain::weapon_proficiency::ProficiencyModifiedPerk;
use sqlx::Row;
pub struct CommittedProficiencyState {
    pub revision: u64,
    pub slots: [Option<ProficiencyModifiedPerk>; 2],
}
impl DurabilityRoot {
    pub async fn read_weapon_proficiency_state(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        node: &NodeIncarnationProof,
        fence: CurrentCharacterItemFence,
        item: &str,
    ) -> Result<CommittedProficiencyState, CharacterAuthorityError> {
        let recovery = authority.record_for(self)?;
        let node = node.clone();
        let item = item.to_owned();
        self.try_issue_semantic_pass()?.run(move |holder, deadline| Box::pin(async move {
            let mut tx = begin_semantic_transaction(holder, deadline).await?;
            assert_recovery_fence(&mut tx, &recovery).await?;
            lock_admission_relations(&mut tx).await?;
            if super::character_progression::assert_item_only_fence(&mut tx, &fence, &node).await?.is_err() {
                return Ok(Err(CharacterAuthorityError::Rejected));
            }
            // Serialize this observation against every Character writer; the root's revision
            // is NOT the proficiency command's track revision.
            sqlx::query("SELECT 1 FROM game_character_roots WHERE character_id=encode($1,'hex')::uuid FOR SHARE")
                .bind(fence.character_id.as_bytes().as_slice()).fetch_one(&mut *tx).await?;
            let track = sqlx::query("SELECT committed_character_revision::text AS revision FROM game_character_proficiency WHERE character_id=encode($1,'hex')::uuid AND item_key=$2")
                .bind(fence.character_id.as_bytes().as_slice()).bind(&item).fetch_optional(&mut *tx).await?;
            let revision = track.as_ref().map(|row| super::character_progression::numeric_u64(row,"revision")).transpose()?.unwrap_or(0);
            let rows = sqlx::query("SELECT slot,level,shaping_key,shaping_revision,entry_index,rank,pending_offer,coalesce(pending_offer IS NULL OR (array_ndims(pending_offer)=1 AND array_lower(pending_offer,1)=1),false) AS canonical FROM game_character_proficiency_modifications WHERE character_id=encode($1,'hex')::uuid AND item_key=$2 ORDER BY slot LIMIT 2")
                .bind(fence.character_id.as_bytes().as_slice()).bind(&item).fetch_all(&mut *tx).await?;
            let mut slots = [None,None];
            for row in rows {
                if !row.try_get::<bool,_>("canonical")? { return Err(DurabilityError::InvalidStoredState); }
                let small = |field: &str| -> Result<u8,DurabilityError> { u8::try_from(row.try_get::<i16,_>(field)?).map_err(|_|DurabilityError::InvalidStoredState) };
                let offer: Option<Vec<i16>> = row.try_get("pending_offer")?;
                let pending_offer = offer.map(|values| {
                    let values = values.into_iter().map(u8::try_from).collect::<Result<Vec<_>,_>>().map_err(|_|DurabilityError::InvalidStoredState)?;
                    values.try_into().map_err(|_|DurabilityError::InvalidStoredState)
                }).transpose()?;
                let perk = ProficiencyModifiedPerk { level:small("level")?,shaping_key:row.try_get("shaping_key")?,shaping_revision:row.try_get("shaping_revision")?,entry_index:small("entry_index")?,rank:small("rank")?,pending_offer };
                if revision == 0 || !perk.is_well_formed() { return Err(DurabilityError::InvalidStoredState); }
                let slot = small("slot")?.checked_sub(1).ok_or(DurabilityError::InvalidStoredState)?;
                let target = slots.get_mut(usize::from(slot)).ok_or(DurabilityError::InvalidStoredState)?;
                if target.is_some() { return Err(DurabilityError::InvalidStoredState); }
                *target = Some(perk);
            }
            commit_semantic_read(tx,deadline).await?;
            Ok(Ok(CommittedProficiencyState { revision,slots }))
        })).await?
    }
}

/// The command families have distinct occurrence domains and immutable receipt lines.
pub enum ProficiencySubmission {
    Select,
    Modify,
}

pub enum ProficiencySubmissionReceipt {
    Selected(Vec<Option<u8>>),
    Modified(Option<ProficiencyModifiedPerk>),
    RevisionChanged,
}

impl DurabilityRoot {
    /// Read the immutable result under the requesting Character's current session fence.
    pub async fn read_weapon_proficiency_receipt(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        node: &NodeIncarnationProof,
        fence: CurrentCharacterItemFence,
        house_origin: Option<crate::foundation::ChannelId>,
        occurrence: super::character_proficiency::ProficiencyOccurrence,
        submission: ProficiencySubmission,
    ) -> Result<Option<ProficiencySubmissionReceipt>, CharacterAuthorityError> {
        let recovery = authority.record_for(self)?;
        let node = node.clone();
        self.try_issue_semantic_pass()?
            .run(move |holder, deadline| {
                Box::pin(async move {
                    let mut tx = begin_semantic_transaction(holder, deadline).await?;
                    assert_recovery_fence(&mut tx, &recovery).await?;
                    if !proficiency_receipt_fence(&mut tx, &node, &fence, house_origin).await? {
                        return Ok(Err(CharacterAuthorityError::Rejected));
                    }
                    let character = fence.character_id.as_bytes().as_slice();
                    let occurrence = occurrence.as_bytes().as_slice();
                    let receipt = match submission {
                        ProficiencySubmission::Select => {
                            let selections: Option<Vec<Option<i16>>> = sqlx::query_scalar(
                                "SELECT selections_after FROM game_character_proficiency_receipt_lines \
                                 WHERE proficiency_occurrence_id=encode($1,'hex')::uuid \
                                 AND character_id=encode($2,'hex')::uuid AND cause='perk_selection'",
                            )
                            .bind(occurrence)
                            .bind(character)
                            .fetch_optional(&mut *tx)
                            .await?;
                            selections.map(|values| {
                                values.into_iter()
                                    .map(|value| value.map(u8::try_from).transpose())
                                    .collect::<Result<Vec<_>, _>>()
                                    .map(ProficiencySubmissionReceipt::Selected)
                                    .map_err(|_| DurabilityError::InvalidStoredState)
                            }).transpose()?
                        }
                        ProficiencySubmission::Modify => {
                            let line = sqlx::query(
                                "SELECT level_after, shaping_key_after, shaping_revision_after, \
                                        entry_index_after, rank_after, pending_offer_after, \
                                        coalesce(pending_offer_after IS NULL OR \
                                          (array_ndims(pending_offer_after)=1 AND \
                                           array_lower(pending_offer_after,1)=1),false) AS canonical \
                                 FROM game_character_proficiency_modification_lines \
                                 WHERE proficiency_occurrence_id=encode($1,'hex')::uuid \
                                 AND character_id=encode($2,'hex')::uuid AND cause='perk_modification'",
                            )
                            .bind(occurrence)
                            .bind(character)
                            .fetch_optional(&mut *tx)
                            .await?;
                            if let Some(line) = line {
                                let after = super::character_proficiency_modification::decode_perk(
                                    &line, "_after", "canonical",
                                )?;
                                Some(ProficiencySubmissionReceipt::Modified(after))
                            } else {
                                let terminal: bool = sqlx::query_scalar(
                                    "SELECT EXISTS(SELECT 1 \
                                     FROM game_character_proficiency_modification_terminals \
                                     WHERE proficiency_occurrence_id=encode($1,'hex')::uuid \
                                     AND character_id=encode($2,'hex')::uuid)",
                                )
                                .bind(occurrence)
                                .bind(character)
                                .fetch_one(&mut *tx)
                                .await?;
                                terminal.then_some(ProficiencySubmissionReceipt::RevisionChanged)
                            }
                        }
                    };
                    commit_semantic_read(tx, deadline).await?;
                    Ok(Ok(receipt))
                })
            })
            .await?
    }
}

impl DurabilityRoot {
    /// Reauthorize retained receipt delivery under the same durable custody as a fresh lookup.
    pub async fn authorize_weapon_proficiency_receipt(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        node: &NodeIncarnationProof,
        fence: CurrentCharacterItemFence,
        house_origin: Option<crate::foundation::ChannelId>,
    ) -> Result<bool, CharacterAuthorityError> {
        let recovery = authority.record_for(self)?;
        let node = node.clone();
        Ok(self
            .try_issue_semantic_pass()?
            .run(move |holder, deadline| {
                Box::pin(async move {
                    let mut tx = begin_semantic_transaction(holder, deadline).await?;
                    assert_recovery_fence(&mut tx, &recovery).await?;
                    let current =
                        proficiency_receipt_fence(&mut tx, &node, &fence, house_origin).await?;
                    commit_semantic_read(tx, deadline).await?;
                    Ok(current)
                })
            })
            .await?)
    }
}

async fn proficiency_receipt_fence(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    node: &NodeIncarnationProof,
    fence: &CurrentCharacterItemFence,
    house_origin: Option<crate::foundation::ChannelId>,
) -> Result<bool, DurabilityError> {
    lock_admission_relations(tx).await?;
    if let Some(channel) = house_origin {
        Ok(super::house_hireling::fence::assert_house_custody_fence(
            tx,
            node,
            fence,
            *channel.as_bytes(),
        )
        .await?
        .is_some())
    } else {
        Ok(
            super::character_progression::assert_item_only_fence(tx, fence, node)
                .await?
                .is_ok(),
        )
    }
}
