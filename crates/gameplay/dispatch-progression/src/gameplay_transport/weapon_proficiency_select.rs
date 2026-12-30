//! P08 command 378: select, change or clear one Weapon Proficiency perk through the existing
//! `perk_selection` writer, then refresh the session projection so the perk applies to the
//! next attack. Crystal `src/server/network/protocol/protocolgame.cpp:11873` (APPLY_PERKS);
//! the protection-zone rule follows English TibiaWiki `Weapon_Proficiency` (Global wins).
use std::sync::Arc;

#[path = "weapon_proficiency_select/catalyst.rs"]
pub mod catalyst;
#[path = "weapon_proficiency_select/modify.rs"]
pub mod modify;

use sha2::{Digest, Sha256};

use crate::durability::character_proficiency::{
    CommittedProficiencyChange, DurableProficiencyState, ProficiencyCause,
    ProficiencyChangeRequest, ProficiencyCommitOutcome, ProficiencyDefinitions,
    ProficiencyLineCandidate, ProficiencyOccurrence, ProficiencyWriteRefusal,
    StoredProficiencyTrack,
};
use crate::durability::character_progression::{
    CharacterProgressionError, CurrentCharacterGameplayFence,
};
use crate::foundation::{ExactActorRef, GameSessionId};
use crate::gameplay_transport::host::TrainingSave;
use crate::gameplay_transport::host::UseCommand;
use crate::gameplay_transport::host::pinned_index;
use crate::gameplay_transport::host::{ProgressionHost, ProgressionOwner};
use oteryn_gameplay_domain::domain::weapon_proficiency::{
    ProficiencyError, ProficiencySelectionCommand, ProficiencySelectionContext,
    ProficiencySelectionPlan, plan_proficiency_selection,
};
use oteryn_protocol_oteryn::weapon_proficiency::{
    SelectPerkReply, SelectPerkRequest, SelectPerkResult,
};
use oteryn_protocol_oteryn::weapon_proficiency_receipt::Submission;

fn reply(result: SelectPerkResult, selections: &[Option<u8>]) -> Option<SelectPerkReply> {
    Some(SelectPerkReply {
        result,
        selections: selections.to_vec(),
    })
}

/// The planner's refusals as command results.
fn refusal(error: ProficiencyError) -> SelectPerkResult {
    match error {
        ProficiencyError::InvalidSelectionLevel | ProficiencyError::SelectionNotUnlocked => {
            SelectPerkResult::NotUnlocked
        }
        ProficiencyError::InvalidSelectionPerk => SelectPerkResult::InvalidPerk,
        ProficiencyError::ProtectionZoneRequired => SelectPerkResult::NotInProtectionZone,
        ProficiencyError::StaleTrackRevision
        | ProficiencyError::InvalidStoredSelections
        | ProficiencyError::InvalidPerkLevels
        | ProficiencyError::InvalidInfluenceStacks
        | ProficiencyError::InvalidPerksPerLevel => SelectPerkResult::Busy,
    }
}

/// The occurrence of one selection, bound to its CommandRef and actor (PROFICIENCY-0 §4.3).
fn occurrence(
    actor: ExactActorRef,
    session: GameSessionId,
    command_id: u64,
) -> Option<ProficiencyOccurrence> {
    submission_occurrence(
        Submission::Select,
        actor.placement_identity(),
        session,
        command_id,
    )
}

pub fn submission_occurrence(
    submission: Submission,
    actor_placement: [u8; 16],
    session: GameSessionId,
    command_id: u64,
) -> Option<ProficiencyOccurrence> {
    let label: &[u8] = match submission {
        Submission::Select => b"oteryn:proficiency-select-occurrence:v1",
        Submission::Modify => b"oteryn:proficiency-modification-occurrence:v1",
    };
    ProficiencyOccurrence::from_bytes(derived(label, actor_placement, session, command_id)).ok()
}

