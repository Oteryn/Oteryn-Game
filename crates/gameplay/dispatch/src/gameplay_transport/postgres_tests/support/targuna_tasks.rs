use super::{TestResult, id};
use crate::durability::{
    quest_state::{QuestCause, QuestTransitionOutcome, QuestTransitionRequest},
    quest_world_callback::QuestWorldContext,
};
use crate::foundation::{CommandId, CommandRef};
use crate::gameplay_transport::{ComposedFreshAdmission, connection::AdmittedSession};
use oteryn_gameplay_quests::quest::{
    committed_actions::{CommittedAction, bindings},
    loader,
};

pub(super) async fn start(
    pool: &sqlx::PgPool,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
) -> TestResult {
    owner.admit_progression_session(admitted).await;
    let fence = owner
        .current_quest_fence_durable(admitted.game_session_id)
        .await?
        .ok_or("quest fence")?;
    let revision: String = sqlx::query_scalar("SELECT content_revision FROM game_character_progression_state WHERE character_id=encode($1,'hex')::uuid")
        .bind(fence.character_id.as_bytes().as_slice()).fetch_one(pool).await?;
    let state = loader::load_embedded_quest_state(&revision).map_err(|e| format!("{e:?}"))?;
    let (content_revision, placement_context): (String, Vec<u8>) = sqlx::query_as(
        "SELECT 'sha256:'||encode(server_artifact_digest,'hex'),frame_binding_digest FROM game_content_activations
         WHERE world_id=encode($1,'hex')::uuid AND channel_id=encode($2,'hex')::uuid ORDER BY activation_sequence DESC LIMIT 1",
    )
    .bind(owner.world_id.as_bytes().as_slice()).bind(owner.channel_id.as_bytes().as_slice()).fetch_one(pool).await?;
    let reset_epoch = owner
        .root
        .active_world_reset_epoch(owner.world_id)
        .await?
        .unwrap_or(0);
    let permit = owner.optional_spell_lane_permit().await.ok_or("lane")?;
    let outcome = owner
        .root
        .commit_character_world_callback(
            owner.character,
            owner.holder,
            fence,
            QuestTransitionRequest {
                transition_key: "oteryn:quest-callback/targuna-main-continent".into(),
                cause: QuestCause::Step(CommandRef::new(
                    admitted.game_session_id,
                    CommandId::new(900_000).map_err(|e| format!("{e:?}"))?,
                )),
            },
            std::sync::Arc::new(state.catalogue().clone()),
            &permit,
            QuestWorldContext {
                map_revision: content_revision.clone(),
                content_revision,
                placement_context,
                reset_epoch,
                actor_placement: admitted.runtime_actor.ok_or("actor")?.placement_identity(),
                movement_revision: 1,
                party: vec![],
            },
            owner
                .active_generation
                .and_then(|generation| generation.native_gameplay()),
        )
        .await
        .map_err(|e| format!("{e:?}"))?;
    assert!(
        matches!(outcome, QuestTransitionOutcome::Committed(_)),
        "{outcome:?}"
    );
    Ok(())
}

pub(super) async fn assert_task(
    pool: &sqlx::PgPool,
    action: CommittedAction,
    committed_command: Option<u64>,
) -> TestResult {
    let binding = &bindings(action)[0];
    let value: i64 = sqlx::query_scalar("SELECT value FROM game_character_quest_tracks WHERE character_id=encode($1,'hex')::uuid AND track_key=$2")
        .bind(id(41).as_slice()).bind(binding.track).fetch_one(pool).await?;
    let receipts: Vec<String> = sqlx::query_scalar("SELECT cause_ordinal::text FROM game_character_quest_receipts WHERE character_id=encode($1,'hex')::uuid AND transition_key=$2 LIMIT 2")
        .bind(id(41).as_slice()).bind(binding.transition).fetch_all(pool).await?;
    assert_eq!(
        value,
        if committed_command.is_some() {
            binding.after
        } else {
            binding.before
        },
        "{}",
        binding.track
    );
    assert_eq!(
        receipts,
        committed_command
            .map(|command| command.to_string())
            .into_iter()
            .collect::<Vec<_>>()
    );
    Ok(())
}
