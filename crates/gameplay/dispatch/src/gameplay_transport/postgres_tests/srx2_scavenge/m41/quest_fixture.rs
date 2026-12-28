//! Fixtures start at M41's owned boundaries; they do not certify the earlier full journeys.
use super::*;
use crate::durability::quest_state::{
    QuestCause, QuestTransitionOutcome, QuestTransitionRequest, npc_program::NpcProgramRequest,
};
use crate::foundation::{CommandId, CommandRef};
use oteryn_gameplay_quests::quest::{
    QuestComparison, QuestEffect, QuestEffectKind, QuestStateCatalogue, QuestTrack,
    QuestTransition,
    npc_rules::{NpcRuleCatalog, NpcRuleTrigger},
};
use std::sync::Arc;

pub(super) const STAG: &str = "oteryn:quest.the_order_of_the_stag_quest";
pub(super) const KILMARESH: &str = "oteryn:quest.kilmaresh_quest";
pub(super) const FAFNAR: &str = "oteryn:quest-progress/crystalserver/kilmaresh/thirteen/fafnar";
pub(super) const REMAINS: &str = "oteryn:quest-progress/crystalserver/kilmaresh/fourteen/remains";
pub(super) const HARTFORD: &str = "oteryn:npc.guard_captain_hartford";
pub(super) const ACCEPT: &str =
    "oteryn:quest-npc/the_order_of_the_stag/guard_captain_hartford/beaks-accept-advance";
pub(super) const REPORT: &str =
    "oteryn:quest-npc/the_order_of_the_stag/guard_captain_hartford/beaks-report-advance";
pub(super) const STAG_START: &str = "oteryn:quest-transition/m41-fixture/stag-hartford-ready";
pub(super) const STAG_READY: &str = "oteryn:quest-transition/m41-fixture/stag-final-ready";
pub(super) const KILMARESH_READY: &str =
    "oteryn:quest-transition/m41-fixture/kilmaresh-final-ready";

const BOUNDARY: &str = "oteryn:quest-progress/m41-fixture/boundary";
const BOUNDARY_QUEST: &str = "oteryn:quest.m41_fixture_boundary";

fn saved_stages(key: &str) -> TestResult<(&'static str, &'static [(&'static str, i64)])> {
    Ok(match key {
        STAG_START => (STAG, &[(crate::durability::stag_beaks::STAGE, 5)]),
        STAG_READY => (STAG, &[(crate::durability::stag_beaks::STAGE, 12)]),
        // Global spoiler 88780/1199254 requires the three hand-ins.
        KILMARESH_READY => (
            KILMARESH,
            &[
                (FAFNAR, 301),
                (
                    "oteryn:quest-progress/crystalserver/kilmaresh/thirteen/lyre",
                    4,
                ),
                (
                    "oteryn:quest-progress/crystalserver/kilmaresh/thirteen/presente",
                    3,
                ),
            ],
        ),
        _ => return Err("M41 fixture boundary".into()),
    })
}

pub(super) fn catalogue() -> TestResult<Arc<QuestStateCatalogue>> {
    let source = NpcRuleCatalog::runtime().map_err(debug)?;
    let mut tracks = Vec::new();
    let mut transitions = Vec::new();
    for quest in [STAG, KILMARESH] {
        let p = source.program(quest).ok_or("M41 actual source programme")?;
        tracks.extend(p.document.tracks.iter().map(|t| QuestTrack {
            key: t.key.clone(),
            quest: t.quest.clone(),
            initial: t.initial,
            min: t.min,
            max: t.max,
        }));
        let digest = p
            .digest
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect::<String>();
        transitions.push(QuestTransition {
            key: format!("oteryn:quest-npc-pin/{digest}"),
            quest: quest.into(),
            effects: p
                .document
                .tracks
                .iter()
                .map(|t| QuestEffect {
                    track: t.key.clone(),
                    from: QuestComparison::Any,
                    effect: QuestEffectKind::Computed,
                })
                .collect(),
            completes: false,
            experience: None,
            world_change: None,
        });
    }
    // World callbacks own the real stages, so a generic writer cannot seed them. Each
    // boundary commits on this fixture track; `ready` then restores the saved stages.
    tracks.push(QuestTrack {
        key: BOUNDARY.into(),
        quest: BOUNDARY_QUEST.into(),
        initial: 0,
        min: 0,
        max: 3,
    });
    for (stage, key) in [(1, STAG_START), (2, STAG_READY), (3, KILMARESH_READY)] {
        transitions.push(QuestTransition {
            key: key.into(),
            quest: BOUNDARY_QUEST.into(),
            effects: vec![QuestEffect {
                track: BOUNDARY.into(),
                from: QuestComparison::Any,
                effect: QuestEffectKind::Set(stage),
            }],
            completes: false,
            experience: None,
            world_change: None,
        });
    }
    Ok(Arc::new(
        QuestStateCatalogue::new("content-1", tracks, transitions).map_err(debug)?,
    ))
}

#[allow(
    clippy::too_many_arguments,
    reason = "fixture keeps every NPC request and authority input independently mutable"
)]
pub(super) async fn npc(
    owner: &crate::gameplay_transport::ComposedFreshAdmission<'_, '_, '_>,
    native: &crate::content::native_gameplay::NativeGameplayState,
    catalogue: Arc<QuestStateCatalogue>,
    revision: u64,
    command: u64,
    npc: &str,
    message: &str,
    topic: i32,
    key: &str,
) -> TestResult<crate::durability::quest_state::npc_program::NpcProgramCommit> {
    let permit = owner
        .optional_spell_lane_permit()
        .await
        .ok_or("M41 NPC item lane")?;
    // This transport fixture publishes session 50 and lease generation 2.
    // Resolve live authority independently; only the semantic cursor may be retained for replay.
    let session = crate::foundation::GameSessionId::decode(&id(50)).map_err(debug)?;
    let mut fence = owner
        .current_quest_fence(session)
        .await
        .map_err(|_| "M41 current quest fence")?
        .ok_or("M41 active quest session")?;
    fence.expected_character_revision =
        crate::domain::CharacterRevision::new(revision).map_err(debug)?;
    owner
        .root
        .commit_character_npc_program(
            owner.character,
            owner.holder,
            &permit,
            fence,
            NpcProgramRequest {
                command: CommandRef::new(
                    fence.game_session_id,
                    CommandId::new(command).map_err(debug)?,
                ),
                npc: npc.into(),
                trigger: NpcRuleTrigger::Say,
                message: message.into(),
                topic,
                transition_key: key.into(),
            },
            catalogue,
            &crate::gameplay_transport::item_ref_admission::NativeItemWeights(native),
            &owner.premium_coordinator,
        )
        .await
        .map_err(debug)
}

