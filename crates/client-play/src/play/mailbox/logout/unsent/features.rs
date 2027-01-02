//! The panels behind raw feature commands, one arm for each route.
use super::{Fate, settle};
use crate::play::{
    feature_0014_container_tree, feature_0039_timed_item,
    feature_0067_bestiary_charm_progression::input::catalogue::{
        animus_experience_dropped, index_dropped, key_ended,
    },
    feature_0115_mail,
    feature_0199_cyclopedia_character::{self, input::drop_queued_changes},
    feature_0605_actor_live_state,
    mailbox::Mailbox,
    session_loop::routes::{FeatureRoute, PropertyRoute},
};
use oteryn_client_runtime::{
    imbuement_details::COMMAND_TYPE_IMBUEMENT_PROTECTION,
    raw_feature::{CommandStatus, FeatureCommand},
};
use oteryn_client_ui::{item_inscription::Known, task_board::TaskBoardStatus};

/// Settles the `pending` marker and the `feedback` line of one panel.
macro_rules! panel {
    ($panel:expr, $text:ident) => {{
        let panel = &mut $panel;
        settle(&mut panel.pending, &mut panel.feedback, $text)
    }};
}

pub(super) fn settle_feature(
    mailbox: &mut Mailbox,
    command: &FeatureCommand,
    text: &'static str,
    unanswered: bool,
) {
    let route = FeatureRoute::of(command);
    match route {
        FeatureRoute::Property(route) => settle_property(mailbox, route, command, text, unanswered),
        FeatureRoute::Staff => {
            panel!(mailbox.properties.staff, text);
        }
        FeatureRoute::PageSeek => {
            feature_0014_container_tree::protocol::seek_dropped(mailbox, command);
        }
        FeatureRoute::Depot => {
            panel!(mailbox.depot, text);
        }
        FeatureRoute::Guide => {
            mailbox.notices.guide.pending = 0;
            mailbox.notices.guide.loading = false;
            mailbox.notices.guide.failed = true;
        }
        FeatureRoute::Cyclopedia => {
            feature_0199_cyclopedia_character::protocol::command_dropped(mailbox, command, text);
        }
        FeatureRoute::LiveStatus => {
            feature_0605_actor_live_state::protocol::query_dropped(mailbox, command);
        }
        FeatureRoute::Console => {
            let metadata = &mut mailbox.chat.console.metadata;
            if let Some(names) = metadata.pending.take() {
                metadata.finish_query(&names, false);
            }
        }
        FeatureRoute::Analyser => mailbox.analyser_requests_dropped(),
        FeatureRoute::PlayerTradeItems => mailbox.player_trade.items.pending = false,
        FeatureRoute::WorldEvent => {
            panel!(mailbox.world_event, text);
        }
        FeatureRoute::MarketDetails => settle_market_details(mailbox, command, text),
        FeatureRoute::MarketFunds => {
            let market = &mut mailbox.market;
            settle(&mut market.funds_pending, &mut market.funds_feedback, text);
        }
        FeatureRoute::TradeInspection => {
            mailbox.market.hand_pending = None;
            mailbox.market.describe_pending = None;
            mailbox.npc_shop.live.weight_pending = None;
            mailbox.item_names.pending = None;
        }
        FeatureRoute::Soulpit => {
            panel!(mailbox.task_board.fights, text);
        }
        FeatureRoute::TaskBoard => settle_task_board(mailbox, text),
        FeatureRoute::PvpExpert => {
            panel!(mailbox.properties.pvp_expert, text);
            let battle = &mut mailbox.battle;
            if !battle.pending && battle.feedback == Some(tr!("Waiting for the server")) {
                battle.feedback = None;
            }
        }
        FeatureRoute::Premium => mailbox.premium_game.pending = false,
        FeatureRoute::BossEncounter => {
            let of_screenshots = mailbox.boss_capture.query_dropped();
            let panel = &mut mailbox.boss_encounter;
            panel.pending_catalogue = None;
            panel.pending_kind = 0;
            if of_screenshots {
                panel.pending = false;
            } else {
                panel!(*panel, text);
            }
        }
        FeatureRoute::BossDifficulty => {
            panel!(mailbox.boss_difficulty, text);
        }
        FeatureRoute::WheelGems => {
            panel!(mailbox.wheel.gems, text);
            mailbox.wheel.gems.last_revision = None;
        }
        FeatureRoute::WheelDiagram => {
            panel!(mailbox.wheel.diagram, text);
            mailbox.wheel.diagram.last = None;
        }
        FeatureRoute::DailyBoost => {
            panel!(mailbox.daily_boost, text);
        }
        FeatureRoute::DailyRewardDetails => {
            let panel = &mut mailbox.daily_reward;
            if std::mem::take(&mut panel.details_pending) {
                // The wall waits for its details with the same marker as for a claim.
                panel.pending = false;
                if unanswered {
                    panel.feedback = Some(text);
                } else {
                    panel.details_attempted = false;
                }
            }
        }
        FeatureRoute::Arena => {
            if mailbox.arena.request_dropped() {
                mailbox.arena.feedback = Some(text);
            }
        }
        FeatureRoute::CyclopediaTracker => {
            let tracker = &mut mailbox.cyclopedia_tracker;
            if panel!(*tracker, text) {
                tracker.widget_feedback[usize::from(tracker.boss)] = Some(text);
            }
        }
        FeatureRoute::HirelingManagement => {
            panel!(mailbox.hireling_management, text);
            if std::mem::take(&mut mailbox.hireling_management_refresh_pending) && !unanswered {
                mailbox.hireling_management_refresh_queued = true;
            }
        }
        FeatureRoute::ConditionStatus => mailbox.condition_status.pending = false,
        FeatureRoute::MechanicsStatus => mailbox.mechanics_status.pending = false,
        FeatureRoute::RestStatus => mailbox.rest_status.pending = false,
        FeatureRoute::BattleInstinctStatus => mailbox.battle_instinct_status.pending = false,
        FeatureRoute::SkillProgress => mailbox.skill_progress.pending = false,
        FeatureRoute::PartyEffects => mailbox.party_effects.pending = false,
        FeatureRoute::PotionDurations => {
            let panel = &mut mailbox.potion_durations;
            settle(&mut panel.pending, &mut panel.error, text);
        }
        FeatureRoute::DeathProtection
        | FeatureRoute::DeathReport
        | FeatureRoute::DeathOccurrence => mailbox.death.query_dropped(route, unanswered),
        // The presses behind the read are the player's own and go on without it.
        FeatureRoute::ItemCooldowns if unanswered => {
            let bar = &mut mailbox.bar_actions;
            if let Some(read) = bar.item_cooldown_read.take() {
                bar.item_cooldown_rejected.extend(&read.definitions);
                if read.activate {
                    let message = tr!("Item cooldown query was not answered. No action sent.");
                    bar.parameter_feedback = Some((message.into(), std::time::Instant::now()));
                    mailbox.spell_bar.feedback = message.into();
                }
            }
        }
        FeatureRoute::ItemCooldowns => {
            mailbox.bar_actions.item_cooldown_read = None;
            mailbox.bar_actions.deferred_presses.clear();
        }
        FeatureRoute::Sanctions => {
            panel!(mailbox.sanctions, text);
        }
        FeatureRoute::Mount => mailbox.mount_pending = None,
        FeatureRoute::TutorialVocation => {
            panel!(mailbox.tutorial_vocation, text);
            mailbox.tutorial_vocation.submitting = false;
        }
        FeatureRoute::Familiar => mailbox.familiar_appearance.request_dropped(text),
        FeatureRoute::ImbueAffordability => {
            imbue_details_dropped(mailbox, command, text, unanswered);
        }
        FeatureRoute::StashRow => {
            panel!(mailbox.stash, text);
            mailbox.stash.row_action = None;
        }
        FeatureRoute::StashContainer => {
            panel!(mailbox.stash, text);
            mailbox.stash.container_stow = Default::default();
        }
        FeatureRoute::QuickLootDestinations => {
            panel!(mailbox.discovery.loot, text);
        }
        FeatureRoute::AnimusExperience => {
            settle(&mut mailbox.animus.pending, &mut mailbox.animus.error, text);
        }
        FeatureRoute::BestiaryAnimusExperience => {
            let panel = &mut mailbox.properties.charm_progression;
            animus_experience_dropped(panel, command);
        }
        FeatureRoute::RaidWarnings => {
            let warnings = &mut mailbox.properties.cyclopedia_map.raid_warnings;
            warnings.pending = false;
            warnings.refresh_at = None;
        }
        #[cfg(bevy_shell)]
        FeatureRoute::ItemRotate => mailbox.item_rotate.pending = false,
        #[cfg(not(bevy_shell))]
        FeatureRoute::ItemRotate => {}
        FeatureRoute::Unrouted => {}
    }
}

