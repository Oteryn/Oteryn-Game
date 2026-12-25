//! One locked read that tells a login which of its first-entry writes are already done.
//!
//! Every step of the first entry (equipment owner, starter items, familiar group, home town,
//! pending death) locks, proves its fences and usually finds nothing to write. "Nothing to
//! write" is a write decision, so it is made here under the same fences and locks as the
//! writes themselves, never from a pooled read.
use super::character_authority::ReconciledCharacterAuthority;
use super::character_equipment::{EquipmentError, assert_entry_equipment_in_transaction};
use super::character_progression::CurrentCharacterGameplayFence;
use super::db::{begin_semantic_transaction, commit_semantic_read};
use super::runtime_scope_assignment::NodeIncarnationProof;
use super::{DurabilityError, DurabilityRoot};
use oteryn_gameplay_items::starter_grant::StarterTemplate;

/// The starter grants this Character's root and vocation call for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EntryGrants {
    pub main_backpack: bool,
    pub newhaven_kit: bool,
}

/// `true` means that the step has nothing left to write.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct EntryState {
    pub equipment: bool,
    pub starter_items: bool,
    pub familiar_group: bool,
    pub home_town: bool,
    pub no_pending_death: bool,
}

impl DurabilityRoot {
    /// A refused fence answers with nothing done, so the owner of the first step repeats the
    /// proof and reports its own refusal.
    pub async fn read_entry_state(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        node: &NodeIncarnationProof,
        fence: CurrentCharacterGameplayFence,
        content_digest: [u8; 32],
        grants: EntryGrants,
    ) -> Result<EntryState, DurabilityError> {
        let recovery = authority
            .record_for(self)
            .map_err(|_| DurabilityError::Unavailable)?;
        let node = node.clone();
        self.issue_semantic_pass_in_turn()
            .await?
            .run(move |holder, deadline| {
                Box::pin(async move {
                    let mut tx = begin_semantic_transaction(holder, deadline).await?;
                    match assert_entry_equipment_in_transaction(
                        &mut tx,
                        &recovery,
                        &node,
                        &fence,
                        content_digest,
                    )
                    .await
                    {
                        Ok(()) => {}
                        Err(EquipmentError::Rejected(_)) => return Ok(EntryState::default()),
                        Err(EquipmentError::Durability(error)) => return Err(error),
                        Err(EquipmentError::Database(error)) => return Err(error.into()),
                    }
                    let character = fence.character_id;
                    let (equipment, main_backpack, newhaven_kit, home_town, no_pending_death): (
                        bool,
                        bool,
                        bool,
                        bool,
                        bool,
                    ) = sqlx::query_as(
                        "SELECT EXISTS (SELECT 1 FROM game_character_equipment_state \
                                         WHERE character_id = c.id), \
                                EXISTS (SELECT 1 FROM game_character_starter_grants \
                                         WHERE character_id = c.id AND template_key = $2), \
                                EXISTS (SELECT 1 FROM game_character_starter_grants \
                                         WHERE character_id = c.id \
                                           AND template_key LIKE 'oteryn:starter.newhaven.%'), \
                                EXISTS (SELECT 1 FROM game_character_home_towns \
                                         WHERE character_id = c.id), \
                                NOT EXISTS (SELECT 1 FROM game_character_pending_respawns \
                                             WHERE character_id = c.id) \
                           FROM (SELECT encode($1,'hex')::uuid AS id) c",
                    )
                    .bind(character.as_bytes().as_slice())
                    .bind(StarterTemplate::main().key)
                    .fetch_one(&mut *tx)
                    .await?;
                    let familiar_group = super::spell_familiar_group::read(&mut tx, character)
                        .await?
                        .is_some();
                    commit_semantic_read(tx, deadline).await?;
                    Ok(EntryState {
                        equipment,
                        starter_items: (main_backpack || !grants.main_backpack)
                            && (newhaven_kit || !grants.newhaven_kit),
                        familiar_group,
                        home_town,
                        no_pending_death,
                    })
                })
            })
            .await
    }
}