fn derived(
    label: &[u8],
    actor_placement: [u8; 16],
    session: GameSessionId,
    command_id: u64,
) -> [u8; 16] {
    let digest = Sha256::new()
        .chain_update(label)
        .chain_update(actor_placement)
        .chain_update(session.as_bytes())
        .chain_update(command_id.to_be_bytes())
        .finalize();
    let mut bytes = [0_u8; 16];
    bytes.copy_from_slice(&digest[..16]);
    bytes[6] = (bytes[6] & 15) | 0x70;
    bytes[8] = (bytes[8] & 63) | 0x80;
    bytes
}

/// A receipt of this occurrence answers the command again only if it is the same selection.
fn replayed(
    receipt: &CommittedProficiencyChange,
    item_key: &str,
    request: SelectPerkRequest,
) -> SelectPerkResult {
    let same = receipt.cause == ProficiencyCause::PerkSelection
        && receipt.lines.len() == 1
        && receipt.lines.first().is_some_and(|line| {
            line.after().item_key() == item_key
                && line.after().selections().get(usize::from(request.level)) == Some(&request.perk)
        });
    if same {
        SelectPerkResult::Accepted
    } else {
        SelectPerkResult::Conflict
    }
}

pub async fn execute(
    owner: &ProgressionOwner<'_, '_, '_, '_, impl ProgressionHost>,
    actor: ExactActorRef,
    command: UseCommand,
    request: SelectPerkRequest,
) -> Option<SelectPerkReply> {
    let session = command.game_session_id;
    let rejected = || reply(SelectPerkResult::Rejected, &[]);
    let Some(catalogue) = owner.proficiency_catalogue.as_ref() else {
        return rejected();
    };
    let Some(binding) = owner.host.progression_binding(session) else {
        return rejected();
    };
    let definitions =
        catalogue.for_content(&binding.context.content) as Arc<dyn ProficiencyDefinitions>;
    let resolved = {
        let runtime = owner.runtime.lock().await;
        runtime.player_control_facts(actor, session).ok()?;
        pinned_index(&runtime, owner.active_generation)
            .and_then(|index| index.definition_at(request.definition))
            .and_then(|(key, _)| definitions.resolve_weapon(key))
    };
    let Some(resolved) = resolved else {
        return rejected();
    };
    let item_key = resolved.canonical_item_key;
    let occurrence = occurrence(actor, session, command.command_id)?;
    // A level reached by an uncheckpointed kill is committed before it is selected. The saver
    // takes its own revision slot, so it runs before this command acquires one.
    match owner.save_weapon_proficiency(actor, session, false).await {
        TrainingSave::FencedOut => return None,
        TrainingSave::Unknown => return reply(SelectPerkResult::Busy, &[]),
        TrainingSave::NotApplicable | TrainingSave::Saved => {}
    }
    let current = owner.current_quest_fence(session).await.ok()??;
    let mut slot = owner.revision_sequencer.acquire(current.character_id).await;
    let root = owner
        .root
        .read_current_character(owner.character, current.character_id)
        .await
        .ok()?;
    let fence = CurrentCharacterGameplayFence {
        expected_character_revision: root.revision,
        ..current
    };
    let (tracks, receipt) = owner
        .root
        .read_character_proficiency_with_definitions(
            owner.character,
            fence.character_id,
            Some(occurrence),
            Arc::clone(&definitions),
        )
        .await
        .ok()?;
    let stored = tracks
        .into_iter()
        .find(|track| track.state.item_key() == item_key);
    let selections = stored
        .as_ref()
        .map_or_else(Vec::new, |track| track.state.selections().to_vec());
    if let Some(receipt) = receipt {
        return reply(replayed(&receipt, &item_key, request), &selections);
    }
    let Some(stored) = stored else {
        return reply(SelectPerkResult::UnknownTrack, &[]);
    };
    let in_protection_zone = {
        let mut runtime = owner.runtime.lock().await;
        if runtime.player_control_facts(actor, session).is_err()
            || runtime.owner_fence().is_err()
            || fence.runtime_scope != runtime.binding().runtime_scope()
            || fence.scope_ownership_generation != runtime.binding().scope_generation()
        {
            return None;
        }
        crate::gameplay_transport::host::qualified_protection_zone(
            &mut runtime,
            &owner.movement_cells,
            actor,
        ) == Some(true)
    };
    let plan = plan_proficiency_selection(
        resolved.shape,
        &selections,
        ProficiencySelectionContext {
            committed_track_revision: stored.committed_character_revision,
            committed_progress: u32::try_from(stored.state.progress()).ok()?,
            in_protection_zone,
        },
        ProficiencySelectionCommand {
            expected_track_revision: stored.committed_character_revision,
            level: request.level,
            perk_index: request.perk,
        },
    );
    match plan {
        Err(error) => return reply(refusal(error), &selections),
        Ok(ProficiencySelectionPlan::NoChange) => {
            return reply(SelectPerkResult::Accepted, &selections);
        }
        Ok(ProficiencySelectionPlan::Changed { .. }) => {}
    }
    let mut after_selections = selections.clone();
    *after_selections.get_mut(usize::from(request.level))? = request.perk;
    let after = DurableProficiencyState::new(
        item_key.clone(),
        stored.state.definition_key(),
        stored.state.definition_revision(),
        stored.state.progress(),
        after_selections,
    )
    .ok()?;
    let change = ProficiencyChangeRequest::new(
        occurrence,
        ProficiencyCause::PerkSelection,
        vec![
            ProficiencyLineCandidate::new(
                ProficiencyCause::PerkSelection,
                stored.state.clone(),
                after,
            )
            .ok()?,
        ],
        Some(stored.committed_character_revision),
        definitions.digest(),
    )
    .ok()?;
    let outcome = slot
        .commit_proficiency(
            owner.root,
            owner.character,
            owner.holder,
            fence,
            change.clone(),
            Arc::clone(&definitions),
            Some(fence.expected_character_revision),
        )
        .await;
    let receipt = match outcome {
        Ok(
            ProficiencyCommitOutcome::Committed(receipt)
            | ProficiencyCommitOutcome::AlreadyCommitted(receipt),
        ) => receipt,
        Ok(ProficiencyCommitOutcome::Refused(ProficiencyWriteRefusal::ModifiedLevel)) => {
            return reply(SelectPerkResult::ModifiedLevel, &selections);
        }
        Ok(ProficiencyCommitOutcome::Refused(_))
        | Err(CharacterProgressionError::CharacterRevisionMismatch) => {
            return reply(SelectPerkResult::Busy, &selections);
        }
        Err(CharacterProgressionError::ConflictingOccurrence) => {
            return reply(SelectPerkResult::Conflict, &selections);
        }
        // An unknown outcome is reconciled by the occurrence; still unknown disconnects.
        Err(_) => owner
            .root
            .reconcile_character_proficiency_with_definitions(
                owner.character,
                fence.character_id,
                fence.expected_character_revision,
                change,
                Some(Arc::clone(&definitions)),
            )
            .await
            .ok()??,
    };
    drop(slot);
    let committed = StoredProficiencyTrack {
        state: receipt.lines.first()?.after().clone(),
        committed_character_revision: receipt.committed_character_revision,
        last_proficiency_occurrence_id: receipt.occurrence_id,
        // A selection never moves a modification row (a modified level is refused).
        modifications: stored.modifications,
    };
    if let Some(track) = catalogue.live_track(&committed)
        && let Ok(mut states) = owner.host.proficiencies().lock()
    {
        states
            .entry(session)
            .or_default()
            .install_selections(committed.state.item_key(), track);
    }
    owner
        .refresh_equipped_proficiency_defense(actor, session, committed.state.item_key())
        .await?;
    reply(SelectPerkResult::Accepted, committed.state.selections())
}