/// Clicks that waited behind another request go out by themselves once it ends. After a refused
/// logout they would be late, so the player repeats them.
pub(in crate::play::mailbox::logout) fn drop_waiting_clicks(mailbox: &mut Mailbox) {
    let text = Fate::NotSent.text();
    let tracker = &mut mailbox.cyclopedia_tracker;
    for (queued, feedback) in tracker.queued.iter_mut().zip(&mut tracker.widget_feedback) {
        settle(queued, feedback, text);
    }
    if mailbox.arena.request_dropped() {
        mailbox.arena.feedback = Some(text);
    }
    drop_queued_changes(mailbox, text);
}

fn settle_property(
    mailbox: &mut Mailbox,
    route: PropertyRoute,
    command: &FeatureCommand,
    text: &'static str,
    unanswered: bool,
) {
    let properties = &mut mailbox.properties;
    match route {
        PropertyRoute::Appearance => {
            panel!(properties.appearance, text);
            properties.appearance.riding_after_apply = None;
        }
        PropertyRoute::TimedItem => {
            #[cfg(bevy_shell)]
            {
                properties.expiry_pending = None;
            }
            panel!(properties.timed_item, text);
            if let Some(handle) = properties.timed_item_deferred {
                feature_0039_timed_item::input::retarget(&mut properties.timed_item, handle);
            }
        }
        PropertyRoute::GuildBank => {
            panel!(properties.guild_bank, text);
        }
        PropertyRoute::HouseMoveOut => {
            panel!(properties.house_move_out, text);
        }
        PropertyRoute::Charms => {
            let panel = &mut properties.charm_progression;
            if index_dropped(panel, command, unanswered) || key_ended(panel, command, None) {
                return;
            }
            // The screenshot observer's own query precedes every request of the window.
            if std::mem::take(&mut panel.capture_pending) {
                panel.discard_capture = false;
            } else {
                panel!(*panel, text);
            }
            if panel.selector.pending.take().is_some() {
                panel.selector.attempted = false;
            }
            panel.selector.race_pending = None;
            panel.catalogue.pending = None;
            panel.charm_browser.pending = None;
        }
        PropertyRoute::PlayerReport => {
            panel!(properties.player_report, text);
        }
        PropertyRoute::CharacterInfo => {
            panel!(properties.character_info, text);
        }
        PropertyRoute::Guildhall => {
            panel!(properties.guildhall, text);
        }
        PropertyRoute::GuildWar => {
            panel!(properties.guild_war, text);
        }
        PropertyRoute::Mail => {
            panel!(properties.mail, text);
            if matches!(properties.mail_inscription.known, Known::Reading(_)) {
                properties.mail_inscription.known = Known::Unread;
            }
            if let Some(handle) = properties.mail_deferred.take() {
                let handle = handle.get().to_string();
                feature_0115_mail::input::edit(&mut properties.mail, 0, handle);
            }
        }
        PropertyRoute::PartySkull => {
            panel!(properties.party_skull, text);
            if let Some(reports) = &mut mailbox.capture_pvp_reports {
                reports.requested = false;
            }
        }
        PropertyRoute::ContainerSort => {
            panel!(properties.container_sort, text);
        }
        PropertyRoute::RaidSchedule => {
            panel!(properties.raid_schedule, text);
        }
        PropertyRoute::HousePodium => {
            panel!(properties.house_podium, text);
        }
        PropertyRoute::ForgePreview => {
            panel!(mailbox.item_forge.preview, text);
        }
        PropertyRoute::HouseFurnitureWrap => {
            let panel = &mut properties.house_furniture_wrap;
            panel!(*panel, text);
            panel.pending_payload.clear();
            // A direct wrap would go out by itself after a refused logout.
            if std::mem::take(&mut panel.direct) {
                panel.clicked = None;
                panel.reviewed_payload = None;
                panel.catalogue = None;
                panel.handles.clear();
                panel.choice.clear();
                mailbox
                    .world_context
                    .set_feedback(text.into(), std::time::Instant::now());
            }
        }
        PropertyRoute::HouseFurnitureRotation => {
            panel!(properties.house_furniture_rotation, text);
            properties.house_furniture_rotation.pending_payload.clear();
        }
        PropertyRoute::ImbueDetails => {
            imbue_details_dropped(mailbox, command, text, unanswered);
        }
    }
}

