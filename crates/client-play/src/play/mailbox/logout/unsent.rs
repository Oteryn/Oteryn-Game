//! A command the session never answered hands its panel back. The matches over the commands
//! have no wildcard, so a new command must say here what waits for it.
use crate::combat_input::{ChatCompletion, PlayCommand};
use crate::play::{Outbox, mailbox::Mailbox, mailbox::lock};
use oteryn_client_runtime::{guild::GuildCommand, market::MarketCommand};
use oteryn_session::ChatIntent;
use std::time::Instant;

mod features;
mod mechanics;
pub(super) use features::drop_waiting_clicks;

/// What is certain about a command without an answer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::play) enum Fate {
    /// No byte of it left the client.
    NotSent,
    /// The server may have applied it, so it is never sent again by itself.
    Unknown,
}

impl Fate {
    pub(in crate::play) fn text(self) -> &'static str {
        match self {
            Self::NotSent => tr!("Not sent. Try again."),
            Self::Unknown => tr!("Outcome unknown. Refresh to check."),
        }
    }
}

/// A request marker of a panel.
trait Pending {
    /// Clears the marker and says whether a request was open.
    fn clear(&mut self) -> bool;
}

impl Pending for bool {
    fn clear(&mut self) -> bool {
        std::mem::take(self)
    }
}

impl<T> Pending for Option<T> {
    fn clear(&mut self) -> bool {
        self.take().is_some()
    }
}

/// The feedback line of a panel.
trait Note {
    fn note(&mut self, text: &'static str);
}

impl Note for &'static str {
    fn note(&mut self, text: &'static str) {
        *self = text;
    }
}

impl Note for String {
    fn note(&mut self, text: &'static str) {
        *self = text.into();
    }
}

impl<T: From<&'static str>> Note for Option<T> {
    fn note(&mut self, text: &'static str) {
        *self = Some(text.into());
    }
}

/// Frees one panel. A panel that waits for nothing keeps its own text.
fn settle(pending: &mut impl Pending, note: &mut impl Note, text: &'static str) -> bool {
    let open = pending.clear();
    if open {
        note.note(text);
    }
    open
}

impl Outbox {
    /// The logout fence stopped this command. `sent` is false only when nothing was written.
    pub(in crate::play) fn settle_interrupted(&self, command: PlayCommand, sent: bool) {
        let fate = if sent { Fate::Unknown } else { Fate::NotSent };
        lock(&self.0).settle_unsent(command, fate);
    }
}

impl Mailbox {
    /// Settles a command that a scope change dropped. The destination repeats the own-character
    /// reads from their open markers, so those stay for it.
    pub(in crate::play) fn settle_retired_scope(&mut self, command: PlayCommand) {
        use crate::play::feature_0199_cyclopedia_character::input::is_cyclopedia_command;
        match &command {
            PlayCommand::HudStamina(_) => {}
            PlayCommand::Feature(feature) if is_cyclopedia_command(feature) => {}
            // `pending` is already the gate of the destination, not this request.
            PlayCommand::WorldContext(_) if self.scope_pending => {}
            _ => self.settle_unsent(command, Fate::NotSent),
        }
    }

