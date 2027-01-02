//! Core part of `gameplay_transport::npc_command::endgame`, moved unchanged from `oteryn-gameplay-dispatch-npc`.

use super::*;
use crate::durability::character_progression::CurrentCharacterGameplayFence;
use crate::durability::quest_state::rotten_blood_access::RottenBloodAccessPayment;
use crate::durability::quest_state::soul_war::SoulWarCommand;
use crate::foundation::CommandRef;
use oteryn_gameplay_quests::quest::rotten_blood::CleanseMode;

pub type Context = (u64, u64, String);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Topic {
    SoulTask,
    RottenCleanse,
    ConfirmCleanse(CleanseMode),
    TorkadaTime,
    TorkadaMission,
    SacrificeQuest,
    SacrificeDetour,
    SacrificeConfirm,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mutation {
    Soul(SoulWarCommand),
    RottenCleanse(CleanseMode),
    RottenMission,
    RottenRestoreDoor,
    RottenAcknowledge,
    RottenPurchase,
}

#[derive(Clone)]
pub enum Pending {
    Topic {
        context: Context,
        npc: EntityRef,
        topic: Topic,
    },
    Commit {
        fence: CurrentCharacterGameplayFence,
        command: CommandRef,
        mutation: Mutation,
        intent: NpcTalkIntent,
        payment: Option<Box<RottenBloodAccessPayment>>,
        resume_topic: Option<(Context, EntityRef, Topic)>,
    },
}
