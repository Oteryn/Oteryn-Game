//! A committed scope replaces source projections and discards unsent source actions.
use super::feature_0199_cyclopedia_character::input::drain_cyclopedia_intents;
use super::{
    Outbox, PlayLink, PlayView, Stepper,
    mailbox::{self, lock},
};
use crate::combat_input::PlayCommand;
use oteryn_session::activity_scope::{ActivityScope, ActivityScopeSnapshot, decode_activity_scope};
use std::{
    future::Future,
    sync::{Arc, Mutex, PoisonError},
    task::Poll,
};
use tokio::sync::mpsc::{UnboundedReceiver, error::TryRecvError};

#[cfg(any(test, feature = "test-support"))]
#[path = "admission_tests.rs"]
mod admission_tests;
#[path = "panel_reads.rs"]
mod panel_reads;
pub(super) use panel_reads::{PanelRead, PendingPanelRead};

type Receiver = Arc<Mutex<UnboundedReceiver<PlayCommand>>>;
/// The session has ended, and each panel says so itself: only a chat editor waits for an answer.
pub(super) fn discard_commands(mailbox: &mut mailbox::Mailbox) {
    if let Some(receiver) = mailbox.command_receiver.upgrade() {
        let mut receiver = receiver.lock().unwrap_or_else(PoisonError::into_inner);
        while let Ok(command) = mailbox.next_command(&mut receiver) {
            command.discard();
        }
    }
}

fn discard_source_commands(
    mailbox: &mut mailbox::Mailbox,
    receiver: &mut UnboundedReceiver<PlayCommand>,
) -> TryRecvError {
    loop {
        match mailbox.next_command(receiver) {
            Ok(command) => mailbox.settle_retired_scope(command),
            Err(error) => return error,
        }
    }
}

/// Hands every queued request back after a refused logout.
pub(super) fn settle_commands(mailbox: &mut mailbox::Mailbox) {
    if let Some(receiver) = mailbox.command_receiver.upgrade() {
        let mut receiver = receiver.lock().unwrap_or_else(PoisonError::into_inner);
        while let Ok(command) = mailbox.next_command(&mut receiver) {
            mailbox.settle_unsent(command, mailbox::logout::unsent::Fate::NotSent);
        }
    }
}

pub(super) fn discard_scope_commands(mailbox: &mut mailbox::Mailbox) {
    if let Some(receiver) = mailbox.command_receiver.upgrade() {
        let mut receiver = receiver.lock().unwrap_or_else(PoisonError::into_inner);
        discard_source_commands(mailbox, &mut receiver);
    }
}

impl mailbox::Mailbox {
    /// The oldest unsent command, also when an idle wait already took it out of the receiver.
    pub(super) fn next_command(
        &mut self,
        receiver: &mut UnboundedReceiver<PlayCommand>,
    ) -> Result<PlayCommand, TryRecvError> {
        self.early_command
            .take()
            .map_or_else(|| receiver.try_recv(), Ok)
    }
}

