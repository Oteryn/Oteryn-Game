//! Core part of `gameplay_transport::connection::routing`, moved unchanged from `oteryn-gameplay-dispatch`.

pub mod receipt;

use super::AccountAchievementsReply;
use super::AttackIntentDisposition;
use super::ChatIntentResult;
use super::ContainerViewOutcome;
use super::HighscoresReply;
use super::ItemLookSelection;
use super::ItemLookTarget;
use super::ItemMoveOutcome;
use super::ItemViewDelta;
use super::LogoutResult;
use super::LookReply;
use super::NpcIntentDisposition;
use super::NpcUpdate;
use super::OpenDecision;
use super::QuestLogDomain;
use super::SpellCastOutcome;
use super::StepOutcome;
use super::UseOutcome;

pub enum Dispatch {
    /// Incomplete command execution must pass through the shared sequenced exit.
    Retry(crate::gameplay_transport::HolderBusy),
    Interrupted(crate::gameplay_transport::WriteState),
    /// A complete command result with no subsequent mechanic-specific effects.
    Reply(crate::foundation::CommandStatus, Vec<u8>),
    /// A committed Deliver whose custody views must precede its acknowledgement.
    TaskBoardDelivery(Vec<u8>),
    /// A rule callback may acknowledge a committed release or close on uncertainty.
    ServerModal(crate::gameplay_transport::server_modal::ServerModalOutcome),
    Vip(Option<Vec<u8>>),
    /// STEP-PACE-WIRE-1: the step and its `step_wait_ms` pacing receipt (0: none).
    Step(StepOutcome, u32),
    Use(UseOutcome),
    Spell(SpellCastOutcome),
    ParameterSpell(SpellCastOutcome, Vec<u8>),
    Achievements(AccountAchievementsReply),
    CharacterInfo(crate::gameplay_transport::character_info::CharacterInfoReply),
    /// RANK-1 (HS-WIRE-1): command 14, a read of the session's World snapshots.
    Highscores(HighscoresReply),
    Guild(Vec<u8>),
    Timed(Vec<u8>, Vec<ItemViewDelta>),
    Appearance(Option<oteryn_protocol_oteryn::appearance::ChangeResult>),
    Training(oteryn_protocol_oteryn::loop_training::TrainingResult),
    /// ITEM-VIEW-1b: `USE` with an item target; the domain 11 delta follows the result.
    UseItem(OpenDecision, Option<ItemViewDelta>),
    /// BAGS-WIRE-1: command 21; the domain 14 delta follows the result.
    ContainerView(ContainerViewOutcome, Option<ItemViewDelta>),
    ContainerPage(
        oteryn_protocol_oteryn::container_tree::ContainerPage,
        ItemViewDelta,
    ),
    ContainerSort(Vec<ItemViewDelta>),
    CarriedBatch(oteryn_protocol_oteryn::container_batch::Reply),
    /// ITEM-MOVE-1: command 9; the domain 11 and domain 9 deltas follow the result.
    /// PARITY-REFUSAL-DETAIL-1: the refusal detail a folded outcome hides, if any.
    ItemMove(
        ItemMoveOutcome,
        Vec<ItemViewDelta>,
        Option<oteryn_protocol_oteryn::refusal_detail::RefusalDetail>,
    ),
    Depot(oteryn_protocol_oteryn::depot::DepotReply),
    Stash(oteryn_protocol_oteryn::stash::StashReply),
    /// QUEST-LOG-WIRE-1: an accepted command 22; the domain 16 delta follows the result.
    QuestLog(QuestLogDomain),
    Look(LookReply, ItemLookSelection, Option<ItemLookTarget>),
    /// ATTACK-1b: commands 11 and 12; the domain 10 delta follows the result.
    Attack(AttackIntentDisposition),
    /// CHAT-WIRE-1: command 13; lines reach the hearers' domain 12 on their own ticks.
    Chat(ChatIntentResult, Option<SpellCastOutcome>),
    /// NPC-CMD-1a: commands 7 and 8; the domain 7 payload follows the result.
    Npc(NpcIntentDisposition, NpcUpdate, bool),
    /// NPC-TRADE-2: the result, the domain 9 deltas of a committed trade, then the domain
    /// 7 and 8 payloads.
    NpcTrade(NpcIntentDisposition, NpcUpdate, Vec<ItemViewDelta>),
    /// NPC-TRADE-SELLALL-1: command 97; the domain 9 deltas of a committed sell-all, then the
    /// domain 7 and 8 payloads, follow the result.
    NpcShop(
        crate::foundation::CommandStatus,
        Vec<u8>,
        NpcUpdate,
        Vec<ItemViewDelta>,
    ),
    /// LOGOUT-WIRE-1: command 23; `ACCEPTED` ends the connection after the result.
    Logout(LogoutResult),
    NoLogout,
    House(Option<Vec<u8>>),
    Unregistered,
}

impl Dispatch {
    pub fn logout(
        reply: super::LogoutReply,
        original: crate::gameplay_transport::PendingCommand,
    ) -> Self {
        match reply {
            super::LogoutReply::NoLogout => Self::NoLogout,
            super::LogoutReply::Result(result) => Self::Logout(result),
            super::LogoutReply::Unknown => Self::Interrupted(
                crate::gameplay_transport::WriteState::IssuedUnknown(original),
            ),
        }
    }
}