fn imbue_details_dropped(
    mailbox: &mut Mailbox,
    command: &FeatureCommand,
    text: &'static str,
    unanswered: bool,
) {
    let imbue = &mut mailbox.imbue;
    if command.kind == COMMAND_TYPE_IMBUEMENT_PROTECTION {
        if imbue.protection_pending.take().is_some() {
            settle(&mut imbue.pending, &mut imbue.feedback, text);
        }
    } else if imbue.details_pending.take().is_some() {
        if unanswered {
            imbue.details_feedback = Some(text);
        } else {
            imbue.details_attempted = false;
        }
    }
}

/// The Task Board can own the one book read that opens the Market.
fn settle_market_details(mailbox: &mut Mailbox, command: &FeatureCommand, text: &'static str) {
    let shortcut = &mut mailbox.market_shortcut;
    match shortcut.receive(command, CommandStatus::Rejected, &[]) {
        Ok(true) => {}
        Ok(false) => {
            if mailbox.market.details.pending.is_some() {
                oteryn_client_ui::market::details::cancel_request(&mut mailbox.market, text);
            }
        }
        Err(_) => mailbox.task_board.weekly_market_feedback = Some(text),
    }
}

pub(super) fn settle_task_board(mailbox: &mut Mailbox, text: &'static str) {
    let board = &mut mailbox.task_board;
    if std::mem::take(&mut board.pending) {
        board.status = TaskBoardStatus::Dropped(text);
    }
    // The automatic first read of the week runs again while the board stays empty.
    board.weekly_checked &= board.weekly.is_some();
}

impl Mailbox {
    /// Replaces the "reading" texts only of the reads that were really open.
    fn analyser_requests_dropped(&mut self) {
        let panel = &mut self.analyser;
        if std::mem::take(&mut panel.party_pending) {
            panel.party_feedback = Some(tr!("Refresh to load the current party.\n"));
        }
        if !std::mem::take(&mut panel.catalogue_pending).is_empty() {
            panel.feedback = Some(tr!(
                "Item identities unavailable; unresolved values remain excluded"
            ));
        }
        let supplies = std::mem::take(&mut panel.supply_quote_pending);
        if !std::mem::take(&mut panel.npc_prices_pending).is_empty() && !supplies {
            panel.feedback = Some(tr!("NPC prices unavailable. Previous quotes retained"));
        }
    }
}