pub(super) async fn ready(
    h: &Harness,
    owner: &crate::gameplay_transport::ComposedFreshAdmission<'_, '_, '_>,
    catalogue: Arc<QuestStateCatalogue>,
    revision: u64,
    command: u64,
    key: &str,
) -> TestResult {
    // This transport fixture publishes session 50 and lease generation 2.
    // Resolve live authority independently; only the semantic cursor may be retained for replay.
    let session = crate::foundation::GameSessionId::decode(&id(50)).map_err(debug)?;
    let mut fence = owner
        .current_quest_fence(session)
        .await
        .map_err(|_| "M41 current quest fence")?
        .ok_or("M41 active quest session")?;
    fence.expected_character_revision =
        crate::domain::CharacterRevision::new(revision).map_err(debug)?;
    let outcome = owner
        .root
        .commit_character_quest_transition(
            owner.character,
            owner.holder,
            fence,
            QuestTransitionRequest {
                transition_key: key.into(),
                cause: QuestCause::Command(CommandRef::new(
                    fence.game_session_id,
                    CommandId::new(command).map_err(debug)?,
                )),
            },
            catalogue,
        )
        .await
        .map_err(debug)?;
    assert!(
        matches!(outcome, QuestTransitionOutcome::Committed(_)),
        "{outcome:?}"
    );
    let (quest, stages) = saved_stages(key)?;
    let mut save = h.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role=replica")
        .execute(&mut *save)
        .await?;
    for (track, value) in stages {
        let saved = sqlx::query("INSERT INTO game_character_quest_tracks(character_id,track_key,quest_key,value,committed_character_revision) SELECT character_id,$2,$3,$4,character_revision FROM game_character_roots WHERE character_id=encode($1,'hex')::uuid ON CONFLICT(character_id,track_key) DO UPDATE SET value=EXCLUDED.value,committed_character_revision=EXCLUDED.committed_character_revision WHERE game_character_quest_tracks.quest_key=EXCLUDED.quest_key")
            .bind(id(41).as_slice())
            .bind(track)
            .bind(quest)
            .bind(value)
            .execute(&mut *save)
            .await?;
        assert_eq!(saved.rows_affected(), 1);
    }
    save.commit().await?;
    Ok(())
}
