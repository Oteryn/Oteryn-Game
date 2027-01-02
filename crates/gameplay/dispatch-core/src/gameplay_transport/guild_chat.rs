//! Core part of `gameplay_transport::guild_chat`, moved unchanged from `oteryn-gameplay-dispatch`.

use super::chat_intent::host::AdmittedSession;
use crate::durability::item_transfer::CurrentCharacterItemFence;
use crate::foundation::GameSessionId;
use oteryn_protocol_oteryn::chat::guild_guest::CAPABILITY_CHAT_GUILD_GUEST_V1;
use std::collections::HashMap;
use std::sync::Mutex;
use std::sync::atomic::AtomicU64;
use std::sync::atomic::Ordering;
use std::time::Duration;
use std::time::Instant;

#[derive(Default)]
pub struct GuildChatRuntime {
    bindings: Mutex<HashMap<GameSessionId, GuildChatBinding>>,
    /// Aggregate only: no name, text, GuildId or CharacterId is logged.
    drops: AtomicU64,
}

pub struct GuildChatBinding {
    pub fence: CurrentCharacterItemFence,
    pub actor: crate::foundation::ExactActorRef,
    accepts_guests: bool,
    last_war_poll: Option<Instant>,
    /// A war notice that the client has, while its cursor is not known to be written.
    unacked_war_notice: Option<i64>,
}

impl GuildChatRuntime {
    pub fn forget(&self, session: GameSessionId) {
        if let Ok(mut bindings) = self.bindings.lock() {
            bindings.remove(&session);
        }
    }
    pub fn bind(&self, admitted: AdmittedSession) {
        if let (Some(fence), Some(actor)) = (admitted.item_fence, admitted.runtime_actor)
            && let Ok(mut bindings) = self.bindings.lock()
        {
            bindings.insert(
                admitted.game_session_id,
                GuildChatBinding {
                    fence,
                    actor,
                    last_war_poll: None,
                    unacked_war_notice: None,
                    accepts_guests: admitted
                        .continuity
                        .selected_capabilities
                        .contains(CAPABILITY_CHAT_GUILD_GUEST_V1),
                },
            );
        }
    }
    pub fn unacked_war_notice(&self, session: GameSessionId) -> Option<i64> {
        self.bindings.lock().ok()?.get(&session)?.unacked_war_notice
    }
    pub fn set_unacked_war_notice(&self, session: GameSessionId, notice: Option<i64>) {
        if let Ok(mut bindings) = self.bindings.lock()
            && let Some(binding) = bindings.get_mut(&session)
        {
            binding.unacked_war_notice = notice;
        }
    }
    pub fn negotiated(&self, session: GameSessionId) -> bool {
        self.bindings
            .lock()
            .is_ok_and(|bindings| bindings.contains_key(&session))
    }
    pub(super) fn guests_negotiated(&self, session: GameSessionId) -> bool {
        self.bindings.lock().is_ok_and(|bindings| {
            bindings
                .get(&session)
                .is_some_and(|binding| binding.accepts_guests)
        })
    }
    pub fn matches(&self, admitted: &AdmittedSession) -> bool {
        let (Some(fence), Some(actor)) = (admitted.item_fence, admitted.runtime_actor) else {
            return false;
        };
        fence.connection_generation.get() == admitted.continuity.connection_generation
            && self.bindings.lock().is_ok_and(|bindings| {
                bindings
                    .get(&admitted.game_session_id)
                    .is_some_and(|binding| binding.fence == fence && binding.actor == actor)
            })
    }
    pub fn poll_war_notices(&self, admitted: &AdmittedSession) -> bool {
        let Ok(mut bindings) = self.bindings.lock() else {
            return false;
        };
        let Some(binding) = bindings.get_mut(&admitted.game_session_id) else {
            return false;
        };
        if admitted.item_fence != Some(binding.fence)
            || admitted.runtime_actor != Some(binding.actor)
            || binding
                .last_war_poll
                .is_some_and(|last| last.elapsed() < Duration::from_secs(1))
        {
            return false;
        }
        binding.last_war_poll = Some(Instant::now());
        true
    }

    pub fn take_drops(&self) -> u64 {
        self.drops.swap(0, Ordering::Relaxed)
    }
    pub fn dropped(&self) {
        self.drops.fetch_add(1, Ordering::Relaxed);
    }
}