    pub(in crate::play) fn settle_unsent(&mut self, command: PlayCommand, fate: Fate) {
        let text = fate.text();
        // The server left it without an answer and play goes on. A read that repeats itself at
        // once would keep the player's own commands waiting for its next deadline.
        let unanswered = fate == Fate::Unknown && !self.logout_pending();
        match command {
            PlayCommand::Feature(command) => {
                features::settle_feature(self, &command, text, unanswered);
            }
            PlayCommand::ServerMechanic(command) => {
                mechanics::settle_mechanic(self, &command, text, unanswered);
            }
            PlayCommand::HudStamina(id) => self.hud_resource.stamina_dropped(id),
            PlayCommand::SkillsCombat(tab) => self.hud_resource.combat_dropped(tab),
            PlayCommand::Depot(..) => {
                settle(&mut self.depot.pending, &mut self.depot.feedback, text);
            }
            PlayCommand::DepotContainer(handle) => {
                settle(&mut self.depot.pending, &mut self.depot.feedback, text);
                let forge = &mut self.item_forge;
                if forge.preview.navigation == Some(handle.get()) {
                    settle(&mut forge.preview.navigation, &mut forge.feedback, text);
                }
            }
            PlayCommand::Animus(_) => {
                settle(&mut self.animus.pending, &mut self.animus.error, text);
            }
            PlayCommand::QuestLog(_) => {
                self.quest_pending = false;
                self.quest_automatic_pending = false;
                self.quest.request_busy = false;
                self.quest_legacy_lookup = None;
                self.quest.pending_query = None;
                self.quest.pending_missions = None;
                self.quest.mission_removals.clear();
                self.quest.clear_wishes();
                self.quest.tracker.command_dropped();
            }
            PlayCommand::Exiva(_) => {
                self.exiva.dropped(text);
            }
            PlayCommand::Prey(_) => {
                settle(&mut self.prey.pending, &mut self.prey.feedback, text);
            }
            PlayCommand::LoyaltySkills(_) => {
                let panel = &mut self.loyalty_skills;
                settle(&mut panel.pending, &mut panel.error, text);
            }
            PlayCommand::Wheel(_) => {
                settle(&mut self.wheel.pending, &mut self.wheel.feedback, text);
            }
            PlayCommand::TargetWalk(_) => {
                let walk = &mut self.target_walk;
                // Without its answer the walk is over: no retry may start it again later.
                oteryn_client_ui::target_move::cancel(walk);
                settle(&mut walk.pending, &mut walk.feedback, text);
            }
            PlayCommand::ContainerView(intent) => self.containers.dropped(intent, text),
            PlayCommand::WorldContext(_) => {
                if std::mem::take(&mut self.world_context.pending) {
                    self.world_context.set_feedback(text.into(), Instant::now());
                }
                if fate == Fate::Unknown {
                    // The use may have started an item cooldown.
                    self.bar_actions.item_cooldowns.clear();
                }
            }
            PlayCommand::Battle(_) => {
                self.battle.forget_requests();
                let expert = &mut self.properties.pvp_expert;
                if !expert.pending && expert.feedback == tr!("Waiting for the server") {
                    expert.feedback.clear();
                }
            }
            PlayCommand::TaskBoard(_) => features::settle_task_board(self, text),
            #[cfg(any(test, feature = "test-support", bevy_shell))]
            PlayCommand::StashPrices { row, serial } => {
                if self.stash_price_serial == serial && self.stash_price == Some((row, None)) {
                    self.stash_price = None;
                }
            }
            PlayCommand::NpcTalk(_) => {
                settle(
                    &mut self.dialogue.pending,
                    &mut self.dialogue.feedback,
                    text,
                );
            }
            PlayCommand::NpcTrade(command) => self.settle_npc_shop(command.request_id, text),
            PlayCommand::NpcShop(command) => self.settle_npc_shop(command.request_id, text),
            PlayCommand::PlayerTyping(_) => self.player_typing.request_dropped(),
            PlayCommand::DailyReward(_) => {
                let panel = &mut self.daily_reward;
                settle(&mut panel.pending, &mut panel.feedback, text);
            }
            PlayCommand::BossRewards(_) => {
                let panel = &mut self.boss_rewards;
                settle(&mut panel.pending, &mut panel.feedback, text);
            }
            PlayCommand::PlayerTrade(_) => {
                let panel = &mut self.player_trade;
                settle(&mut panel.pending, &mut panel.feedback, text);
            }
            PlayCommand::Vip(_) => {
                settle(&mut self.vip.pending, &mut self.vip.feedback, text);
            }
            PlayCommand::Guild(command) => self.settle_guild(&command, text, unanswered),
            PlayCommand::Hireling(_) => {
                settle(
                    &mut self.hireling.pending,
                    &mut self.hireling.feedback,
                    text,
                );
            }
            PlayCommand::Market(command) => self.settle_market(&command, text),
            PlayCommand::ChatPublic(intent) | PlayCommand::MovementSpeech(intent) => {
                self.settle_chat(&intent, None, text);
            }
            PlayCommand::ChatComposer(intent, completion) => {
                self.settle_chat(&intent, Some(&completion), text);
            }
            PlayCommand::ChatGuildGuest { completion, .. } => {
                self.settle_chat_line(completion.as_ref(), text);
            }
            PlayCommand::Combat(command) => self.battle.answered(command, false),
            PlayCommand::StopAttacking(_) => {
                self.battle
                    .answered(crate::combat_input::CombatCommand::Stop, false);
            }
            // No panel waits for an answer to these.
            PlayCommand::BarCast(..) | PlayCommand::ChatClearOldest => {}
            // The registry settles its own entries, and the logout settles itself.
            PlayCommand::RegisteredExchange { .. } | PlayCommand::Logout => {}
            #[cfg(all(any(test, feature = "test-support"), bevy_shell))]
            PlayCommand::ProficiencySubmission(_) => {}
        }
    }

