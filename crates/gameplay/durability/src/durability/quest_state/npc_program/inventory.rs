//! Advisory branch classification reads the same bounded custody as the writer.
use super::*;
use crate::durability::character_authority::assert_recovery_fence;
use crate::durability::character_progression::assert_gameplay_fence;
use crate::durability::db::pass_locks::PassKeys;
use crate::durability::db::{
    begin_semantic_transaction, commit_semantic_read, lock_admission_relations,
};
use crate::durability::item_loop_move::ItemLoopContent;
use crate::durability::item_transfer::CurrentCharacterItemFence;

/// A current-fenced classification snapshot, never authority to apply an effect.
pub struct NpcProgramInventory {
    npc: String,
    fence: CurrentCharacterItemFence,
    snapshot: NpcInventorySnapshot,
}

impl NpcProgramInventory {
    /// Match classification data to the same NPC and current actor binding.
    pub fn for_fence(
        &self,
        npc: &str,
        fence: CurrentCharacterItemFence,
    ) -> Option<&NpcInventorySnapshot> {
        (self.npc == npc && self.fence == fence).then_some(&self.snapshot)
    }
}

pub(super) fn uses_winterberry_gate(request: &NpcProgramRequest) -> bool {
    request.npc == oteryn_gameplay_quests::quest::npc_rules::teleport::EMILIE
        && request.trigger == NpcRuleTrigger::Say
        && request.topic == 1
        && request.message.eq_ignore_ascii_case("yes")
}

/// These existing source participants cannot publish an optimistic reply/topic. A talk whose
/// words reach no custody rule has nothing to compare and answers from held facts.
pub fn requires_current_inventory(request: &NpcProgramRequest, source: &NpcRuleCatalog) -> bool {
    hot_cuisine_m42::owns(request)
        || (source.needs_custody(&request.npc, &request.message)
            && (uses_winterberry_gate(request)
                || fathers_burden::owns(request)
                || marlin_trophy::owns(request)
                || source.outfit_exchange_keys(&request.npc).is_some()
                || source.item_exchange_keys(&request.npc).is_some()
                || source.equipped_storage_requirements(&request.npc).is_some()))
}

/// Whether a rule of `npc` looks at what the player wears.
pub(super) fn reads_equipment(source: &NpcRuleCatalog, npc: &str) -> bool {
    source
        .equipped_requirements(npc)
        .is_some_and(|required| !required.is_empty())
}

/// Prefetch the supported owners before the runtime/NPC identity recheck.
pub fn inventory_prefetch_required(npc: &str, source: &NpcRuleCatalog) -> bool {
    npc == oteryn_gameplay_quests::quest::npc_rules::teleport::EMILIE
        || source.outfit_exchange_keys(npc).is_some()
        || source.item_exchange_keys(npc).is_some()
        || source.equipped_storage_requirements(npc).is_some()
        || [HANDOFFS.tereban, HANDOFFS.pemaret].contains(&npc)
        || npc == oteryn_gameplay_quests::quest::hot_cuisine::NPC
}

impl DurabilityRoot {
    /// Resolve only the inventory/equipment facts needed to select a source
    /// branch. The existing receipt owner repeats all facts under its locks.
    #[allow(
        clippy::too_many_arguments,
        reason = "bounded classification borrows the existing NPC fence and custody inputs"
    )]
    pub async fn read_current_npc_program_inventory<C: ItemLoopContent>(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        node: &NodeIncarnationProof,
        fence: CurrentCharacterGameplayFence,
        command: CommandRef,
        npc: &str,
        catalogue: &QuestStateCatalogue,
        content: &C,
    ) -> Result<NpcProgramInventory> {
        if command.game_session_id() != fence.game_session_id
            || fence.character_lease_generation == 0
            || !matches!(fence.runtime_scope, RuntimeScopeRefV1::Channel { .. })
        {
            return Err(CharacterProgressionError::InvalidInput);
        }
        let source = NpcRuleCatalog::runtime()
            .map_err(|_| CharacterProgressionError::InvalidInput)?
            .admitted_for_npc(npc, catalogue)
            .map_err(|_| CharacterProgressionError::InvalidInput)?
            .ok_or(CharacterProgressionError::InvalidInput)?;
        let plain = source
            .outfit_exchange_keys(npc)
            .or_else(|| source.item_exchange_keys(npc));
        let equipped = source.equipped_storage_requirements(npc).is_some();
        let worn = reads_equipment(&source, npc);
        if !inventory_prefetch_required(npc, &source) {
            return Err(CharacterProgressionError::InvalidInput);
        }
        let recovery = authority
            .record_for(self)
            .map_err(|_| CharacterProgressionError::AuthorityRejected)?;
        let node = node.clone();
        let npc = npc.to_owned();
        let mut participant = content;
        self.issue_owned_pass_in_turn(PassKeys::of_character(fence.character_id))
            .await?
            .run_with_context(&mut participant, move |holder, deadline, content| {
                Box::pin(async move {
                    let mut tx = begin_semantic_transaction(holder, deadline).await?;
                    assert_recovery_fence(&mut tx, &recovery).await?;
                    lock_admission_relations(&mut tx).await?;
                    if let Err(error) = assert_gameplay_fence(&mut tx, &fence, &node).await? {
                        return Ok(Err(error));
                    }
                    let snapshot = if npc == postman_olrik::OLRIK.npc {
                        postman_olrik::inventory(&mut tx, fence).await?
                    } else if equipped {
                        super::equipped::inventory(
                            &mut tx,
                            &recovery,
                            &node,
                            fence,
                            command,
                            content.loop_content_digest(),
                        )
                        .await?
                    } else if npc == oteryn_gameplay_quests::quest::hot_cuisine::NPC {
                        let keys = hot_cuisine_m42::keys()
                            .map_err(|_| DurabilityError::InvalidStoredState)?;
                        fathers_burden::inventory_for(&mut tx, fence, &keys).await?
                    } else if let Some(keys) = plain {
                        let mut carried =
                            fathers_burden::inventory_for(&mut tx, fence, &keys).await?;
                        if worn {
                            carried.equipped = super::equipped::inventory(
                                &mut tx,
                                &recovery,
                                &node,
                                fence,
                                command,
                                content.loop_content_digest(),
                            )
                            .await?
                            .equipped;
                        }
                        carried
                    } else if npc == oteryn_gameplay_quests::quest::npc_rules::teleport::EMILIE {
                        let berry =
                            oteryn_gameplay_quests::quest::npc_rules::teleport::WINTERBERRY_BUNCH;
                        fathers_burden::inventory_for(&mut tx, fence, &[berry.into()]).await?
                    } else if npc == HANDOFFS.tereban {
                        fathers_burden::inventory(&mut tx, fence).await?
                    } else if npc == HANDOFFS.pemaret {
                        fathers_burden::inventory_for(&mut tx, fence, &[HANDOFFS.fish.into()])
                            .await?
                    } else {
                        return Ok(Err(CharacterProgressionError::InvalidInput));
                    };
                    commit_semantic_read(tx, deadline).await?;
                    Ok(Ok(NpcProgramInventory {
                        npc,
                        fence: fence.item_fence(),
                        snapshot,
                    }))
                })
            })
            .await?
    }
}
