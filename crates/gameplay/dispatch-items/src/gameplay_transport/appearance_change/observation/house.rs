//! Observation-only adaptation of the existing appearance owner to native House custody.

use crate::content::native_gameplay::NativeCosmeticsView;
use crate::durability::character_appearance::{AppearanceWriteError, CurrentCharacterAppearance};
use crate::durability::character_progression::CurrentCharacterGameplayFence;
use crate::foundation::{
    ChannelRuntimeV1, ExactActorRef, GameSessionId, HouseHirelingEntity, RuntimeScopeRefV1,
};
use crate::gameplay_transport::host::{ItemsHost, ItemsOwner};
use oteryn_gameplay_dispatch_core::gameplay_transport::appearance_change::current_runtime;

pub async fn read_state(
    admission: &ItemsOwner<'_, '_, '_, '_, impl ItemsHost>,
    fence: CurrentCharacterGameplayFence,
    grant_keys: Vec<String>,
) -> Result<
    Option<CurrentCharacterAppearance>,
    crate::gameplay_transport::appearance_change::observation::ReadFailure,
> {
    // Each owner attempts holder acquisition once. A caller may wait only after
    // returning from its projection attempt and releasing the runtime guards.
    let result = match fence.runtime_scope {
        RuntimeScopeRefV1::Channel { .. } => {
            admission
                .root
                .read_current_character_appearance_state(
                    admission.character,
                    admission.holder,
                    fence,
                    grant_keys,
                )
                .await
        }
        RuntimeScopeRefV1::Instance { .. } => {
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
        }
    };
    match result {
        Ok(state) => Ok(Some(state)),
        Err(error) => classify_read_error(error).map_or(Ok(None), Err),
    }
}

pub fn classify_read_error(
    error: AppearanceWriteError,
) -> Option<crate::gameplay_transport::appearance_change::observation::ReadFailure> {
    Some(match error {
        AppearanceWriteError::HouseAccessChanged => {
            #[cfg(any(test, feature = "test-support"))]
            let _ = crate::gameplay_transport::appearance_change::observation::APPEARANCE_HOUSE_READ_BUSY.try_with(|busy| busy.notify_one());
            super::ReadFailure::Changed {
                current_revision: None,
            }
        }
        AppearanceWriteError::ProjectionChanged { current_revision } => {
            super::ReadFailure::Changed { current_revision }
        }
        AppearanceWriteError::Unavailable(error)
        | AppearanceWriteError::Fence(
            crate::durability::character_progression::CharacterProgressionError::Unavailable(error),
        ) => crate::gameplay_transport::appearance_change::observation::ReadFailure::Durable(error),
        AppearanceWriteError::Fence(
            crate::durability::character_progression::CharacterProgressionError::RespawnPending,
        ) => crate::gameplay_transport::appearance_change::observation::ReadFailure::RespawnPending,
        _ => return None,
    })
}

/// Whether `fence` names a House. The runtime of a Channel or of an activity (a boss room)
/// is bound to the scope of its players; a House resident stays on the Channel's runtime.
pub fn names_house(runtime: &ChannelRuntimeV1, fence: &CurrentCharacterGameplayFence) -> bool {
    matches!(fence.runtime_scope, RuntimeScopeRefV1::Instance { .. })
        && fence.runtime_scope != runtime.binding().runtime_scope()
}

pub fn current_runtime_for_read(
    runtime: &ChannelRuntimeV1,
    actor: ExactActorRef,
    session: GameSessionId,
    fence: &CurrentCharacterGameplayFence,
    content: &NativeCosmeticsView,
) -> bool {
    if !names_house(runtime, fence) {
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

/// Creatures this many columns and rows from the observer are still looked at: a screen and the
/// steps an actor can take while the durable reads run.
pub const APPEARANCE_REACH: u16 = 64;

pub type ActorCensus = Vec<(ExactActorRef, Option<GameSessionId>)>;

pub fn census(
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
        let players = runtime.positioned_melee_player_census().ok()?;
        // An entity beyond this reach has left the observer's screen, like one that despawned.
        // A committed actor can still wait for its first entry: no creature is near it then.
        let creatures = runtime
            .read_actor_position(observer)
            .map(|at| {
                runtime
                    .visible_entities_near(at.position(), APPEARANCE_REACH)
                    .creatures
            })
            .unwrap_or_default();
        Some((
            players
                .into_iter()
                .map(|(actor, _, session)| (actor, Some(session)))
                .chain(creatures.into_iter().map(|entry| (entry.actor, None)))
                .collect(),
            Vec::new(),
        ))
    }
}
