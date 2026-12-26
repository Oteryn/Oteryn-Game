//! Core part of `gameplay_transport::npc_command::catalogue`, moved unchanged from `oteryn-gameplay-dispatch-npc`.

pub mod teleport;

use super::*;
use crate::domain::CharacterId;
use crate::durability::quest_state::npc_program::NpcProgramRequest;
use std::sync::Arc;

#[derive(Clone, Copy)]
pub struct DialogueDamage {
    pub amount: u32,
    pub tutorial_hint: Option<u8>,
    pub fence: crate::durability::item_transfer::CurrentCharacterItemFence,
}

pub type Context = (u64, u64, String);

#[derive(Clone, PartialEq, Eq)]
pub struct Conversation {
    pub context: Context,
    pub actor: ExactActorRef,
    pub npc: EntityRef,
    pub npc_actor: ExactActorRef,
    pub topic: i32,
}

#[derive(Clone)]
pub enum Pending {
    Topic(Conversation),
    Commit {
        character: CharacterId,
        request: NpcProgramRequest,
        intent: NpcTalkIntent,
        next: Box<Conversation>,
        fallback_lines: Vec<String>,
        teleport: bool,
        damage: Option<DialogueDamage>,
        supersedes_topic: bool,
    },
}

pub(super) fn retire_for_quest_dialogue(state: &mut SessionNpc, context: &Context) {
    if matches!(&state.catalogue, Some(Pending::Topic(topic)) if &topic.context == context) {
        state.catalogue = None;
    }
}

#[derive(Clone)]
pub struct DelayedEnd {
    pub npc_actor: ExactActorRef,
    pub generation: u64,
    pub deadline: std::time::Instant,
}

pub(super) fn follow_end(
    conversations: &NpcConversations,
    chat: &ChatRuntime,
    session: GameSessionId,
) {
    let generation = chat.npc_conversation_generation(session);
    let engaged = chat.engaged(session);
    let due = {
        let Ok(mut sessions) = conversations.sessions.lock() else {
            return;
        };
        let Some(state) = sessions.get_mut(&session) else {
            return;
        };
        let Some(end) = &state.delayed_end else {
            return;
        };
        if generation != Some(end.generation) || engaged != Some(end.npc_actor) {
            state.delayed_end = None;
            return;
        }
        if std::time::Instant::now() < end.deadline {
            return;
        }
        state.delayed_end.take()
    };
    if let Some(end) = due
        && chat.npc_conversation_generation(session) == Some(end.generation)
    {
        chat.end_engagement(session, end.npc_actor);
    }
}

// Test-only observation of the topic produced by the normal command path.
#[cfg(any(test, feature = "test-support"))]
impl NpcConversations {
    pub fn catalogue_topic_for_test(&self, session: GameSessionId) -> Option<i32> {
        match &self.sessions.lock().ok()?.get(&session)?.catalogue {
            Some(Pending::Topic(conversation)) => Some(conversation.topic),
            _ => None,
        }
    }
}
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DialogueRoutes<'a> {
    pub gnomally: &'a str,
    pub rapanaio: &'a str,
    pub scutty: &'a str,
    pub in_service_of_yalahar_quest: &'a str,
    pub the_ape_city_quest: &'a str,
    pub the_hunt_for_the_sea_serpent: &'a str,
    pub the_paradox_tower_quest: &'a str,
    pub wrath_of_the_emperor_quest: &'a str,
    pub pemaret: &'a str,
    pub tereban: &'a str,
    pub renown_topic: i32,
}

// Invalid embedded content is a build defect.
#[allow(clippy::expect_used)]
pub static DIALOGUE_ROUTES: std::sync::LazyLock<DialogueRoutes<'static>> =
    std::sync::LazyLock::new(|| {
        serde_json::from_str(include_str!(
            "../../../../../../content/npcs/catalogue-routing.json"
        ))
        .expect("invalid catalogue-routing content")
    });

#[test]
fn loads_dialogue_routes() {
    assert!(DIALOGUE_ROUTES.rapanaio != DIALOGUE_ROUTES.scutty);
}
