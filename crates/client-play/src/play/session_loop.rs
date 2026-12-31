//! Session task phases: receive one shell command, service the session, and publish its result.
use super::feature_0195_weapon_proficiency::protocol::receipt;
use super::mailbox::logout::{ExchangeCommand, ExchangeReply, ExchangeSlot, WireExchange};
use super::{Outbox, feature_0043_vip::protocol::send_vip, session_stepper::publish};
use crate::combat_input::PlayCommand;
#[cfg(all(any(test, feature = "test-support"), bevy_shell))]
use crate::combat_input::ProficiencySubmission;
use oteryn_session::{
    LogoutResult,
    imbuement::COMMAND_TYPE_IMBUEMENT,
    property_services::house::{COMMAND_TYPE_HOUSE_GUILD_ACL, COMMAND_TYPE_HOUSE_INTENT},
};
use std::time::Duration;
use tokio::sync::mpsc::UnboundedReceiver;
/// How long the idle session task serves liveness probes; well inside the server's probe cadence.
const IDLE_SLICE: Duration = Duration::from_millis(20);

#[cfg(all(any(test, feature = "test-support"), bevy_shell))]
std::thread_local! {
    pub(super) static SLEEP_ACK_BOUNDARY: std::cell::RefCell<Option<Box<dyn FnOnce()>>> =
        const { std::cell::RefCell::new(None) };
}

pub use super::stepper::{Stepper, SubmissionStamp};

mod feature_result;
pub(super) mod routes;
mod scope_transition;
use routes::{FeatureRoute, MechanicRoute};
use scope_transition::{publish_scope_transition, reset_modal};

#[cfg(bevy_shell)]
impl super::PlayLink {
    /// Delivers optional login information to this session whenever the probe completes.
    pub(crate) fn receive_world_info(
        &self,
        mut updates: tokio::sync::watch::Receiver<Option<String>>,
    ) -> impl std::future::Future<Output = ()> + use<> {
        let mailbox = std::sync::Arc::downgrade(&self.mailbox);
        async move {
            let text = updates
                .wait_for(Option::is_some)
                .await
                .ok()
                .and_then(|value| value.clone());
            if let (Some(mailbox), Some(text)) = (mailbox.upgrade(), text) {
                use super::feature_local_text_messages::view::NoticeKind;
                super::mailbox::lock(&mailbox).window_notice(NoticeKind::WorldInfo, text);
            }
        }
    }
}

/// Initializes the live map, sends commands and services session liveness.
pub async fn run_session<T: Stepper>(
    session: T,
    commands: UnboundedReceiver<PlayCommand>,
    outbox: Outbox,
) {
    let modal = super::feature_0450_server_modal::protocol::Driver::new(
        session.feature_selected(450),
    )
    .with_defaults(session.feature_selected(505))
    .with_input(session.feature_selected(
        oteryn_session::property_services::server_modal::input::CAPABILITY_SERVER_MODAL_INPUT_V1,
    ));
    run_session_with_modal(session, commands, outbox, modal).await;
}