impl Outbox {
    /// Completes once a command or a registered exchange is waiting to be sent.
    pub(super) fn next_request(
        &self,
        receiver: &Receiver,
    ) -> impl Future<Output = ()> + Send + use<> {
        let (outbox, receiver) = (self.clone(), Arc::clone(receiver));
        let queued = lock(&self.0).exchange_queued();
        async move {
            let command = std::future::poll_fn(|cx| {
                let mut mailbox = lock(&outbox.0);
                if mailbox.early_command.is_some() {
                    return Poll::Ready(());
                }
                let mut receiver = receiver.lock().unwrap_or_else(PoisonError::into_inner);
                receiver
                    .poll_recv(cx)
                    .map(|command| mailbox.early_command = command)
            });
            tokio::select! {
                () = command => {}
                () = queued.notified() => {}
            }
        }
    }
    pub(super) fn scope_receiver(&self, receiver: &Receiver) {
        lock(&self.0).command_receiver = Arc::downgrade(receiver);
    }
    pub(super) fn scope_command(&self, receiver: &Receiver) -> Result<PlayCommand, TryRecvError> {
        // Both paths take mailbox then receiver; no lock lives across an await.
        let mut mailbox = lock(&self.0);
        let mut receiver = receiver.lock().unwrap_or_else(PoisonError::into_inner);
        #[cfg(bevy_shell)]
        crate::play_trace::actions::depth(receiver.len());
        if mailbox.scope_pending {
            return Err(discard_source_commands(&mut mailbox, &mut receiver));
        }
        if mailbox.activity_reset_commands && !mailbox.logout_pending() {
            discard_source_commands(&mut mailbox, &mut receiver);
        }
        if mailbox.logout_pending() {
            return mailbox.receive_logout(&mut receiver);
        }
        if let Some(logout) = mailbox.receive_carried_logout() {
            mailbox.activity_reset_commands = false;
            return Ok(logout);
        }
        if !mailbox.activity_reset_commands
            && let Some(refresh) = mailbox.take_hireling_management_refresh()
        {
            return Ok(PlayCommand::Feature(refresh));
        }
        if !mailbox.activity_reset_commands
            && mailbox
                .chat
                .console
                .guests
                .take_refresh(std::time::Instant::now())
        {
            return Ok(PlayCommand::Guild(
                oteryn_client_runtime::guild::GuildCommand::GuestRooms,
            ));
        }
        if !mailbox.activity_reset_commands
            && let Some(refresh) =
                oteryn_client_ui::team_finder::refresh(&mut mailbox.discovery.teams)
        {
            return Ok(PlayCommand::ServerMechanic(refresh));
        }
        let retiring = mailbox.activity_reset_commands;
        drain_cyclopedia_intents(&mut mailbox);
        let command = super::feature_local_death_respawn::protocol::receive_command(
            &mut mailbox,
            &mut receiver,
        );
        if retiring {
            drain_cyclopedia_intents(&mut mailbox);
        }
        mailbox.drain_panel_reads();
        command
    }
    pub(super) fn scope_needs_initialize(&self) -> bool {
        lock(&self.0).scope_initialize
    }

    pub(super) fn scope_initialized(&self) {
        let mut mailbox = lock(&self.0);
        mailbox.scope_initialize = false;
        drain_cyclopedia_intents(&mut mailbox);
        mailbox.drain_panel_reads();
    }

    pub(super) fn scope_waiting(&self) -> bool {
        let mailbox = lock(&self.0);
        mailbox.scope_pending || mailbox.scope_initialize
    }

    pub(super) fn take_scope_modal_reset(&self) -> bool {
        std::mem::take(&mut lock(&self.0).scope_reset_modal)
    }

    pub(super) fn reset_unbound_scope(&self) {
        let mut mailbox = lock(&self.0);
        retire_source_requests(&mut mailbox, None);
        mailbox.reset_server_message_namespace();
        mailbox.activity_reset_commands = true;
    }

    pub(super) fn scope_publish<T: Stepper>(&self, session: &mut T) -> bool {
        let scope = session
            .feature_snapshot(99)
            .and_then(|bytes| decode_activity_scope(&bytes).ok());
        let binding = session
            .game_session_id()
            .or_else(|| scope.as_ref().map(|scope| scope.session));
        let scope = scope.filter(|scope| Some(scope.session) == binding);
        let mut mailbox = lock(&self.0);
        let reset = binding.is_some()
            && binding != mailbox.scope_session
            && (mailbox.scope_session.is_some() || scope.is_some());
        if reset {
            let reset_modal = mailbox.scope_session.is_some();
            let admission_reads = if reset_modal {
                Default::default()
            } else {
                mailbox.take_open_panel_reads()
            };
            reset_scope(&mut mailbox, binding, scope, session);
            mailbox.restore_panel_reads(admission_reads);
            mailbox.scope_reset_modal = reset_modal;
        }
        mailbox.scope_session = binding.or(mailbox.scope_session);
        if !mailbox.scope_pending {
            return false;
        }
        mailbox.push_events(session.drain());
        mailbox.own_identity(session.own_identity());
        mailbox.appearances(session.visible_appearances());
        // An empty world counts too: the last creature may leave before the destination shows.
        mailbox.entities(session.entities_changed(&[]).unwrap_or_default());
        if reset {
            #[cfg(any(test, feature = "test-support"))]
            BEFORE_SCOPE_MARKER.with(|hook| {
                if let Some(check) = hook.take() {
                    check();
                }
            });
            mailbox.pushed.scope_session = binding;
            mailbox.pushed.scope_changed = true;
            mailbox.pushed.activity_scope = mailbox.activity_scope.clone();
            mailbox.world_context.pending = true;
        }
        true
    }
}
pub(super) fn retire_source_requests(
    mailbox: &mut mailbox::Mailbox,
    destination: Option<[u8; 16]>,
) -> bool {
    if !mailbox.commit_exchange_handoff(destination) {
        return false;
    }
    if let Some(launcher) = &mailbox.connection.coin_shop {
        launcher.cancel_active();
    }
    true
}

