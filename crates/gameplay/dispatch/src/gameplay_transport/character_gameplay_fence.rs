//! Current session and Character fence, shared by native gameplay consumers.
use super::*;
use crate::domain::CharacterId;
use crate::durability::character_progression::CurrentCharacterGameplayFence;

pub(super) async fn current(
    admission: &super::ComposedFreshAdmission<'_, '_, '_>,
    session_id: GameSessionId,
    reconnectable: bool,
) -> Option<CurrentCharacterGameplayFence> {
    current_once(admission, session_id, reconnectable)
        .await
        .ok()
        .flatten()
}

/// One durable read attempt with non-blocking holder acquisition. Callers retain a busy
/// error until their runtime guards are dropped, then retry without weakening fences.
pub(super) async fn current_once(
    admission: &super::ComposedFreshAdmission<'_, '_, '_>,
    session_id: GameSessionId,
    reconnectable: bool,
) -> Result<Option<CurrentCharacterGameplayFence>, crate::durability::DurabilityError> {
    let (session, _) = FreshAdmissionStore::from_root(admission.root.clone())
        .current_session_at(session_id)
        .await?;
    if session.session_state() != GameSessionState::Active
        && !(reconnectable && session.session_state() == GameSessionState::Reconnectable)
    {
        return Ok(None);
    }
    let Ok(character) = CharacterId::from_bytes(*session.commit().character_id().as_bytes()) else {
        return Ok(None);
    };
    let record = match admission
        .root
        .read_current_character(admission.character, character)
        .await
    {
        Ok(record) => record,
        Err(crate::durability::character_authority::CharacterAuthorityError::Unavailable(
            error,
        )) => {
            return Err(error);
        }
        Err(_) => return Ok(None),
    };
    Ok(Some(CurrentCharacterGameplayFence {
        character_id: character,
        game_session_id: session_id,
        connection_generation: session.current_connection_generation(),
        character_lease_generation: session.current_character_lease().generation(),
        runtime_scope: session.current_runtime_scope(),
        scope_ownership_generation: session.current_scope_generation(),
        expected_character_revision: record.revision,
    }))
}

/// Compare a sampled durable connection with the activity owner's local successor.
pub(super) fn current_activity_connection(
    admission: &ComposedFreshAdmission<'_, '_, '_>,
    actor: ExactActorRef,
    fence: &crate::durability::item_transfer::CurrentCharacterItemFence,
) -> bool {
    !matches!(
        actor.runtime_scope(),
        crate::foundation::RuntimeScopeRefV1::Instance { .. }
    ) || admission
        .activity_runtimes
        .connection(fence.game_session_id)
        .is_some_and(|admitted| {
            admitted.runtime_actor == Some(actor) && admitted.item_fence == Some(*fence)
        })
}
pub(super) async fn observe(
    admission: &ComposedFreshAdmission<'_, '_, '_>,
    session: GameSessionId,
    reconnectable: bool,
) -> Result<
    Option<crate::durability::character_progression::CurrentCharacterGameplayFence>,
    crate::durability::DurabilityError,
> {
    use crate::durability::character_authority::CharacterAuthorityError;
    match admission
        .root
        .observe_current_gameplay_fence(admission.character, session, reconnectable)
        .await
    {
        Ok(fence) => Ok(fence),
        Err(CharacterAuthorityError::Unavailable(error)) => Err(error),
        Err(_) => Ok(None),
    }
}

#[cfg(test)]
pub(in crate::gameplay_transport) mod test_pause {
    use std::sync::Arc;

    #[derive(Clone, Copy, Debug, Eq, PartialEq)]
    pub enum Read {
        Mount,
        Appearance,
        AppearanceReread,
        AppearanceCapture,
        AppearancePublication,
        Expert,
        ExpertCommand,
        Companion,
        CompanionReread,
    }

    #[derive(Default)]
    pub struct Pause {
        pub reached: tokio::sync::Notify,
        pub resume: tokio::sync::Notify,
        session: Option<crate::foundation::GameSessionId>,
        consumed: std::sync::atomic::AtomicBool,
    }

    impl Pause {
        pub fn for_session(session: crate::foundation::GameSessionId) -> Self {
            Self {
                session: Some(session),
                ..Self::default()
            }
        }
    }

    tokio::task_local! {
        pub static READ_PAUSE: (Read, Arc<Pause>);
    }

    pub async fn after_appearance_read(read: Read, session: crate::foundation::GameSessionId) {
        if let Ok(Some(pause)) = READ_PAUSE.try_with(|(wanted, pause)| {
            (*wanted == read
                && pause.session.is_none_or(|wanted| wanted == session)
                && (pause.session.is_none()
                    || !pause
                        .consumed
                        .swap(true, std::sync::atomic::Ordering::Relaxed)))
            .then(|| Arc::clone(pause))
        }) {
            pause.reached.notify_one();
            pause.resume.notified().await;
        }
    }

    pub async fn after_read(read: Read) {
        if let Ok(Some(pause)) =
            READ_PAUSE.try_with(|(wanted, pause)| (*wanted == read).then(|| Arc::clone(pause)))
        {
            pause.reached.notify_one();
            pause.resume.notified().await;
        }
    }
}