pub(in crate::play) async fn run_session_with_modal<T: Stepper>(
    mut session: T,
    commands: UnboundedReceiver<PlayCommand>,
    outbox: Outbox,
    mut modal: super::feature_0450_server_modal::protocol::Driver,
) {
    session.set_logout_gate(super::mailbox::lock(&outbox.0).logout_gate());
    modal = modal.with_outbox(&outbox);
    outbox.performance_reset();
    let commands = std::sync::Arc::new(std::sync::Mutex::new(commands));
    outbox.scope_receiver(&commands);
    if outbox.session_cancelled() {
        return;
    }
    if let Err(error) = super::session_initialize::initialize_admission(&session, &outbox) {
        outbox.end_with_error(&error);
        return;
    }
    let mut proficiency_admission = receipt::registered::RecoveryAdmission::new(&outbox);
    let mut held = Vec::new();
    // Publish the admission queue before any query can append a new scope's
    // snapshot with the same initial sequence and revisions.
    publish(&mut session, &outbox, &mut held);
    let mut read_initial_features = !outbox.scope_waiting();
    let mut query_returner = true;
    let mut read_command_receipts = true;
    super::mailbox::lock(&outbox.0).surface_previous_resume_advice();
    let mut bar_fallback = None;
    'session: loop {
        outbox.flush_support_settlements();
        if outbox.session_cancelled() {
            return;
        }
        if outbox.take_scope_modal_reset() {
            reset_modal(&session, &outbox, &mut modal);
        }
        if outbox.scope_needs_initialize() {
            if let Err(error) = super::session_initialize::initialize_scope(&session, &outbox) {
                outbox.end_with_error(&error);
                return;
            }
            read_initial_features = true;
        }
        if !outbox.logout_waits() && std::mem::take(&mut read_initial_features) {
            // An initial recovery receipt clears the admission mailbox. Wait for
            // the destination to be presented and initialized before querying.
            if query_returner && let Some(id) = outbox.register_initial_returner() {
                match admitted_exchange(&mut session, &outbox, &mut held, &mut modal, id).await {
                    Ok(false) => query_returner = false,
                    Ok(true) => {
                        read_initial_features = !outbox.scope_waiting();
                        continue 'session;
                    }
                    Err(error) => {
                        outbox.end_with_error(&error);
                        return;
                    }
                }
            }
            for id in outbox.register_initial_server_info() {
                match admitted_exchange(&mut session, &outbox, &mut held, &mut modal, id).await {
                    Ok(false) => {}
                    Ok(true) => {
                        read_initial_features = !outbox.scope_waiting();
                        continue 'session;
                    }
                    Err(error) => {
                        outbox.end_with_error(&error);
                        return;
                    }
                }
            }
        }
        let scope_waiting = outbox.scope_waiting();
        if !scope_waiting && !outbox.logout_waits() && std::mem::take(&mut read_command_receipts) {
            let recovered = async {
                outbox.recover_npc_sale(&mut session).await?;
                outbox.recover_bed_sleep(&mut session).await
            }
            .await;
            if let Err(error) = recovered {
                read_command_receipts = match error {
                    // A read the server left unanswered is not asked again and again.
                    oteryn_session::SessionError::LogoutInterrupted { .. } => {
                        outbox.logout_pending()
                    }
                    oteryn_session::SessionError::ScopeChanged
                    | oteryn_session::SessionError::ActivityScopeChanged => true,
                    _ => false,
                };
                if publish_scope_transition(&error, &mut session, &outbox, &mut held, &mut modal) {
                    continue 'session;
                }
                outbox.end_with_error(&error);
                return;
            }
            publish(&mut session, &outbox, &mut held);
        }
        if !scope_waiting
            && !outbox.logout_waits()
            && let Some(id) = proficiency_admission.register(&outbox)
        {
            match admitted_exchange(&mut session, &outbox, &mut held, &mut modal, id).await {
                Ok(false) => {}
                Ok(true) => continue 'session,
                Err(error) => {
                    outbox.end_with_error(&error);
                    return;
                }
            }
        }
        if !scope_waiting && !outbox.logout_waits() {
            modal.drive_registered();
        }
        if !scope_waiting && !outbox.logout_waits() && session.feature_selected(451) {
            outbox.register_personal_map_marks();
        }

        if !outbox.logout_waits() {
            outbox.register_server_info_quest_observation();
        }
        let (exchange, command) = if let Some(exchange) = (!outbox.logout_carried())
            .then(|| outbox.next_registered_exchange())
            .flatten()
        {
            (Some(exchange), None)
        } else {
            outbox.enqueue_eligible_ordered_exchange();
            let command = bar_fallback
                .take()
                .and_then(|fallback| outbox.resume_bar_cast(fallback))
                .map_or_else(|| outbox.scope_command(&commands), Ok);
            if let Ok(PlayCommand::RegisteredExchange { epoch, serial }) = command {
                (outbox.take_ordered_exchange(epoch, serial), None)
            } else {
                (None, Some(command))
            }
        };
        if let Some(mut exchange) = exchange {
            let proficiency_started = matches!(
                &exchange.command,
                ExchangeCommand::Feature(command) if matches!(command.capability, 195 | 448)
            )
            .then(std::time::Instant::now);
            loop {
                use super::feature_0450_server_modal::protocol::BedAnswerReceipt;
                let mut receipt = BedAnswerReceipt::begin(&session, &outbox, &exchange);
                let reply = registered_exchange(&mut session, &exchange).await;
                if matches!(&reply, Ok(ExchangeReply::DecodeFailed { .. }))
                    && matches!(&exchange.command, ExchangeCommand::Feature(command) if command.capability == 451)
                {
                    // A malformed source poll must not poison a destination already committed
                    // by this transport. A current fatal reply still retires through hold().
                    publish(&mut session, &outbox, &mut held);
                }
                let held_reply = if let Some(receipt) = receipt.as_mut() {
                    outbox.hold_registered_reply_and_observe(
                        exchange.id,
                        reply,
                        |mailbox, reply| {
                            receipt.observe(mailbox, reply);
                        },
                    )
                } else {
                    outbox.hold_registered_reply(exchange.id, reply)
                };
                drop(receipt);
                if let Err(error) = held_reply {
                    session.poison_registered_exchange(&error);
                    if publish_scope_transition(
                        &error,
                        &mut session,
                        &outbox,
                        &mut held,
                        &mut modal,
                    ) {
                        continue 'session;
                    }
                    outbox.end_with_error(&error);
                    return;
                }
                if outbox.terminal_claimed() {
                    return;
                }
                // Hold the correlated reply before a pushed handoff can retire it, and publish
                // the post-reply inventory and scope before the reducer validates a child.
                let scope_changed = publish(&mut session, &outbox, &mut held);
                let (ended, child) = outbox.publish_exchange_reply_and_next(exchange.id);
                if !scope_changed
                    && matches!(&exchange.command,
                    ExchangeCommand::Feature(command) if (command.capability, command.kind) == (195, 660))
                {
                    // The catalogue publishes weapon controls before the next admission
                    // recovery check, as in the direct feature path.
                    publish(&mut session, &outbox, &mut held);
                }
                if ended {
                    return;
                }
                let Some(child) = child else {
                    if let Some(started) = proficiency_started {
                        outbox.performance_command_result(started.elapsed());
                    }
                    break;
                };
                exchange = child;
            }
            continue;
        }
        let Some(command) = command else { continue };
        let unanswered = command.clone();
        let first_id = session.next_command_id();
        let ended = super::feature_0014_container_tree::protocol::dispatch! {
            command, session, outbox, held, publish;
            Ok(PlayCommand::RegisteredExchange { .. }) => continue,
            Ok(command @ (PlayCommand::SkillsCombat(_) | PlayCommand::HudStamina(_))) => match outbox.hud_character_query(&mut session, command).await {
                Ok(()) => {
                    publish(&mut session, &outbox, &mut held);
                    continue;
                }
                Err(error) => error,
            },
            #[cfg(all(any(test, feature = "test-support"), bevy_shell))]
            Ok(PlayCommand::ProficiencySubmission(ProficiencySubmission { command, stamp })) => {
                outbox.register_raw_proficiency(command, stamp);
                continue;
            },
            Ok(PlayCommand::Feature(command)) if matches!(command.capability, 195 | 448 | 736) => {
                outbox.register_raw_proficiency(command, receipt::submission_stamp());
                continue;
            },
            Ok(PlayCommand::Feature(command)) if matches!(
                command.kind,
                COMMAND_TYPE_HOUSE_INTENT | COMMAND_TYPE_HOUSE_GUILD_ACL | COMMAND_TYPE_IMBUEMENT
            ) => continue,
            Ok(PlayCommand::Feature(command)) => {
                if !outbox.live_status_preflight(&command) { continue; }
                let item_scope = outbox.bar_action_scope();
                use super::feature_0199_cyclopedia_character::input::is_cyclopedia_command;
                let cyclopedia_reply = if is_cyclopedia_command(&command) {
                    let Some(reply) = outbox.start_cyclopedia_exchange(&command) else { continue };
                    Some(reply)
                } else { None };
                let started = std::time::Instant::now();
                outbox.feature_sent(command.capability);
                #[cfg(bevy_shell)]
                let preflight = if command.capability == oteryn_session::stash::CAPABILITY_STASH_ACTIONS_V1
                    && command.kind == oteryn_session::stash::COMMAND_TYPE_STASH_ROW_ACTION {
                    outbox.stash_row_preflight(&mut session, &command).await
                } else { Ok(true) };
                #[cfg(not(bevy_shell))]
                let preflight = Ok(true);
                #[cfg(bevy_shell)]
                let mut trace=crate::play_trace::actions::Trace::direct(
                    "feature",command.capability as u64,command.kind as u64,started);
                #[cfg(bevy_shell)]
                let before_exchange=std::time::Instant::now();
                let (command, result) = match preflight {
                    Ok(true) => super::session_stepper::exchange_feature(&mut session, &outbox, &mut held, command).await,
                    Ok(false) => { publish(&mut session, &outbox, &mut held); continue; }
                    Err(error) => (command, Err(error)),
                };
                #[cfg(bevy_shell)]
                trace.answered();
                #[cfg(bevy_shell)]
                crate::play_trace::exchange(started,before_exchange,command.capability as u64,command.kind as u64,match &result {
                    Ok(v) if v.status == oteryn_session::CommandStatus::Accepted => "accepted",
                    Ok(_) => "refused",
                    Err(_) => "error",
                });
                match result {
                Ok(result) => {
                    outbox.performance_command_result(started.elapsed());
                    let mount_accepted = command.capability == 502 && result.status == oteryn_session::CommandStatus::Accepted;
                    let detailed = session.feature_selected(oteryn_session::refusal_detail::CAPABILITY_COMMAND_REFUSAL_DETAIL_V1)
                        && session.feature_selected(oteryn_session::refusal_detail::CAPABILITY_REFUSAL_DETAIL_V1);
                    match FeatureRoute::of(&command) {
                        FeatureRoute::Mount if !mount_accepted => outbox.mount_result(&result, detailed),
                        FeatureRoute::PvpExpert => {
                            outbox.pvp_expert_result(&command, &result, detailed);
                        },
                        FeatureRoute::ItemCooldowns => outbox.bar_item_cooldowns_result(item_scope, &result),
                        route => {
                            if let Some(reply) = cyclopedia_reply {
                                outbox.cyclopedia_reply(reply, &result);
                            } else {
                                feature_result::apply_feature_result(&outbox, route, &command, &result);
                            }
                        },
                    }
                    if !publish(&mut session, &outbox, &mut held) {
                        outbox.apply_live_status(&command, &result);
                    }
                    // The exchange can drain own-actor motion received before the reply.
                    if mount_accepted {
                        outbox.mount_result(&result, false);
                    }
                    #[cfg(bevy_shell)]
                    trace.publish(if result.status==oteryn_session::CommandStatus::Accepted {"accepted"}else{"refused"});
                    continue;
                }
                Err(error) => {
                    #[cfg(bevy_shell)]
                    trace.publish("error");
                    error
                },
            }},
            Ok(PlayCommand::ServerMechanic(request)) => {
                if !outbox.retain_store_confirmation(&request) { continue; }
                match session.server_mechanic(&request).await {
                Ok(response) => {
                    match MechanicRoute::of(&request) {
                        MechanicRoute::CastChat => outbox.cast_chat_result(&response),
                        MechanicRoute::CastControl => outbox.cast_control_result(&response),
                        MechanicRoute::CastConsent => outbox.cast_consent_result(&request, &response),
                        MechanicRoute::CoinMarket => outbox.coin_market_result(&response),
                        MechanicRoute::TargetMove => outbox.target_move_result(&request, &response),
                        MechanicRoute::CreaturePush => outbox.creature_push_result(&response),
                        MechanicRoute::QuickLoot
                        | MechanicRoute::Inspection
                        | MechanicRoute::TeamLeader
                        | MechanicRoute::TeamFinder
                        | MechanicRoute::PurchaseHistory => outbox.discovery_result(request.capability, &response),
                        MechanicRoute::BattleMetadata => outbox.battle_metadata_result(&response),
                        MechanicRoute::BrowseField => outbox.browse_field_result(&response),
                        MechanicRoute::ItemForge => outbox.item_forge_result(&response),
                        MechanicRoute::DepotSearch => outbox.depot_search_result(&response),
                        MechanicRoute::Store => outbox.store_result(&response),
                        MechanicRoute::StoreLamp => outbox.store_lamp_result(&response),
                        MechanicRoute::HotkeyEquip => outbox.hotkey_equip_result(&response),
                        MechanicRoute::StoreExtension => outbox.store_extension_result(request.command_type, &response),
                        MechanicRoute::Unrouted => {}
                    }
                    publish(&mut session, &outbox, &mut held);
                    continue;
                }
                Err(error) => error,
                }
            },
            Ok(PlayCommand::Animus(payload)) => match session.animus(&payload).await {
                Ok(result) => {
                    outbox.animus_result(&result);
                    publish(&mut session, &outbox, &mut held);
                    continue;
                }
                Err(error) => error,
            },
            Ok(PlayCommand::Wheel(request)) => match session.wheel_with_refresh(&request, || !outbox.logout_pending()).await {
                Ok(response) => {
                    outbox.wheel_result(&response);
                    publish(&mut session, &outbox, &mut held);
                    continue;
                }
                Err(error) => error,
            },
            Ok(PlayCommand::Exiva(payload)) => match outbox.exiva_run(&mut session, &payload).await {
                Ok(()) => {
                    publish(&mut session, &outbox, &mut held);
                    continue;
                }
                Err(error) => error,
            },
            Ok(PlayCommand::QuestLog(payload)) => match session.quest_log(&payload).await {
                Ok(result) => {
                    use oteryn_client_runtime::quest_log::{QuestLogQuery, decode_quest_log_query};
                    let read_only = matches!(
                        decode_quest_log_query(&payload),
                        Ok(QuestLogQuery::ListOnly | QuestLogQuery::FirstUnfinishedMission { .. })
                    );
                    // A read-only reply is newer than the buffered progress events.
                    if read_only && publish(&mut session, &outbox, &mut held) {
                        continue;
                    }
                    outbox.quest_result(&result);
                    outbox.register_explicit_quest_info();
                    publish(&mut session, &outbox, &mut held);
                    continue;
                }
                Err(error) => error,
            },
            Ok(PlayCommand::LoyaltySkills(payload)) => match session.loyalty_skills(&payload).await {
                Ok(result) => {
                    outbox.loyalty_skills_result(&result);
                    publish(&mut session, &outbox, &mut held);
                    continue;
                }
                Err(error) => error,
            },
            #[cfg(any(test, feature = "test-support", bevy_shell))]
            Ok(PlayCommand::StashPrices { row, serial }) => match outbox.stash_show_prices(&mut session, row, serial).await {
                Ok(()) => {
                    publish(&mut session, &outbox, &mut held);
                    continue;
                }
                Err(error) => error,
            },
            Ok(PlayCommand::TargetWalk(position)) => match outbox.target_walk_run(&mut session, position).await {
                Ok(()) => {
                    publish(&mut session, &outbox, &mut held);
                    continue;
                }
                Err(error) => error,
            },
            Ok(command @ (PlayCommand::Combat(_) | PlayCommand::Battle(_) | PlayCommand::StopAttacking(_))) => match outbox.battle_run(&mut session, command).await {
                Ok(()) => {
                    publish(&mut session, &outbox, &mut held);
                    continue;
                }
                Err(error) => error,
            },
            Ok(PlayCommand::BarCast(command, fallback)) => match outbox.bar_cast_run(&mut session, command, *fallback).await {
                Ok(next) => {
                    publish(&mut session, &outbox, &mut held);
                    outbox.push(session.drain());
                    bar_fallback = next;
                    continue;
                }
                Err(error) => error,
            },
            Ok(PlayCommand::Logout) => match session.logout().await {
                Ok(Some(LogoutResult::Accepted)) => {
                    // The server ended the session and closes the transport.
                    outbox.accepted_logout_request();
                    return;
                }
                Ok(refused) => {
                    outbox.logout_refused(refused);
                    publish(&mut session, &outbox, &mut held);
                    continue;
                }
                Err(error) => error,
            },
            Ok(PlayCommand::TaskBoard(command)) => match session.task_board(&command).await {
                Ok(response) => {
                    outbox.task_board_result(&command, &response);
                    publish(&mut session, &outbox, &mut held);
                    continue;
                }
                Err(error) => error,
            },
            Ok(PlayCommand::NpcTalk(intent)) => match outbox.dialogue_run(&mut session, &intent).await {
                Ok(()) => {
                    publish(&mut session, &outbox, &mut held);
                    continue;
                }
                Err(error) => error,
            },
            Ok(PlayCommand::NpcTrade(intent)) => match outbox.npc_trade_run(&mut session, &intent).await {
                Ok(()) => {
                    publish(&mut session, &outbox, &mut held);
                    continue;
                }
                Err(error) => error,
            },
            Ok(PlayCommand::NpcShop(command)) => match outbox.npc_shop_run(&mut session, &command).await {
                Ok(()) => {
                    publish(&mut session, &outbox, &mut held);
                    continue;
                }
                Err(error) => error,
            },
            Ok(PlayCommand::BossRewards(command)) => match session.boss_rewards(&command).await {
                Ok(response) => {
                    outbox.boss_rewards_result(&response);
                    publish(&mut session, &outbox, &mut held);
                    continue;
                }
                Err(error) => error,
            },
            Ok(PlayCommand::Prey(command)) => match session.prey(&command).await {
                Ok(response) => {
                    outbox.prey_result(&response);
                    publish(&mut session, &outbox, &mut held);
                    continue;
                }
                Err(error) => error,
            },
            Ok(PlayCommand::DailyReward(command)) => match session.daily_reward(&command).await {
                Ok(response) => {
                    outbox.daily_reward_result(&response);
                    publish(&mut session, &outbox, &mut held);
                    continue;
                }
                Err(error) => error,
            },
            Ok(PlayCommand::PlayerTrade(request)) => match session.player_trade(&request).await {
                Ok(response) => {
                    publish(&mut session, &outbox, &mut held);
                    outbox.player_trade_result(&response);
                    continue;
                }
                Err(error) => error,
            },
            Ok(PlayCommand::Vip(request)) => match send_vip(&mut session, &outbox, &request).await {
                Ok(()) => {
                    publish(&mut session, &outbox, &mut held);
                    continue;
                }
                Err(error) => error,
            },
            Ok(PlayCommand::Guild(command)) => match outbox.guild_run(&mut session, &command).await {
                Ok(()) => {
                    publish(&mut session, &outbox, &mut held);
                    continue;
                }
                Err(error) => error,
            },
            Ok(PlayCommand::Hireling(request)) => match session.hireling(&outbox.wire_hireling(request)).await {
                Ok(response) => {
                    outbox.hireling_result(&response);
                    publish(&mut session, &outbox, &mut held);
                    continue;
                }
                Err(error) => error,
            },
            Err(tokio::sync::mpsc::error::TryRecvError::Empty) => match session.serve_until_woken(IDLE_SLICE, outbox.next_request(&commands)).await {
                Ok(()) => {
                    publish(&mut session, &outbox, &mut held);
                    continue;
                }
                Err(error) => error,
            },
            Err(tokio::sync::mpsc::error::TryRecvError::Disconnected) => return,
            Ok(PlayCommand::Market(request)) => match outbox.market_execute(&mut session, &request).await {
                Ok(()) => {
                    publish(&mut session, &outbox, &mut held);
                    continue;
                }
                Err(error) => error,
            },
            Ok(PlayCommand::MovementSpeech(intent)) => match session.chat_public(&intent).await {
                Ok(outcome) => {
                    outbox.chat_public_result(&intent, &outcome);
                    publish(&mut session, &outbox, &mut held);
                    continue;
                }
                Err(error) => error,
            },
            Ok(PlayCommand::ChatClearOldest) => {
                session.chat_clear_oldest();
                publish(&mut session, &outbox, &mut held);
                continue;
            }
            Ok(PlayCommand::ChatComposer(intent, completion)) => {
                match session.chat_public(&intent).await {
                    Ok(outcome) => {
                        outbox.chat_composer_result(&completion, &outcome);
                        publish(&mut session, &outbox, &mut held);
                        continue;
                    }
                    Err(error) => {
                        completion.finish(false);
                        error
                    }
                }
            }
            Ok(PlayCommand::ChatGuildGuest { guild, text, completion }) => {
                match session.guild_guest_say(guild, &text).await {
                    Ok(outcome) => {
                        outbox.chat_guild_guest_result(&outcome, completion.as_ref());
                        publish(&mut session, &outbox, &mut held);
                        continue;
                    }
                    Err(error) => {
                        if let Some(completion) = completion {
                            completion.finish(false);
                        }
                        error
                    }
                }
            }
            Ok(PlayCommand::ChatPublic(intent)) => match session.chat_public(&intent).await {
                Ok(outcome) => {
                    outbox.chat_result(&intent, &outcome);
                    publish(&mut session, &outbox, &mut held);
                    continue;
                }
                Err(error) => error,
            },
            Ok(PlayCommand::PlayerTyping(command)) => match session.player_typing(&command).await {
                Ok(response) => {
                    outbox.player_typing_result(command, response);
                    publish(&mut session, &outbox, &mut held);
                    continue;
                }
                Err(error) => error,
            },
        };
        if let oteryn_session::SessionError::LogoutInterrupted { sent } = &ended
            && let Ok(command) = unanswered
        {
            // A sequence may have been answered before the fence stopped its next write.
            outbox.settle_interrupted(command, *sent || session.next_command_id() != first_id);
        }
        if publish_scope_transition(&ended, &mut session, &outbox, &mut held, &mut modal) {
            continue;
        }
        outbox.end_with_error(&ended);
        return;
    }
}