fn reset_scope<T: Stepper>(
    mailbox: &mut mailbox::Mailbox,
    binding: Option<[u8; 16]>,
    scope: Option<ActivityScopeSnapshot>,
    session: &T,
) {
    let receiver = mailbox.command_receiver.clone();
    let early_command = mailbox.early_command.take();
    let achievements = mailbox.achievement_notices.clone();
    let shared_frontend = mailbox.shared_frontend;
    let traffic = mailbox.traffic.take();
    let character = std::mem::take(&mut mailbox.party.own_character_name);
    let chat_mode = match mailbox.chat.console.mode {
        oteryn_client_ui::chat::ComposerMode::Temporary => {
            oteryn_client_ui::chat::ComposerMode::Off
        }
        mode => mode,
    };
    #[cfg(bevy_shell)]
    let look_receipt = mailbox.look_receipt;
    let hud_resource = mailbox.hud_resource.for_destination();
    let own_vocation_id = mailbox.cyclopedia_character.own_vocation_id;
    use super::mailbox::logout::ExchangeSlot;
    let carry_stash_receipt = binding.is_some() && mailbox.owns_exchange_slot(ExchangeSlot::Stash);
    retire_source_requests(mailbox, binding);
    let stash_receipt = carry_stash_receipt
        .then(|| mailbox.stash_receipt_feedback.take())
        .flatten();
    let mut world_field = (!mailbox.owns_exchange_slot(ExchangeSlot::House))
        .then(|| std::mem::take(&mut mailbox.properties.house.fields[0]));
    if let Some(scope) = &scope {
        let world = match scope.scope {
            ActivityScope::Channel { world, channel } => {
                mailbox.connection.channel_current = Some(channel);
                world
            }
            ActivityScope::Instance { world, .. } => world,
        };
        if let Some(field) = &mut world_field {
            field.clear();
            for (index, byte) in world.iter().enumerate() {
                if [4, 6, 8, 10].contains(&index) {
                    field.push('-');
                }
                use std::fmt::Write;
                let _ = write!(field, "{byte:02x}");
            }
        }
    }
    // The registered terminal reducer runs during retirement and can settle the receipt here.
    let house_transfer =
        (scope.is_none() && !mailbox.owns_exchange_slot(ExchangeSlot::HouseTransfer)).then(|| {
            (
                std::mem::take(&mut mailbox.properties.house_transfer.summary),
                std::mem::take(&mut mailbox.properties.house_transfer.feedback),
                std::mem::take(&mut mailbox.properties.house_transfer.fields[0]),
            )
        });
    let own_statistics = mailbox.cyclopedia_character.own_statistics;
    mailbox.reset_scope_state();
    mailbox.stash.feedback = stash_receipt;
    mailbox.hud_resource = hud_resource;
    mailbox.cyclopedia_character.own_vocation_id = own_vocation_id;
    mailbox.cyclopedia_character.own_statistics = own_statistics;
    // Seed the destination clock before draining events for the destination.
    if let Some(snapshot) = session.actor_cooldown_snapshot() {
        mailbox.spell_bar.apply_cooldowns(&snapshot);
    }
    mailbox.project_world_channels();
    mailbox.shared_frontend = shared_frontend;
    mailbox.traffic = traffic;
    mailbox.party.own_character_name = character;
    if let Some(field) = world_field {
        mailbox.properties.house.fields[0] = field;
    }
    if let Some((summary, feedback, key)) = house_transfer {
        mailbox.properties.house_transfer.summary = summary;
        mailbox.properties.house_transfer.feedback = feedback;
        mailbox.properties.house_transfer.fields[0] = key;
    }
    mailbox.notices.guide = oteryn_client_ui::tutorial_notices::GuideProgress {
        selected: session.feature_selected(
            oteryn_session::cyclopedia_character::guide::CAPABILITY_GUIDE_PROGRESS_V1,
        ),
        ..Default::default()
    };
    mailbox.notices.tutorial_selected = session.feature_selected(31);
    // A legacy House handoff keeps the negotiated selection (house_handoff.rs checks it) and
    // sends no ActivityScope delta, so restore the structured-spell flag from the selection.
    mailbox.bar_actions.parameters_selected = session
        .feature_selected(oteryn_session::actor_spell_v2::CAPABILITY_ACTOR_SPELL_PARAMETERS_V2);
    mailbox.notices.save_selected = session.feature_selected(75);
    mailbox.chat.console.mode = chat_mode;
    #[cfg(bevy_shell)]
    {
        mailbox.look_receipt = look_receipt;
    }
    mailbox.command_receiver = receiver;
    mailbox.early_command = early_command;
    mailbox.achievement_notices = achievements;
    mailbox.activity_scope = scope;
    mailbox.scope_pending = true;
    mailbox.world_context.pending = true;
}