#[cfg(test)]
#[allow(clippy::expect_used, reason = "unit fixtures construct valid tracks")]
mod tests {
    use super::*;
    use std::num::NonZeroU32;

    fn uuid_v7(seed: u8) -> [u8; 16] {
        let mut bytes = [seed; 16];
        bytes[6] = 0x70 | (seed & 15);
        bytes[8] = 0x80 | (seed & 63);
        bytes
    }

    fn state(progress: u64, selections: Vec<Option<u8>>) -> DurableProficiencyState {
        DurableProficiencyState::new(
            "oteryn:item.tibia.i3264",
            "oteryn:proficiency.tibia.p1",
            "definition-r1",
            progress,
            selections,
        )
        .expect("state")
    }

    fn receipt(cause: ProficiencyCause, after: Vec<Option<u8>>) -> CommittedProficiencyChange {
        // A selection line keeps progress and changes a choice; a training line the reverse.
        let before = match cause {
            ProficiencyCause::PerkSelection => state(1_000, vec![None; after.len()]),
            _ => state(500, after.clone()),
        };
        CommittedProficiencyChange {
            character_id: crate::domain::CharacterId::from_bytes(uuid_v7(1)).expect("id"),
            occurrence_id: [2; 16],
            original_character_revision: crate::domain::CharacterRevision::new(1)
                .expect("revision"),
            committed_character_revision: crate::domain::CharacterRevision::new(2)
                .expect("revision"),
            cause,
            command_binding: Vec::new(),
            policy_digest: [0; 32],
            lines: vec![
                ProficiencyLineCandidate::new(cause, before, state(1_000, after)).expect("line"),
            ],
        }
    }