async fn admitted_exchange(
    session: &mut impl Stepper,
    outbox: &Outbox,
    held: &mut Vec<oteryn_session::WorldSpatialEntity>,
    modal: &mut super::feature_0450_server_modal::protocol::Driver,
    id: super::mailbox::logout::ExchangeId,
) -> Result<bool, oteryn_session::SessionError> {
    let Some(exchange) = outbox.take_worker_exchange(id) else {
        return Ok(false);
    };
    let reply = registered_exchange(session, &exchange).await;
    if let Err(error) = outbox.hold_registered_reply(id, reply) {
        session.poison_registered_exchange(&error);
        return if publish_scope_transition(&error, session, outbox, held, modal) {
            Ok(!matches!(
                error,
                oteryn_session::SessionError::LogoutInterrupted { .. }
            ))
        } else {
            Err(error)
        };
    }
    let changed = publish(session, outbox, held);
    let (_, child) = outbox.publish_exchange_reply_and_next(id);
    debug_assert!(
        child.is_none(),
        "admission reads do not have adjacent children"
    );
    Ok(changed)
}

pub(super) async fn registered_exchange(
    session: &mut impl Stepper,
    exchange: &WireExchange<ExchangeCommand>,
) -> Result<ExchangeReply, oteryn_session::SessionError> {
    let progress = &exchange.progress;
    match &exchange.command {
        ExchangeCommand::Feature(command) | ExchangeCommand::FeatureRequiring { command, .. } => {
            if let ExchangeCommand::FeatureRequiring { requires, .. } = &exchange.command
                && !session.feature_selected(*requires)
            {
                return Err(oteryn_session::SessionError::CapabilityNotSelected {
                    capability: *requires,
                });
            }
            let reply = session
                .feature_exchange(command, exchange.stamp, progress)
                .await?;
            Ok(
                exchange.decode_feature_reply(command, reply, &|capability| {
                    session.feature_selected(capability)
                }),
            )
        }
        ExchangeCommand::AccountAchievements { page, completion } => session
            .account_achievements_exchange(*page, *completion, progress)
            .await
            .map(
                |(command_id, response)| ExchangeReply::AccountAchievements {
                    command_id,
                    response,
                },
            ),
        ExchangeCommand::Step { direction, .. } => {
            let outcome = session.step_exchange(*direction, progress).await?;
            Ok(ExchangeReply::Step {
                outcome,
                detail: session.refusal_detail(),
            })
        }
        ExchangeCommand::Chat(intent) => session
            .chat_exchange(intent, progress)
            .await
            .map(ExchangeReply::Chat),
        ExchangeCommand::ItemMove(request) => session
            .move_item_exchange(*request, progress)
            .await
            .map(|(command_id, response)| ExchangeReply::ItemMove {
                command_id,
                response,
            }),
    }
}

#[cfg(test)]
mod idle_wake_tests;
#[cfg(all(any(test, feature = "test-support"), bevy_shell))]
pub mod lane01_activity_tests;
#[cfg(any(test, feature = "test-support"))]
pub mod lane01_end_tests;
#[cfg(all(any(test, feature = "test-support"), bevy_shell))]
pub mod lane01_imbue_race_tests;
#[cfg(any(test, feature = "test-support"))]
mod lane01_marks_control_tests;
#[cfg(any(test, feature = "test-support"))]
mod lane01_marks_tests;
#[cfg(all(any(test, feature = "test-support"), bevy_shell))]
pub mod lane01_move_tests;
#[cfg(any(test, feature = "test-support"))]
pub mod lane01_outcome_tests;