impl PlayLink {
    pub(super) fn unbound_scope_presented(&self) {
        lock(&self.mailbox).present_exchange_destination(None);
    }

    pub(super) fn scope_presented(&self, session: [u8; 16]) {
        let mut mailbox = lock(&self.mailbox);
        mailbox.present_exchange_destination(Some(session));
        if mailbox.scope_pending
            && mailbox
                .scope_session
                .or_else(|| mailbox.activity_scope.as_ref().map(|scope| scope.session))
                == Some(session)
        {
            discard_scope_commands(&mut mailbox);
            // This presentation already drained the retired namespace. A later
            // legacy drain would discard the first fresh destination command.
            mailbox.activity_reset_commands = false;
            mailbox.scope_pending = false;
            mailbox.world_context.pending = false;
            mailbox.scope_initialize = true;
        }
    }
}
impl PlayView {
    pub(super) fn apply_activity_scope(
        &mut self,
        scope: &ActivityScopeSnapshot,
    ) -> Result<(), oteryn_renderer::BatchError> {
        self.inputs.clear();
        self.steps.long_walk = None;
        self.steps.wanted = None;
        self.cancel_touch_controls();
        self.in_flight = false;
        self.cursor_spell = None;
        self.creature_drag = Default::default();
        self.entities.clear();
        self.appearances.clear();
        self.ground_items.clear();
        self.scenery.clear();
        self.other_floor_items.clear();
        self.markers.clear();
        self.visuals.clear();
        self.sounds.clear();
        self.scene.clear_target()?;
        self.scene.set_drome_hazards(Vec::new())?;
        self.world_weather = None;
        self.world_clock = None;
        self.served_channel = None;
        self.movement = Default::default();
        self.world_context_feedback = None;
        self.combat_line = None;
        self.logout_line = None;
        self.server_messages.clear();
        self.battle_instinct = None;
        self.battle_instinct_refresh = None;
        self.action_line = Some(match scope.scope {
            ActivityScope::Instance { .. } => "Entered boss instance",
            ActivityScope::Channel { .. } => "Returned to channel",
        });
        Ok(())
    }
}

#[cfg(any(test, feature = "test-support"))]
mod tests {
    use super::*;
    use crate::input::StepDir;

    fn id(value: u8) -> [u8; 16] {
        let mut id = [value; 16];
        id[6] = 0x70;
        id[8] = 0x80;
        id
    }

