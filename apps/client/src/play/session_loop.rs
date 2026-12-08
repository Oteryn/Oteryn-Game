//! Session task phases: receive one shell command, service the session, and publish its result.
use super::feature_0195_weapon_proficiency::protocol::receipt;
use super::feature_0450_server_modal::protocol::Completion as ModalCompletion;
use super::mailbox::logout::{ExchangeCommand, ExchangeReply, ExchangeSlot, WireExchange};
use super::{
    Outbox, feature_0043_vip::protocol::send_vip, public_class, session_stepper::publish,
    step_direction,
};
use crate::{
    combat_input::{PlayCommand, ProficiencySubmission},
    support_delivery::DeliveryResult,
};
use oteryn_session::LogoutResult;
use std::time::Duration;
use tokio::sync::mpsc::UnboundedReceiver;
/// How long the idle session task serves liveness probes; well inside the server's probe cadence.
const IDLE_SLICE: Duration = Duration::from_millis(20);

pub use super::stepper::Stepper;

mod feature_result;
mod scope_transition;
use scope_transition::{publish_scope_transition, query_initial_returner, reset_modal};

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
        outbox.end(public_class(&error));
        return;
    }
    let mut proficiency_admission = receipt::Admission::new(&outbox);
    let mut held = Vec::new();
    // Publish the admission queue before any query can append a new scope's
    // snapshot with the same initial sequence and revisions.
    publish(&mut session, &outbox, &mut held);
    let mut personal_marks_refresh = std::time::Instant::now();
    let mut read_initial_features = !outbox.scope_waiting();
    let mut query_returner = true;
    let mut bar_fallback = None;
    let mut recover_proficiency = true;
    'session: loop {
        if outbox.session_cancelled() {
            return;
        }
        if outbox.take_scope_modal_reset() {
            reset_modal(&session, &outbox, &mut modal);
        }
        if outbox.scope_needs_initialize() {
            if let Err(error) = super::session_initialize::initialize_scope(&session, &outbox) {
                outbox.end(public_class(&error));
                return;
            }
            read_initial_features = true;
        }
        if !outbox.logout_pending() && std::mem::take(&mut read_initial_features) {
            // An initial recovery receipt clears the admission mailbox. Wait for
            // the destination to be presented and initialized before querying.
            if query_initial_returner(
                &mut session,
                &outbox,
                &mut held,
                &mut modal,
                &mut query_returner,
            )
            .await
            {
                continue 'session;
            }
            for command in outbox.server_info_initial_commands() {
                let Some(query) = oteryn_session::server_info::Query::decode(&command.payload)
                else {
                    continue;
                };
                if outbox.logout_pending() {
                    outbox.cancel_server_info_query(&query);
                    read_initial_features = true;
                    continue;
                }
                match session.feature(&command).await {
                    Ok(result) => outbox.server_info_result(&query, &result),
                    Err(error) => {
                        if publish_scope_transition(
                            &error,
                            &mut session,
                            &outbox,
                            &mut held,
                            &mut modal,
                        ) {
                            continue 'session;
                        }
                        outbox.end(public_class(&error));
                        return;
                    }
                }
            }
        }
        let scope_waiting = outbox.scope_waiting();
        if !scope_waiting && !outbox.logout_pending() && recover_proficiency {
            match receipt::recover(&mut session, &outbox, &mut proficiency_admission).await {
                Ok(completed) => recover_proficiency = !completed,
                Err(oteryn_session::SessionError::LogoutInterrupted { .. }) => {
                    recover_proficiency = false;
                }
                Err(error) => {
                    if publish_scope_transition(
                        &error,
                        &mut session,
                        &outbox,
                        &mut held,
                        &mut modal,
                    ) {
                        continue;
                    }
                    outbox.end(public_class(&error));
                    return;
                }
            }
        }
        match if scope_waiting
            || outbox.logout_pending()
            || outbox.owns_exchange_slot(ExchangeSlot::Modal)
        {
            Ok(None)
        } else {
            modal.poll(&mut session).await
        } {
            Ok(Some(ModalCompletion::Answered(answer))) => outbox.store_modal_answered(answer),
            Ok(Some(ModalCompletion::LoggedOut)) => {
                outbox.logged_out();
                return;
            }
            Ok(None) => {}
            Err(error) => {
                if publish_scope_transition(&error, &mut session, &outbox, &mut held, &mut modal) {
                    continue;
                }
                outbox.end(public_class(&error));
                return;
            }
        }
        if !scope_waiting
            && !outbox.logout_pending()
            && session.feature_selected(451)
            && std::time::Instant::now() >= personal_marks_refresh
        {
            let command = oteryn_client_ui::personal_map_marks::request();
            match session.feature(&command).await {
                Ok(result) => {
                    if let Err(error) = outbox.personal_map_marks_result(&result) {
                        outbox.end(public_class(&error));
                        return;
                    }
                    publish(&mut session, &outbox, &mut held);
                }
                Err(error) => {
                    if publish_scope_transition(
                        &error,
                        &mut session,
                        &outbox,
                        &mut held,
                        &mut modal,
                    ) {
                        personal_marks_refresh = std::time::Instant::now() + Duration::from_secs(5);
                        continue;
                    }
                    outbox.end(public_class(&error));
                    return;
                }
            }
            personal_marks_refresh = std::time::Instant::now() + Duration::from_secs(5);
        }

        if !outbox.logout_pending()
            && let Some(command) = outbox.server_info_quest_observation_command()
        {
            match session.feature(&command).await {
                Ok(result) => {
                    outbox.server_info_result(&oteryn_session::server_info::Query::Quests, &result)
                }
                Err(error) => {
                    if publish_scope_transition(
                        &error,
                        &mut session,
                        &outbox,
                        &mut held,
                        &mut modal,
                    ) {
                        continue;
                    }
                    outbox.end(public_class(&error));
                    return;
                }
            }
            publish(&mut session, &outbox, &mut held);
        }
        if !outbox.logout_pending()
            && let Some(command) = outbox.highscores_continuation_command()
        {
            match session.server_mechanic(&command).await {
                Ok(result) => outbox.highscores_result(&result),
                Err(error) if outbox.highscores_refusal(&error) => {
                    publish(&mut session, &outbox, &mut held);
                    continue;
                }
                Err(error) => {
                    if publish_scope_transition(
                        &error,
                        &mut session,
                        &outbox,
                        &mut held,
                        &mut modal,
                    ) {
                        continue;
                    }
                    outbox.end(public_class(&error));
                    return;
                }
            }
            publish(&mut session, &outbox, &mut held);
        }
        let (exchange, command) = if let Some(exchange) = outbox.next_registered_exchange() {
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
            loop {
                let reply = registered_exchange(&mut session, &exchange).await;
                if let Err(error) = outbox.hold_registered_reply(exchange.id, reply) {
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
                    outbox.end(public_class(&error));
                    return;
                }
                // Hold the correlated reply before a pushed handoff can retire it, and publish
                // the post-reply inventory and scope before the reducer validates a child.
                publish(&mut session, &outbox, &mut held);
                let (ended, child) = outbox.publish_exchange_reply_and_next(exchange.id);
                if ended {
                    outbox.logged_out();
                    return;
                }
                let Some(child) = child else { break };
                exchange = child;
            }
            continue;
        }
        let Some(command) = command else { continue };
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
            Ok(PlayCommand::SupportDelivery(command, path)) => {
                if !session.feature_selected(command.capability) {
                    outbox.support_delivery_notice(&path, &command, DeliveryResult::Unavailable);
                    continue;
                }
                match session.feature(&command).await {
                    Ok(result) => {
                        outbox.support_delivery_notice(&path, &command, DeliveryResult::Reply(result));
                        continue;
                    }
                    Err(error) => {
                        outbox.support_delivery_notice(&path, &command, DeliveryResult::Interrupted);
                        error
                    }
                }
            },
            Ok(command @ (PlayCommand::Feature(_) | PlayCommand::ProficiencySubmission(_))) => {
                let (command, stamp) = match command {
                    PlayCommand::Feature(command) => (command, None),
                    PlayCommand::ProficiencySubmission(ProficiencySubmission { command, stamp }) => (command, Some(stamp)),
                    _ => continue,
                };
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
                let (command, mut result) = match preflight {
                    Ok(true) if receipt::handles(&session, &command) => {
                        let stamp = stamp.unwrap_or_else(receipt::submission_stamp);
                        if receipt::block_unresolved_mutation(&outbox, &proficiency_admission, &command, stamp) {
                            continue;
                        }
                        let result = receipt::exchange(&mut session, &proficiency_admission, &command, stamp).await;
                        (command, result)
                    }
                    Ok(true) if let Some(stamp) = stamp => {
                        let result = session.proficiency_mutation(&command, stamp).await;
                        (command, result)
                    }
                    Ok(true) => super::session_stepper::exchange_feature(&mut session, &outbox, &mut held, command).await,
                    Ok(false) => { publish(&mut session, &outbox, &mut held); continue; }
                    Err(error) => (command, Err(error)),
                };
                if !outbox.logout_pending()
                    && command.capability == oteryn_session::CAPABILITY_SUBAREA_V1
                    && let Ok(reply) = &result
                {
                    match super::subarea::describe(&mut session, reply).await {
                        Ok(text) => {
                            outbox.performance_command_result(started.elapsed());
                            if !publish(&mut session, &outbox, &mut held) && !outbox.logout_pending() {
                                outbox.subarea_result(text);
                            }
                            continue;
                        }
                        Err(error) => result = Err(error),
                    }
                }
                match result {
                Ok(result) => {
                    outbox.performance_command_result(started.elapsed());
                    if command.capability == oteryn_client_runtime::cyclopedia_map::CAPABILITY_CYCLOPEDIA_MAP_V1
                        && command.kind == oteryn_client_runtime::cyclopedia_map::COMMAND_TYPE_CYCLOPEDIA_SPEED_QUERY
                    {
                        // This read ends at its reply. Apply all preceding position
                        // and scope events before displaying the sampled speed.
                        if !publish(&mut session, &outbox, &mut held) {
                            feature_result::apply_feature_result(&outbox, &command, &result);
                        }
                        continue;
                    }
                    let mount_accepted = command.capability == 502 && result.status == oteryn_session::CommandStatus::Accepted;
                    match command.capability {
                        502 if !mount_accepted => outbox.mount_result(result.status),
                        449 => {
                            outbox.spellbook_details_result(&result);
                            for info_command in outbox.server_info_spell_commands() {
                                let query=oteryn_session::server_info::Query::decode(&info_command.payload);
                                if outbox.logout_pending() {
                                    if let Some(query) = query { outbox.cancel_server_info_query(&query); }
                                    continue;
                                }
                                match session.feature(&info_command).await {
                                    Ok(info_result)=>if let Some(query)=query {outbox.server_info_result(&query,&info_result);},
                                    Err(error)=>{if publish_scope_transition(&error,&mut session,&outbox,&mut held,&mut modal) {break;}outbox.end(public_class(&error));return;}
                                }
                            }
                        },
                        500 => if let Some(query)=oteryn_session::server_info::Query::decode(&command.payload) {outbox.server_info_result(&query,&result);},
                        463 => outbox.bar_item_cooldowns_result(item_scope, &result),
                        oteryn_session::animus_mastery::CAPABILITY_ANIMUS_MASTERY_XP_V1
                            if command.kind == oteryn_session::animus_mastery::COMMAND_TYPE_ANIMUS_MASTERY_XP_QUERY =>
                                outbox.animus_result(&result),
                        oteryn_session::animus_mastery::CAPABILITY_ANIMUS_MASTERY_XP_V1 =>
                            outbox.bestiary_animus_xp_result(&command, &result),
                        oteryn_session::daily_reward::CAPABILITY_DAILY_REWARD_ACCESS_V1
                            if command.kind == oteryn_session::daily_reward::details::COMMAND_TYPE_WITH_RESET =>
                                outbox.daily_reward_details_result(&result),
                        oteryn_session::property_services::loop_training::CAPABILITY_OFFLINE_TRAINING_CHOICE_V1
                            if outbox.training_choice_result(&command, &result) =>
                        {
                            outbox.logged_out();
                            return;
                        }
                        _ => {
                            if let Some(reply) = cyclopedia_reply {
                                outbox.cyclopedia_reply(reply, &result);
                            } else {
                                feature_result::apply_feature_result(&outbox, &command, &result);
                            }
                        },
                    }
                    if !publish(&mut session, &outbox, &mut held) {
                        outbox.apply_live_status(&command, &result);
                    }
                    // The exchange can drain own-actor motion received before the reply.
                    if mount_accepted {
                        outbox.mount_result(result.status);
                    }
                    continue;
                }
                Err(error) => {
                    if matches!(error, oteryn_session::SessionError::LogoutInterrupted { sent: true })
                        && oteryn_session::GatedCommandResult::is_proficiency_mutation(command.kind)
                        && command.capability == 195 {
                        let mut mailbox = super::mailbox::lock(&outbox.0);
                        if !mailbox.owns_exchange_slot(ExchangeSlot::Proficiency) {
                            mailbox.weapon_proficiency.invalidate_observation();
                        }
                    }
                    error
                }
            }},
            Ok(PlayCommand::BrowseFieldMove(intent)) => match session.move_item(oteryn_client_runtime::inventory::MoveRequest {source:intent.source,destination:intent.destination,count:None}).await {
                Ok(response) => {
                    outbox.browse_field_moved(response);
                    publish(&mut session, &outbox, &mut held);
                    continue;
                }
                Err(error) => error,
            },
            Ok(PlayCommand::ServerMechanic(request)) => match session.server_mechanic(&request).await {
                Ok(response) => {
                    match request.capability {
                        290 if request.command_type==505 => outbox.cast_chat_result(&response),
                        290 => outbox.cast_control_result(&response),
                        291 => outbox.cast_chat_result(&response),
                        292 => outbox.cast_consent_result(&response),
                        63 if request.command_type==oteryn_client_runtime::coin_market::COMMAND => outbox.coin_market_result(&response),
                        64 => outbox.target_move_result(&request, &response),
                        82 => outbox.creature_push_result(&response),
                        98 | 132 | 200 | 232 | 285 => outbox.discovery_result(request.capability, &response),
                        9 | 507 | oteryn_session::highscores_catalogue::CAPABILITY_BATTLEYE => outbox.highscores_result(&response),
                        17 if request.command_type == oteryn_session::battle_metadata::COMMAND_TYPE_BATTLE_METADATA_QUERY => outbox.battle_metadata_result(&response),
                        14 => outbox.browse_field_result(&response),
                        152 => outbox.item_forge_result(&response),
                        153 => outbox.depot_search_result(&response),
                        154 if request.command_type==oteryn_client_runtime::coin_transfer::COMMAND => outbox.coin_gift_result(&response),
                        154 | 479 => outbox.store_result(&response),
                        15 if request.command_type == oteryn_client_runtime::world_interaction::world_object::COMMAND_TYPE_USE_INTENT =>
                            outbox.store_lamp_result(&response),
                        450 if request.command_type == oteryn_client_runtime::server_modal::COMMAND_TYPE_HIRELING_STORE_SELECTION => outbox.store_result(&response),
                        179 => outbox.hotkey_equip_result(&response),
                        230 => outbox.browse_field_result(&response),
                        oteryn_client_runtime::cui3::store::browse::CAPABILITY_HOME_V1
                        | oteryn_client_runtime::cui3::store::CAPABILITY_NAME_INPUT_V1 =>
                            outbox.store_extension_result(request.command_type, &response),
                        _ => {}
                    }
                    publish(&mut session, &outbox, &mut held);
                    continue;
                }
                Err(error) if matches!(request.capability, 9 | 507)
                    && outbox.highscores_refusal(&error) => {
                        publish(&mut session, &outbox, &mut held);
                        continue;
                    },
                Err(error) => error,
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
                    let list_only = decode_quest_log_query(&payload) == Ok(QuestLogQuery::ListOnly);
                    // ListOnly carries the list in its reply and reads no trailing
                    // delta. Publish earlier lines before installing the newer list.
                    if list_only && publish(&mut session, &outbox, &mut held) {
                        continue;
                    }
                    outbox.quest_result(&result);
                    let query=oteryn_session::server_info::Query::Quests;
                    if !outbox.logout_pending()
                        && let Some(info_command)=outbox.server_info_command(query.clone()) {
                        match session.feature(&info_command).await {
                            Ok(info_result)=>outbox.server_info_result(&query,&info_result),
                            Err(error)=>{if publish_scope_transition(&error,&mut session,&outbox,&mut held,&mut modal) {continue;}outbox.end(public_class(&error));return;}
                        }
                    }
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
            #[cfg(any(test, bevy_shell))]
            Ok(PlayCommand::StashPrices { row, serial }) => match outbox.stash_show_prices(&mut session, row, serial).await {
                Ok(()) => {
                    publish(&mut session, &outbox, &mut held);
                    continue;
                }
                Err(error) => error,
            },
            Ok(PlayCommand::Stash(command)) => match outbox.stash_execute(&mut session, &command).await {
                Ok(response) => {
                    outbox.stash_result(&response);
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
            Ok(PlayCommand::Step(direction)) => {
                let started = std::time::Instant::now();
                match session.step(step_direction(direction)).await {
                    Ok(outcome) => {
                        outbox.performance_command_result(started.elapsed());
                        let detail = session.refusal_detail().map(|detail| detail.reference_message());
                        outbox.action_feedback(detail.or_else(|| match outcome.disposition {
                            oteryn_session::StepDisposition::Moved => None,
                            oteryn_session::StepDisposition::Blocked => Some(tr!("The way is blocked.")),
                            oteryn_session::StepDisposition::Rejected => Some(tr!("Movement refused.")),
                            oteryn_session::StepDisposition::TooEarly => Some(tr!("Wait before moving again.")),
                        }));
                        outbox.stepped(outcome);
                        publish(&mut session, &outbox, &mut held);
                        continue;
                    }
                    Err(error) => error,
                }
            }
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
                    if !outbox.owns_exchange_slot(ExchangeSlot::Modal) {
                        reset_modal(&session, &outbox, &mut modal);
                    }
                    outbox.logout_refused(refused);
                    publish(&mut session, &outbox, &mut held);
                    continue;
                }
                Err(error) => error,
            },
            Ok(PlayCommand::TaskBoard(command)) => match session.task_board(&command).await {
                Ok(response) => {
                    outbox.task_board_result(&response);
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
            Ok(PlayCommand::Imbue(command)) => match session.imbue(&command).await {
                Ok(response) => {
                    outbox.imbue_result(&response);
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
            Ok(PlayCommand::Party(request)) => match outbox.party_run(&mut session, &request).await {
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
            Err(tokio::sync::mpsc::error::TryRecvError::Empty) => match session.serve(IDLE_SLICE).await {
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
        if publish_scope_transition(&ended, &mut session, &outbox, &mut held, &mut modal) {
            recover_proficiency |= outbox.scope_waiting()
                || !matches!(
                    ended,
                    oteryn_session::SessionError::LogoutInterrupted { .. }
                );
            continue;
        }
        outbox.end(public_class(&ended));
        return;
    }
}

pub(super) async fn registered_exchange(
    session: &mut impl Stepper,
    exchange: &WireExchange<ExchangeCommand>,
) -> Result<ExchangeReply, oteryn_session::SessionError> {
    let progress = &exchange.progress;
    match &exchange.command {
        ExchangeCommand::Feature(command) => {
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
