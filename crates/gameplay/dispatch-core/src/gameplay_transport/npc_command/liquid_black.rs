//! Core part of `gameplay_transport::npc_command::liquid_black`, moved unchanged from `oteryn-gameplay-dispatch-npc`.

use super::*;
use crate::domain::CharacterId;
use crate::durability::quest_state::QuestTransitionRequest;
use oteryn_gameplay_quests::quest::grave_danger as grave;
use oteryn_gameplay_quests::quest::liquid_black as quest;

pub type Context = (u64, u64, String);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Topic {
    Liquid(quest::Topic),
    Grave(grave::Topic),
}

#[derive(Clone, Copy)]
pub enum Reply {
    Liquid(quest::Reply),
    Grave(grave::Reply),
    GraveGreeting { started: bool },
}

impl Reply {
    pub fn lines(self) -> Option<&'static [String]> {
        match self {
            Self::Liquid(key) => quest::reply(key),
            Self::Grave(key) => grave::reply(key),
            Self::GraveGreeting { started } => grave::greeting(i64::from(started)),
        }
    }
}

#[derive(Clone)]
pub enum State {
    Topic {
        context: Context,
        npc: EntityRef,
        topic: Topic,
    },
    Commit {
        character: CharacterId,
        context: Context,
        request: QuestTransitionRequest,
        intent: NpcTalkIntent,
        reply: Option<Reply>,
        next_topic: Option<Topic>,
    },
}

impl State {
    pub fn topic(&self, current: &Context, actor: EntityRef) -> Option<Topic> {
        match self {
            Self::Topic {
                context,
                npc,
                topic,
            } if context == current && *npc == actor => Some(*topic),
            _ => None,
        }
    }
}