    fn pending(link: &PlayLink) -> [u8; 16] {
        let scope = ActivityScopeSnapshot {
            handoff: id(1),
            source_session: id(2),
            session: id(3),
            scope: ActivityScope::Instance {
                world: id(4),
                instance: id(5),
            },
            scope_generation: 1,
            connection_generation: 1,
            lease_generation: 1,
            selection: vec![117],
            requires_ack: false,
        };
        assert!(oteryn_session::activity_scope::encode_activity_scope(&scope).is_ok());
        let session = scope.session;
        let mut mailbox = lock(&link.mailbox);
        mailbox.activity_scope = Some(scope);
        mailbox.scope_pending = true;
        mailbox.activity_reset_commands = true;
        session
    }

    #[test]
    fn s6fu1_house_scope_reset_preserves_confirmed_raid_subscription() {
        let (link, _, _) = crate::play::play_channel();
        let mut mailbox = lock(&link.mailbox);
        mailbox.properties.raid_schedule.announcements = Some(false);
        assert!(mailbox.commit_exchange_handoff(None));
        mailbox.reset_scope_state();
        assert_eq!(mailbox.properties.raid_schedule.announcements, Some(false));
    }

    #[cfg(bevy_shell)]
    #[test]
    fn store_history_hotkey_is_atomic_across_first_scope_reset()
    -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
        use crate::play::{
            feature_0011_world_interaction::protocol::use_receipts::identity,
            feature_0154_store::input::STORE_HISTORY_OPEN_BOUNDARY,
            tests::tests_audit::wire_admission_with_scope,
        };