    fn request(level: u8, perk: Option<u8>) -> SelectPerkRequest {
        SelectPerkRequest {
            definition: NonZeroU32::MIN,
            level,
            perk,
        }
    }

    #[test]
    fn planner_refusals_map_to_closed_command_results() {
        assert_eq!(
            refusal(ProficiencyError::SelectionNotUnlocked),
            SelectPerkResult::NotUnlocked
        );
        assert_eq!(
            refusal(ProficiencyError::InvalidSelectionLevel),
            SelectPerkResult::NotUnlocked
        );
        assert_eq!(
            refusal(ProficiencyError::InvalidSelectionPerk),
            SelectPerkResult::InvalidPerk
        );
        assert_eq!(
            refusal(ProficiencyError::ProtectionZoneRequired),
            SelectPerkResult::NotInProtectionZone
        );
        assert_eq!(
            refusal(ProficiencyError::StaleTrackRevision),
            SelectPerkResult::Busy
        );
    }

    #[test]
    fn a_replayed_occurrence_is_accepted_only_for_the_same_selection() {
        let committed = receipt(ProficiencyCause::PerkSelection, vec![Some(1), None]);
        let key = "oteryn:item.tibia.i3264";
        assert_eq!(
            replayed(&committed, key, request(0, Some(1))),
            SelectPerkResult::Accepted
        );
        assert_eq!(
            replayed(&committed, key, request(0, Some(0))),
            SelectPerkResult::Conflict
        );
        assert_eq!(
            replayed(&committed, "oteryn:item.tibia.i3265", request(0, Some(1))),
            SelectPerkResult::Conflict
        );
        assert_eq!(
            replayed(
                &receipt(ProficiencyCause::Training, vec![Some(1), None]),
                key,
                request(0, Some(1))
            ),
            SelectPerkResult::Conflict
        );
    }

    #[test]
    fn the_occurrence_is_bound_to_the_command_and_is_a_uuid_v7() {
        let actor = ExactActorRef::transport_fixture(
            crate::foundation::WorldId::decode(&uuid_v7(3)).expect("world"),
            crate::foundation::ChannelId::decode(&uuid_v7(4)).expect("channel"),
        );
        let session = GameSessionId::decode(&uuid_v7(5)).expect("session");
        let first = occurrence(actor, session, 7).expect("occurrence");
        assert_eq!(Some(first), occurrence(actor, session, 7));
        assert_ne!(Some(first), occurrence(actor, session, 8));
        assert_eq!(first.as_bytes()[6] >> 4, 7);
        assert_eq!(first.as_bytes()[8] >> 6, 2);
    }
}