    fn settle_npc_shop(&mut self, request_id: u64, text: &'static str) {
        if self.npc_shop.request_id == Some(request_id) {
            self.npc_shop.finish_request();
            self.npc_shop.live.feedback = text.into();
        }
    }

    fn settle_guild(&mut self, command: &GuildCommand, text: &'static str, unanswered: bool) {
        match command {
            GuildCommand::GuestRooms if unanswered => {
                oteryn_client_ui::chat_guild_guest::rooms_result(
                    &mut self.chat.console,
                    None,
                    Instant::now(),
                );
            }
            GuildCommand::GuestRooms => self.chat.console.guests.refresh(),
            GuildCommand::SetMessage(_) if std::mem::take(&mut self.guild.messaging) => {
                settle(&mut self.guild.pending, &mut self.guild.feedback, text);
            }
            GuildCommand::SetMessage(_) => {
                settle(&mut self.chat.pending, &mut self.chat.feedback, text);
            }
            // The own guild is read again with every membership change.
            GuildCommand::ChatOwn => {}
            GuildCommand::Intent(_)
            | GuildCommand::Query(_)
            | GuildCommand::Activity(_)
            | GuildCommand::GuestEdit { .. } => {
                settle(&mut self.guild.pending, &mut self.guild.feedback, text);
            }
        }
    }

    fn settle_market(&mut self, command: &MarketCommand, text: &'static str) {
        if self.market.pending.as_ref() == Some(command) {
            settle(&mut self.market.pending, &mut self.market.feedback, text);
            let inspection = &mut self.discovery.inspection;
            if command.0.action == 2
                && inspection.catalogue_market_requested == Some(command.0.definition)
            {
                settle(
                    &mut inspection.catalogue_market_requested,
                    &mut inspection.feedback,
                    text,
                );
            }
        }
    }

    fn settle_chat_line(&mut self, completion: Option<&ChatCompletion>, text: &'static str) {
        if let Some(completion) = completion {
            completion.finish(false);
        }
        settle(&mut self.chat.pending, &mut self.chat.feedback, text);
    }

    fn settle_chat(
        &mut self,
        intent: &ChatIntent,
        completion: Option<&ChatCompletion>,
        text: &'static str,
    ) {
        self.settle_chat_line(completion, text);
        match intent {
            ChatIntent::Say { .. }
            | ChatIntent::Private { .. }
            | ChatIntent::Room { .. }
            | ChatIntent::Guild { .. } => {
                let panel = &mut self.chat_public;
                settle(&mut panel.pending, &mut panel.feedback, text);
            }
            ChatIntent::OpenRoom(_) | ChatIntent::CloseRoom(_) => {
                let panel = &mut self.chat_public;
                if settle(&mut panel.pending, &mut panel.feedback, text) {
                    self.chat.console.focus = None;
                    self.chat.feedback = Some(text.into());
                }
            }
            ChatIntent::Party { .. } => {
                let panel = &mut self.chat_party_room;
                settle(&mut panel.pending, &mut panel.feedback, text);
            }
            ChatIntent::PrivateChannel(_) => {
                let panel = &mut self.chat_private;
                if settle(&mut panel.pending, &mut panel.feedback, text) {
                    panel.pending_intent = None;
                    self.chat.console.focus = None;
                }
            }
        }
    }
}
