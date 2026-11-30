//! Observation-only adaptation of the existing appearance owner to native House custody.
use super::*;
use crate::foundation::HouseHirelingEntity;

pub(in crate::gameplay_transport::appearance_change) async fn read_state(
    admission: &ComposedFreshAdmission<'_, '_, '_>,
    fence: CurrentCharacterGameplayFence,
    grant_keys: Vec<String>,
    in_house: bool,
) -> Result<Option<CurrentCharacterAppearance>, super::ReadFailure> {
    // Each owner attempts holder acquisition once. A caller may wait only after
    // returning from its projection attempt and releasing the runtime guards.
    let result = if in_house {
        admission
            .root
            .read_current_house_character_appearance_state(
                admission.character,
                admission.holder,
                fence,
                *admission.channel_id.as_bytes(),
                grant_keys,
            )
            .await
    } else {
            admission
                .root
                .read_current_character_appearance_state(
                    admission.character,
                    admission.holder,
                    fence,
                    grant_keys,
                )
                .await
    };
    match result {
        Err(AppearanceWriteError::Unavailable(crate::durability::DurabilityError::Database(
            crate::durability::SqlxFailureClass::RetryableStatement,
        ))) if in_house => {
            Err(super::ReadFailure::HouseAccessBusy)
        }
        Ok(state) => Ok(Some(state)),
        Err(
            AppearanceWriteError::Unavailable(error)
            | AppearanceWriteError::Fence(
                crate::durability::character_progression::CharacterProgressionError::Unavailable(
                    error,
                ),
            ),
        ) => Err(super::ReadFailure::Durable(error)),
        Err(AppearanceWriteError::Fence(
            crate::durability::character_progression::CharacterProgressionError::CharacterRevisionMismatch,
        )) => Err(super::ReadFailure::RevisionChanged),
        Err(AppearanceWriteError::Fence(
            crate::durability::character_progression::CharacterProgressionError::RespawnPending,
        )) => Err(super::ReadFailure::RespawnPending),
        Err(_) => Ok(None),
    }
}

pub(in crate::gameplay_transport::appearance_change) fn current_runtime_for_read(
    runtime: &ChannelRuntimeV1,
    actor: ExactActorRef,
    session: GameSessionId,
    fence: &CurrentCharacterGameplayFence,
    content: &NativeCosmeticsView,
) -> bool {
    if runtime.binding().runtime_scope() == fence.runtime_scope {
        return current_runtime(runtime, actor, session, fence, content);
    }
    runtime
        .house_actor_state(actor, session)
        .is_ok_and(|state| {
            state.scope == fence.runtime_scope
                && state.generation == fence.scope_ownership_generation
                && state.lease.character_id().as_bytes() == fence.character_id.as_bytes()
                && state.lease.generation() == fence.character_lease_generation
        })
        && runtime
            .house_player_control_facts(actor, session)
            .is_ok_and(|facts| facts.control_loss.is_none())
        && runtime.content_pin().server_artifact_digest() == content.source_digest()
}

type ActorCensus = Vec<(ExactActorRef, Option<GameSessionId>)>;
pub(super) fn census(
    runtime: &ChannelRuntimeV1,
    observer: ExactActorRef,
    session: GameSessionId,
) -> Option<(ActorCensus, Vec<HouseHirelingEntity>)> {
    if runtime.house_actor_state(observer, session).is_ok() {
        let players = runtime
            .house_visible_players(observer, session)
            .ok()?
            .into_iter()
            .map(|entry| {
                let (session, _) = runtime.house_observer(entry.actor).ok()??;
                Some((entry.actor, Some(session)))
            })
            .collect::<Option<Vec<_>>>()?;
        Some((
            players,
            runtime.house_hireling_entities(observer, session).ok()?,
        ))
    } else {
        use crate::movement::interest::{VisibilityPosition, VisibilitySettings};
        let origin = runtime.read_actor_position(observer).ok()?.position();
        let origin = VisibilityPosition::new(origin.x, origin.y, origin.floor).ok()?;
        Some((
            runtime
                .positioned_melee_census()
                .ok()?
                .into_iter()
                .filter(|(_, position, _)| {
                    let position = position.position();
                    VisibilityPosition::new(position.x, position.y, position.floor)
                        .is_ok_and(|position| VisibilitySettings::REFERENCE.can_see(origin, position))
                })
                .map(|(actor, _, session)| (actor, session))
                .collect(),
            Vec::new(),
        ))
    }
}