        std::thread::Builder::new().stack_size(64 << 20).spawn(|| {
            tokio::runtime::Builder::new_current_thread().enable_all().start_paused(true).build()?
                .block_on(async {
                    use oteryn_client_runtime::cui3::store::browse;

                    for home in [false, true] {
                        let mut caps = vec![6, 117, 154, 285];
                        if home {
                            caps.push(browse::CAPABILITY_HOME_V1);
                        }
                        let scope = ActivityScopeSnapshot {
                            handoff: identity(9),
                            source_session: identity(8),
                            session: identity(1),
                            scope: ActivityScope::Channel { world: identity(20), channel: identity(21) },
                            scope_generation: 1,
                            connection_generation: 1,
                            lease_generation: 1,
                            selection: caps.to_vec(),
                            requires_ack: false,
                        };
                        let (session, _peer) = wire_admission_with_scope(1, &caps, None, Some(scope)).await?;
                        let mut session = session?;
                        let (link, mut commands, outbox) = crate::play::play_channel();
                        outbox.begin_exchange_admission();
                        if home {
                            outbox.bevy_store_home_initialize();
                        } else {
                            outbox.bevy_store_initialize();
                        }
                        let worker = outbox.clone();
                        STORE_HISTORY_OPEN_BOUNDARY.with(|hook| {
                            hook.replace(Some(Box::new(move || {
                                assert!(worker.scope_publish(&mut session));
                                if home {
                                    worker.bevy_store_home_initialize();
                                } else {
                                    worker.bevy_store_initialize();
                                }
                            })));
                        });
                        link.store_open_history();
                        link.scope_presented(identity(1));
                        outbox.scope_initialized();
                        assert_eq!(link.store_panel().page, oteryn_client_ui::store::StorePage::History);
                        if home {
                            assert!(matches!(commands.try_recv()?, PlayCommand::ServerMechanic(read) if read.command_type == browse::COMMAND_TYPE_RECENT));
                            assert!(matches!(commands.try_recv()?, PlayCommand::ServerMechanic(read) if read.command_type == browse::COMMAND_TYPE_BANNERS));
                        } else {
                            assert!(matches!(commands.try_recv()?, PlayCommand::ServerMechanic(read) if read.command_type == browse::COMMAND_TYPE));
                        }
                        assert!(matches!(commands.try_recv()?, PlayCommand::ServerMechanic(read) if read.command_type == 501));
                        assert!(commands.try_recv().is_err());
                    }
                    Ok(())
                })
        })?.join().map_err(|_| "Store History admission scenario panicked")?
    }

    #[test]
    fn m25_presented_scope_preserves_first_destination_step_after_legacy_reset() {
        let (link, commands, outbox) = crate::play::play_channel();
        let receiver = Arc::new(Mutex::new(commands));
        outbox.scope_receiver(&receiver);
        assert!(link.try_ordered_step(StepDir::North));
        let session = pending(&link);
        assert!(lock(&link.mailbox).commit_exchange_handoff(Some(session)));
        link.scope_presented(session);
        outbox.scope_initialized();
        link.request(StepDir::South);
        let direction = outbox
            .scope_command(&receiver)
            .ok()
            .and_then(|marker| link.fixture_step_command(marker));
        assert_eq!(direction, Some(StepDir::South));
        assert!(matches!(
            outbox.scope_command(&receiver),
            Err(TryRecvError::Empty)
        ));
    }

    #[test]
    fn a_logout_overtaken_by_a_handoff_is_sent_in_the_destination() {
        for bound in [false, true] {
            let (link, commands, outbox) = crate::play::play_channel();
            let receiver = Arc::new(Mutex::new(commands));
            outbox.scope_receiver(&receiver);
            link.request_logout();
            if bound {
                let session = pending(&link);
                {
                    let mut mailbox = lock(&link.mailbox);
                    assert!(mailbox.commit_exchange_handoff(Some(session)));
                    mailbox.activity_reset_commands = true;
                }
                assert!(outbox.scope_command(&receiver).is_err());
                link.scope_presented(session);
                outbox.scope_initialized();
            } else {
                outbox.reset_unbound_scope();
            }
            assert!(!outbox.logout_pending());
            assert!(outbox.logout_waits(), "reads of the client would go first");
            assert_eq!(outbox.scope_command(&receiver), Ok(PlayCommand::Logout));
            assert!(outbox.logout_pending());
            // It leaves once; a refusal does not repeat it.
            outbox.logout_refused(None);
            assert!(!outbox.logout_waits());
            assert_eq!(outbox.scope_command(&receiver), Err(TryRecvError::Empty));
        }
    }

    #[test]
    fn a_connection_lost_before_the_carried_logout_leaves_is_no_reconnect() {
        use crate::play::PlayEnd;
        let (link, _commands, outbox) = crate::play::play_channel();
        link.request_logout();
        let session = pending(&link);
        assert!(lock(&link.mailbox).commit_exchange_handoff(Some(session)));
        assert!(!outbox.logout_pending());
        outbox.end_with_error(&oteryn_session::SessionError::Io(
            std::io::ErrorKind::ConnectionReset.into(),
        ));
        assert_eq!(
            link.delivered_end(PlayEnd::LoggedOut),
            PlayEnd::LogoutUnconfirmed
        );
    }

    #[test]
    fn a_handoff_keeps_the_console_and_the_first_one_the_training_window() {
        let (link, _, _) = crate::play::play_channel();
        let mut mailbox = lock(&link.mailbox);
        mailbox.chat.open = true;
        mailbox.properties.training.open = true;
        mailbox.properties.training.batch_summary = "Bo, 2 left".into();
        mailbox.reset_scope_state();
        assert!(mailbox.chat.open);
        assert!(mailbox.properties.training.open);
        assert_eq!(mailbox.properties.training.batch_summary, "Bo, 2 left");
        mailbox.scope_session = Some(id(1));
        mailbox.reset_scope_state();
        assert!(mailbox.chat.open);
        assert!(!mailbox.properties.training.open);
    }

    #[test]
    fn m25_wrong_presentation_cannot_release_scope_or_legacy_reset() {
        let (link, mut commands, _) = crate::play::play_channel();
        pending(&link);
        link.scope_presented(id(9));
        link.request(StepDir::South);
        assert!(matches!(commands.try_recv(), Err(TryRecvError::Empty)));
        let mailbox = lock(&link.mailbox);
        assert!(mailbox.scope_pending);
        assert!(mailbox.activity_reset_commands);
    }
}

#[cfg(any(test, feature = "test-support"))]
std::thread_local! {
    pub(in crate::play) static BEFORE_SCOPE_MARKER: std::cell::RefCell<Option<Box<dyn FnOnce()>>> =
        const { std::cell::RefCell::new(None) };
}

#[cfg(all(any(test, feature = "test-support"), bevy_shell))]
impl Outbox {
    pub fn fixture_begin_admission(&self) {
        self.begin_exchange_admission();
    }

    pub fn fixture_finish_admission(&self) {
        self.scope_initialized();
    }
}
