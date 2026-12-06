use super::*;
use crate::play::feature_0199_cyclopedia_character::input::{ReplyFor, Window, queued_model_tabs};
use oteryn_client_runtime::cyclopedia_character::{CharacterTab, TabView, combat::CombatStats};
use oteryn_client_ui::cyclopedia_character::Intent;
use oteryn_input_actions::{ButtonState, KeyCode, Modifier, Modifiers, NormalizedInputEvent};
use oteryn_session::GatedCommandResult;
use std::collections::BTreeMap;

const WINDOW: &str = "0199-cyclopedia-character-open";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Event {
    Offence,
    Defence,
    ReplyAccepted,
    ReplyRefused,
    Close,
    Reopen,
    HandoffStart,
    InitComplete,
}

const EVENTS: [Event; 8] = [
    Event::Offence,
    Event::Defence,
    Event::ReplyAccepted,
    Event::ReplyRefused,
    Event::Close,
    Event::Reopen,
    Event::HandoffStart,
    Event::InitComplete,
];

#[derive(Debug, Clone, Copy)]
struct Request {
    tab: CharacterTab,
    opening: u32,
}

struct Model {
    opening: u32,
    open: bool,
    initializing: bool,
    queued: Option<Request>,
    flight: Option<Request>,
    published: Option<CharacterTab>,
}

impl Model {
    fn enqueue(&mut self, tab: CharacterTab) {
        self.queued = Some(Request {
            tab,
            opening: self.opening,
        });
    }

    fn step(&mut self, event: Event) -> Option<CharacterTab> {
        match event {
            Event::Offence if self.open => self.enqueue(CharacterTab::Offence),
            Event::Defence if self.open => self.enqueue(CharacterTab::Defence),
            Event::ReplyAccepted | Event::ReplyRefused => {
                if let Some(request) = self.flight.take()
                    && event == Event::ReplyAccepted
                    && self.open
                    && request.opening == self.opening
                {
                    self.published = Some(request.tab);
                }
            }
            Event::Close => {
                self.open = false;
                self.queued = None;
            }
            Event::Reopen if !self.open => {
                self.open = true;
                self.opening += 1;
                self.enqueue(CharacterTab::GeneralStats);
            }
            Event::HandoffStart => {
                if let Some(request) = self.flight.take()
                    && self.queued.is_none()
                    && self.open
                    && self.opening == request.opening
                {
                    self.queued = Some(request);
                }
                self.initializing = true;
                self.published = None;
            }
            Event::InitComplete => self.initializing = false,
            _ => {}
        }
        if self.initializing || self.flight.is_some() {
            return None;
        }
        self.flight = self.queued.take();
        self.flight.map(|request| request.tab)
    }
}

fn open_window(link: &PlayLink) -> Result<(), Error> {
    let shortcut = NormalizedInputEvent::Key {
        code: KeyCode::new(24)?,
        state: ButtonState::Pressed,
        modifiers: Modifiers::one(Modifier::Control),
        repeat: false,
    };
    assert!(link.window_toggle(WINDOW, &[shortcut]));
    assert!(link.cyclopedia_character_request(Intent::SelectTab(CharacterTab::GeneralStats)));
    Ok(())
}

fn request_tab(command: &PlayCommand) -> Option<CharacterTab> {
    let PlayCommand::Feature(command) = command else {
        return None;
    };
    if (command.capability, command.kind) != (199, 388) {
        return None;
    }
    oteryn_session::cyclopedia_character::decode_tab_request(&command.payload)
        .ok()
        .map(|request| request.tab)
}

fn reply(tab: CharacterTab, accepted: bool) -> Result<GatedCommandResult, Error> {
    let payload = if !accepted {
        Vec::new()
    } else if tab == CharacterTab::GeneralStats {
        TabView::GeneralStats(Default::default())
            .encode()
            .map_err(|error| format!("{error:?}"))?
    } else {
        let stats = CombatStats::new(tab, 1, 1, 1).map_err(|error| format!("{error:?}"))?;
        TabView::Combat(stats)
            .encode()
            .map_err(|error| format!("{error:?}"))?
    };
    Ok(GatedCommandResult {
        command_id: 1,
        server_sequence: 1,
        status: if accepted {
            CommandStatus::Accepted
        } else {
            CommandStatus::Rejected
        },
        payload,
    })
}

fn destination(generation: u8) -> Destination {
    let mut id = [generation; 16];
    id[6] = 0x70;
    id[8] = 0x80;
    let mut session = id;
    session[15] = generation.saturating_add(1);
    Destination {
        scope: ActivityScopeSnapshot {
            handoff: id,
            source_session: id,
            session,
            scope: ActivityScope::Instance {
                world: id,
                instance: id,
            },
            scope_generation: u64::from(generation),
            connection_generation: 1,
            lease_generation: u64::from(generation),
            selection: vec![117, 199],
            requires_ack: false,
        },
        events: Vec::new(),
        cooldown_snapshot: oteryn_session::ActorCooldownUpdate {
            value: oteryn_session::ActorCooldowns {
                server_now_ms: 1,
                rtt_ms: None,
                entries: vec![],
            },
            received_at: std::time::Instant::now(),
            snapshot: true,
        },
        queries: Default::default(),
        served: Default::default(),
    }
}

type Failures = BTreeMap<&'static str, (usize, Vec<Event>, String)>;

fn record(failures: &mut Failures, key: &'static str, events: &[Event], detail: String) {
    failures
        .entry(key)
        .and_modify(|(count, _, _)| *count += 1)
        .or_insert_with(|| (1, events.to_vec(), detail));
}

fn exercise(events: &[Event], failures: &mut Failures) -> Result<(), Error> {
    let (link, commands, outbox) = play_channel();
    let receiver = Arc::new(Mutex::new(commands));
    outbox.scope_receiver(&receiver);
    outbox.cyclopedia_character_initialize(true);
    open_window(&link)?;
    let initial = outbox.scope_command(&receiver)?;
    assert_eq!(request_tab(&initial), Some(CharacterTab::GeneralStats));
    let PlayCommand::Feature(initial) = initial else {
        unreachable!()
    };
    let mut flight = Some((
        CharacterTab::GeneralStats,
        outbox
            .start_cyclopedia_exchange(&initial)
            .ok_or("initial exchange")?,
    ));
    let mut model = Model {
        opening: 1,
        open: true,
        initializing: false,
        queued: None,
        flight: Some(Request {
            tab: CharacterTab::GeneralStats,
            opening: 1,
        }),
        published: None,
    };
    let mut pending_destination = None;
    let mut generation = 1;

    for (index, &event) in events.iter().enumerate() {
        let trace = &events[..=index];
        let was_open = model.open;
        let opening_before = Window::Character.opening(&lock(&link.mailbox));
        let expected_send = model.step(event);
        match event {
            Event::Offence | Event::Defence if was_open => {
                let tab = if event == Event::Offence {
                    CharacterTab::Offence
                } else {
                    CharacterTab::Defence
                };
                assert!(link.cyclopedia_character_request(Intent::SelectTab(tab)));
            }
            Event::ReplyAccepted | Event::ReplyRefused => {
                if let Some((tab, request)) = flight.take() {
                    let result = reply(tab, event == Event::ReplyAccepted)?;
                    let ReplyFor::Primary(id) = request else {
                        unreachable!()
                    };
                    let before = link.cyclopedia_character_panel();
                    outbox.cyclopedia_reply(ReplyFor::Primary(id.wrapping_add(1)), &result);
                    if link.cyclopedia_character_panel() != before {
                        record(
                            failures,
                            "reply resolved a different request",
                            trace,
                            format!("{tab:?}"),
                        );
                    }
                    outbox.cyclopedia_reply(request, &result);
                }
            }
            Event::Close if was_open => assert!(link.window_toggle(WINDOW, &[])),
            Event::Reopen if !was_open => open_window(&link)?,
            Event::HandoffStart => {
                generation += 1;
                let mut peer = destination(generation);
                assert!(outbox.scope_publish(&mut peer));
                link.scope_presented(peer.scope.session);
                assert!(outbox.scope_needs_initialize());
                // Pause at the production capability update that makes the tab controls usable.
                outbox.cyclopedia_character_initialize_with_gallery(true, false);
                flight = None;
                pending_destination = Some(peer);
            }
            Event::InitComplete => {
                if let Some(peer) = pending_destination.take() {
                    crate::play::session_initialize::initialize_scope(&peer, &outbox)?;
                }
            }
            _ => {}
        }

        let mut sent = None;
        if model.initializing {
            if !receiver
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .is_empty()
            {
                record(
                    failures,
                    "dispatch before initialization completed",
                    trace,
                    "channel has a command".into(),
                );
            }
        } else if let Ok(command) = outbox.scope_command(&receiver) {
            sent = request_tab(&command);
            if let PlayCommand::Feature(command) = command
                && let Some(tab) = sent
                && let Some(request) = outbox.start_cyclopedia_exchange(&command)
                && flight.replace((tab, request)).is_some()
            {
                record(
                    failures,
                    "more than one request in flight",
                    trace,
                    format!("{tab:?}"),
                );
            }
            if outbox.scope_command(&receiver).is_ok() {
                record(
                    failures,
                    "additional command on a busy channel",
                    trace,
                    format!("{sent:?}"),
                );
            }
        }
        if sent != expected_send {
            record(
                failures,
                "incorrect dispatch order or lost intent",
                trace,
                format!("sent {sent:?}, expected {expected_send:?}"),
            );
            if trace
                == [
                    Event::Offence,
                    Event::HandoffStart,
                    Event::Defence,
                    Event::InitComplete,
                    Event::ReplyAccepted,
                ]
            {
                record(
                    failures,
                    "round-9 Offence replay",
                    trace,
                    format!("sent {sent:?}, expected {expected_send:?}"),
                );
            }
        }
        let panel = link.cyclopedia_character_panel();
        let published = panel.combat.as_ref().map(CombatStats::tab).or_else(|| {
            panel
                .general
                .is_some()
                .then_some(CharacterTab::GeneralStats)
        });
        if published != model.published {
            record(
                failures,
                "incorrect publication",
                trace,
                format!("published {published:?}, expected {:?}", model.published),
            );
        }
        let mailbox = lock(&link.mailbox);
        let opening = Window::Character.opening(&mailbox);
        if opening.is_some() != model.open
            || (event == Event::HandoffStart && opening != opening_before)
        {
            record(
                failures,
                "opening changed without a window event",
                trace,
                format!("open {}", model.open),
            );
        }
        let queued = queued_model_tabs(&mailbox);
        let expected_queue = model
            .queued
            .map(|request| request.tab as u8)
            .into_iter()
            .collect::<Vec<_>>();
        if queued != expected_queue {
            record(
                failures,
                "queued intent differs",
                trace,
                format!("queued {queued:?}, expected {expected_queue:?}"),
            );
        }
    }
    Ok(())
}

#[test]
fn cyclopedia_window_lifecycle_matches_model_for_all_sequences_through_five_events()
-> Result<(), Error> {
    let mut failures = BTreeMap::new();
    let mut traces = 0;
    for length in 0..=5 {
        for mut number in 0..EVENTS.len().pow(length) {
            let mut events = Vec::with_capacity(length as usize);
            for _ in 0..length {
                events.push(EVENTS[number % EVENTS.len()]);
                number /= EVENTS.len();
            }
            exercise(&events, &mut failures)?;
            traces += 1;
        }
    }
    assert_eq!(traces, 37_449);
    assert!(failures.is_empty(), "{failures:#?}");
    Ok(())
}

#[test]
fn cyclopedia_summary_model_keeps_clicks_through_partial_capability_initialization()
-> Result<(), Error> {
    use oteryn_client_runtime::cyclopedia_character::items::{self, filtered};

    let mut failures = Vec::new();
    for inbox in [false, true] {
        for (published_199, filtered_selected) in
            [false, true].into_iter().flat_map(|published_199| {
                [false, true].map(|filtered_selected| (published_199, filtered_selected))
            })
        {
            let (link, commands, outbox) = play_channel();
            let receiver = Arc::new(Mutex::new(commands));
            outbox.scope_receiver(&receiver);
            outbox.cyclopedia_character_initialize(true);
            let shortcut = NormalizedInputEvent::Key {
                code: KeyCode::new(24)?,
                state: ButtonState::Pressed,
                modifiers: Modifiers::one(Modifier::Control),
                repeat: false,
            };
            assert!(link.window_toggle(WINDOW, &[shortcut]));
            let mut peer = destination(2);
            if filtered_selected {
                peer.scope.selection.push(filtered::CAPABILITY);
            }
            assert!(outbox.scope_publish(&mut peer));
            link.scope_presented(peer.scope.session);
            assert!(outbox.scope_needs_initialize());
            if published_199 {
                outbox.cyclopedia_character_initialize_with_gallery(true, false);
            }
            assert_eq!(link.cyclopedia_character_panel().selected, published_199);
            assert!(!link.cyclopedia_character_panel().holdings_selected);

            if inbox {
                link.store_inbox_set_open(true);
            } else {
                assert!(link.cyclopedia_character_request(Intent::Items));
            }
            assert!(
                receiver
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .is_empty()
            );
            crate::play::session_initialize::initialize_scope(&peer, &outbox)?;

            let expected = if filtered_selected {
                filtered::Query {
                    offset: 0,
                    search: String::new(),
                    location: None,
                }
                .encode()
                .map_err(|error| format!("{error:?}"))?
            } else {
                items::request(0)
            };
            let sent = outbox.scope_command(&receiver);
            if !matches!(&sent, Ok(PlayCommand::Feature(command)) if command.payload == expected) {
                failures.push(format!(
                    "handoff, 199 published={published_199}, click {}, complete init (506={filtered_selected}): {sent:?}",
                    if inbox { "Store Inbox" } else { "Items" },
                ));
            }
            assert!(outbox.scope_command(&receiver).is_err());
        }
    }
    assert!(failures.is_empty(), "{failures:#?}");
    Ok(())
}
use super::*;
use crate::play::feature_0199_cyclopedia_character::input::{ReplyFor, Window, queued_model_tabs};
use oteryn_client_runtime::cyclopedia_character::{CharacterTab, TabView, combat::CombatStats};
use oteryn_client_ui::cyclopedia_character::Intent;
use oteryn_input_actions::{ButtonState, KeyCode, Modifier, Modifiers, NormalizedInputEvent};
use oteryn_session::GatedCommandResult;
use std::collections::BTreeMap;

const WINDOW: &str = "0199-cyclopedia-character-open";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Event {
    Offence,
    Defence,
    ReplyAccepted,
    ReplyRefused,
    Close,
    Reopen,
    HandoffStart,
    InitComplete,
}

const EVENTS: [Event; 8] = [
    Event::Offence,
    Event::Defence,
    Event::ReplyAccepted,
    Event::ReplyRefused,
    Event::Close,
    Event::Reopen,
    Event::HandoffStart,
    Event::InitComplete,
];

#[derive(Debug, Clone, Copy)]
struct Request {
    tab: CharacterTab,
    opening: u32,
}

struct Model {
    opening: u32,
    open: bool,
    initializing: bool,
    queued: Option<Request>,
    flight: Option<Request>,
    published: Option<CharacterTab>,
}

impl Model {
    fn enqueue(&mut self, tab: CharacterTab) {
        self.queued = Some(Request {
            tab,
            opening: self.opening,
        });
    }

    fn step(&mut self, event: Event) -> Option<CharacterTab> {
        match event {
            Event::Offence if self.open => self.enqueue(CharacterTab::Offence),
            Event::Defence if self.open => self.enqueue(CharacterTab::Defence),
            Event::ReplyAccepted | Event::ReplyRefused => {
                if let Some(request) = self.flight.take()
                    && event == Event::ReplyAccepted
                    && self.open
                    && request.opening == self.opening
                {
                    self.published = Some(request.tab);
                }
            }
            Event::Close => {
                self.open = false;
                self.queued = None;
            }
            Event::Reopen if !self.open => {
                self.open = true;
                self.opening += 1;
                self.enqueue(CharacterTab::GeneralStats);
            }
            Event::HandoffStart => {
                if let Some(request) = self.flight.take()
                    && self.queued.is_none()
                    && self.open
                    && self.opening == request.opening
                {
                    self.queued = Some(request);
                }
                self.initializing = true;
                self.published = None;
            }
            Event::InitComplete => self.initializing = false,
            _ => {}
        }
        if self.initializing || self.flight.is_some() {
            return None;
        }
        self.flight = self.queued.take();
        self.flight.map(|request| request.tab)
    }
}

fn open_window(link: &PlayLink) -> Result<(), Error> {
    let shortcut = NormalizedInputEvent::Key {
        code: KeyCode::new(24)?,
        state: ButtonState::Pressed,
        modifiers: Modifiers::one(Modifier::Control),
        repeat: false,
    };
    assert!(link.window_toggle(WINDOW, &[shortcut]));
    assert!(link.cyclopedia_character_request(Intent::SelectTab(CharacterTab::GeneralStats)));
    Ok(())
}

fn request_tab(command: &PlayCommand) -> Option<CharacterTab> {
    let PlayCommand::Feature(command) = command else {
        return None;
    };
    if (command.capability, command.kind) != (199, 388) {
        return None;
    }
    oteryn_session::cyclopedia_character::decode_tab_request(&command.payload)
        .ok()
        .map(|request| request.tab)
}

fn reply(tab: CharacterTab, accepted: bool) -> Result<GatedCommandResult, Error> {
    let payload = if !accepted {
        Vec::new()
    } else if tab == CharacterTab::GeneralStats {
        TabView::GeneralStats(Default::default())
            .encode()
            .map_err(|error| format!("{error:?}"))?
    } else {
        let stats = CombatStats::new(tab, 1, 1, 1).map_err(|error| format!("{error:?}"))?;
        TabView::Combat(stats)
            .encode()
            .map_err(|error| format!("{error:?}"))?
    };
    Ok(GatedCommandResult {
        command_id: 1,
        server_sequence: 1,
        status: if accepted {
            CommandStatus::Accepted
        } else {
            CommandStatus::Rejected
        },
        payload,
    })
}

pub(super) fn destination(generation: u8) -> Destination {
    let mut id = [generation; 16];
    id[6] = 0x70;
    id[8] = 0x80;
    let mut session = id;
    session[15] = generation.saturating_add(1);
    Destination {
        scope: ActivityScopeSnapshot {
            handoff: id,
            source_session: id,
            session,
            scope: ActivityScope::Instance {
                world: id,
                instance: id,
            },
            scope_generation: u64::from(generation),
            connection_generation: 1,
            lease_generation: u64::from(generation),
            selection: vec![117, 199],
            requires_ack: false,
        },
        events: Vec::new(),
        cooldown_snapshot: oteryn_session::ActorCooldownUpdate {
            value: oteryn_session::ActorCooldowns {
                server_now_ms: 1,
                rtt_ms: None,
                entries: vec![],
            },
            received_at: std::time::Instant::now(),
            snapshot: true,
        },
        queries: Default::default(),
        served: Default::default(),
    }
}

type Failures = BTreeMap<&'static str, (usize, Vec<Event>, String)>;

fn record(failures: &mut Failures, key: &'static str, events: &[Event], detail: String) {
    failures
        .entry(key)
        .and_modify(|(count, _, _)| *count += 1)
        .or_insert_with(|| (1, events.to_vec(), detail));
}

fn exercise(events: &[Event], failures: &mut Failures) -> Result<(), Error> {
    let (link, commands, outbox) = play_channel();
    let receiver = Arc::new(Mutex::new(commands));
    outbox.scope_receiver(&receiver);
    outbox.cyclopedia_character_initialize(true);
    open_window(&link)?;
    let initial = outbox.scope_command(&receiver)?;
    assert_eq!(request_tab(&initial), Some(CharacterTab::GeneralStats));
    let PlayCommand::Feature(initial) = initial else {
        unreachable!()
    };
    let mut flight = Some((
        CharacterTab::GeneralStats,
        outbox
            .start_cyclopedia_exchange(&initial)
            .ok_or("initial exchange")?,
    ));
    let mut model = Model {
        opening: 1,
        open: true,
        initializing: false,
        queued: None,
        flight: Some(Request {
            tab: CharacterTab::GeneralStats,
            opening: 1,
        }),
        published: None,
    };
    let mut pending_destination = None;
    let mut generation = 1;

    for (index, &event) in events.iter().enumerate() {
        let trace = &events[..=index];
        let was_open = model.open;
        let opening_before = Window::Character.opening(&lock(&link.mailbox));
        let expected_send = model.step(event);
        match event {
            Event::Offence | Event::Defence if was_open => {
                let tab = if event == Event::Offence {
                    CharacterTab::Offence
                } else {
                    CharacterTab::Defence
                };
                assert!(link.cyclopedia_character_request(Intent::SelectTab(tab)));
            }
            Event::ReplyAccepted | Event::ReplyRefused => {
                if let Some((tab, request)) = flight.take() {
                    let result = reply(tab, event == Event::ReplyAccepted)?;
                    let ReplyFor::Primary(id) = request else {
                        unreachable!()
                    };
                    let before = link.cyclopedia_character_panel();
                    outbox.cyclopedia_reply(ReplyFor::Primary(id.wrapping_add(1)), &result);
                    if link.cyclopedia_character_panel() != before {
                        record(
                            failures,
                            "reply resolved a different request",
                            trace,
                            format!("{tab:?}"),
                        );
                    }
                    outbox.cyclopedia_reply(request, &result);
                }
            }
            Event::Close if was_open => assert!(link.window_toggle(WINDOW, &[])),
            Event::Reopen if !was_open => open_window(&link)?,
            Event::HandoffStart => {
                generation += 1;
                let mut peer = destination(generation);
                assert!(outbox.scope_publish(&mut peer));
                link.scope_presented(peer.scope.session);
                assert!(outbox.scope_needs_initialize());
                // Pause at the production capability update that makes the tab controls usable.
                outbox.cyclopedia_character_initialize_with_gallery(true, false);
                flight = None;
                pending_destination = Some(peer);
            }
            Event::InitComplete => {
                if let Some(peer) = pending_destination.take() {
                    crate::play::session_initialize::initialize_scope(&peer, &outbox)?;
                }
            }
            _ => {}
        }

        let mut sent = None;
        if model.initializing {
            if !receiver
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .is_empty()
            {
                record(
                    failures,
                    "dispatch before initialization completed",
                    trace,
                    "channel has a command".into(),
                );
            }
        } else if let Ok(command) = outbox.scope_command(&receiver) {
            sent = request_tab(&command);
            if let PlayCommand::Feature(command) = command
                && let Some(tab) = sent
                && let Some(request) = outbox.start_cyclopedia_exchange(&command)
                && flight.replace((tab, request)).is_some()
            {
                record(
                    failures,
                    "more than one request in flight",
                    trace,
                    format!("{tab:?}"),
                );
            }
            if outbox.scope_command(&receiver).is_ok() {
                record(
                    failures,
                    "additional command on a busy channel",
                    trace,
                    format!("{sent:?}"),
                );
            }
        }
        if sent != expected_send {
            record(
                failures,
                "incorrect dispatch order or lost intent",
                trace,
                format!("sent {sent:?}, expected {expected_send:?}"),
            );
            if trace
                == [
                    Event::Offence,
                    Event::HandoffStart,
                    Event::Defence,
                    Event::InitComplete,
                    Event::ReplyAccepted,
                ]
            {
                record(
                    failures,
                    "round-9 Offence replay",
                    trace,
                    format!("sent {sent:?}, expected {expected_send:?}"),
                );
            }
        }
        let panel = link.cyclopedia_character_panel();
        let published = panel.combat.as_ref().map(CombatStats::tab).or_else(|| {
            panel
                .general
                .is_some()
                .then_some(CharacterTab::GeneralStats)
        });
        if published != model.published {
            record(
                failures,
                "incorrect publication",
                trace,
                format!("published {published:?}, expected {:?}", model.published),
            );
        }
        let mailbox = lock(&link.mailbox);
        let opening = Window::Character.opening(&mailbox);
        if opening.is_some() != model.open
            || (event == Event::HandoffStart && opening != opening_before)
        {
            record(
                failures,
                "opening changed without a window event",
                trace,
                format!("open {}", model.open),
            );
        }
        let queued = queued_model_tabs(&mailbox);
        let expected_queue = model
            .queued
            .map(|request| request.tab as u8)
            .into_iter()
            .collect::<Vec<_>>();
        if queued != expected_queue {
            record(
                failures,
                "queued intent differs",
                trace,
                format!("queued {queued:?}, expected {expected_queue:?}"),
            );
        }
    }
    Ok(())
}

#[test]
fn cyclopedia_window_lifecycle_matches_model_for_all_sequences_through_five_events()
-> Result<(), Error> {
    let mut failures = BTreeMap::new();
    let mut traces = 0;
    for length in 0..=5 {
        for mut number in 0..EVENTS.len().pow(length) {
            let mut events = Vec::with_capacity(length as usize);
            for _ in 0..length {
                events.push(EVENTS[number % EVENTS.len()]);
                number /= EVENTS.len();
            }
            exercise(&events, &mut failures)?;
            traces += 1;
        }
    }
    assert_eq!(traces, 37_449);
    assert!(failures.is_empty(), "{failures:#?}");
    Ok(())
}

#[test]
fn cyclopedia_summary_model_keeps_clicks_through_partial_capability_initialization()
-> Result<(), Error> {
    use oteryn_client_runtime::cyclopedia_character::items::{self, filtered};

    let mut failures = Vec::new();
    for inbox in [false, true] {
        for filtered_selected in [false, true] {
            let (link, commands, outbox) = play_channel();
            let receiver = Arc::new(Mutex::new(commands));
            outbox.scope_receiver(&receiver);
            outbox.cyclopedia_character_initialize(true);
            let shortcut = NormalizedInputEvent::Key {
                code: KeyCode::new(24)?,
                state: ButtonState::Pressed,
                modifiers: Modifiers::one(Modifier::Control),
                repeat: false,
            };
            assert!(link.window_toggle(WINDOW, &[shortcut]));
            let mut peer = destination(2);
            if filtered_selected {
                peer.scope.selection.push(filtered::CAPABILITY);
            }
            assert!(outbox.scope_publish(&mut peer));
            link.scope_presented(peer.scope.session);
            assert!(outbox.scope_needs_initialize());
            outbox.cyclopedia_character_initialize_with_gallery(true, false);
            assert!(!link.cyclopedia_character_panel().holdings_selected);

            if inbox {
                link.store_inbox_set_open(true);
            } else {
                assert!(link.cyclopedia_character_request(Intent::Items));
            }
            assert!(
                receiver
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .is_empty()
            );
            crate::play::session_initialize::initialize_scope(&peer, &outbox)?;

            let expected = if filtered_selected {
                filtered::Query {
                    offset: 0,
                    search: String::new(),
                    location: None,
                }
                .encode()
                .map_err(|error| format!("{error:?}"))?
            } else {
                items::request(0)
            };
            let sent = outbox.scope_command(&receiver);
            if !matches!(&sent, Ok(PlayCommand::Feature(command)) if command.payload == expected) {
                failures.push(format!(
                    "handoff, negotiate 199, click {}, complete init (506={filtered_selected}): {sent:?}",
                    if inbox { "Store Inbox" } else { "Items" },
                ));
            }
            assert!(outbox.scope_command(&receiver).is_err());
        }
    }
    assert!(failures.is_empty(), "{failures:#?}");
    Ok(())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ActorRead {
    Journal,
    HudStamina,
    JournalJoinsHud,
}

#[derive(Clone, Copy)]
enum ActorExchange {
    Cyclopedia(ReplyFor),
    Hud(
        u64,
        oteryn_client_ui::cyclopedia_character::TabExtensions,
        bool,
    ),
}

fn actor_exchange(
    outbox: &Outbox,
    command: PlayCommand,
    read: ActorRead,
) -> Result<ActorExchange, Error> {
    match command {
        PlayCommand::Feature(command)
            if read == ActorRead::Journal
                && request_tab(&PlayCommand::Feature(command.clone()))
                    == Some(CharacterTab::GeneralStats) =>
        {
            Ok(ActorExchange::Cyclopedia(
                outbox
                    .start_cyclopedia_exchange(&command)
                    .ok_or("Journal exchange")?,
            ))
        }
        PlayCommand::HudStamina(id) if read != ActorRead::Journal => {
            let (extensions, speed) = outbox.hud_stamina_reply_format(id).ok_or("HUD exchange")?;
            Ok(ActorExchange::Hud(id, extensions, speed))
        }
        command => Err(format!("unexpected actor command {command:?}").into()),
    }
}

fn actor_reply(outbox: &Outbox, exchange: ActorExchange, result: &GatedCommandResult) {
    match exchange {
        ActorExchange::Cyclopedia(reply) => outbox.cyclopedia_reply(reply, result),
        ActorExchange::Hud(id, extensions, speed) => {
            outbox.hud_stamina_result(id, (extensions, speed), result);
        }
    }
}

fn actor_trace(read: ActorRead, interrupted: bool, accepted: bool) -> Result<(), Error> {
    use oteryn_session::cyclopedia_character::{GeneralStats, TabExtension};

    let (link, commands, outbox) = play_channel();
    let receiver = Arc::new(Mutex::new(commands));
    outbox.scope_receiver(&receiver);
    outbox.cyclopedia_character_initialize(true);
    outbox.cyclopedia_character_extensions(true, false);
    outbox.hud_stamina_initialize(true);
    #[cfg(bevy_shell)]
    let mut app = lifecycle_app(&link, true)?;
    #[cfg(bevy_shell)]
    if read != ActorRead::HudStamina {
        outbox.bevy_journal_spellbook_select();
        open_journal(&mut app, &outbox, &receiver)?;
    }
    if read != ActorRead::Journal {
        assert!(link.request_hud_stamina());
    } else {
        #[cfg(bevy_shell)]
        activate_text(&mut app, "My vocation")?;
        #[cfg(not(bevy_shell))]
        assert!(link.cyclopedia_character_request(Intent::OwnVocation));
    }
    let source = actor_exchange(&outbox, outbox.scope_command(&receiver)?, read)?;
    if read == ActorRead::JournalJoinsHud {
        #[cfg(bevy_shell)]
        activate_text(&mut app, "My vocation")?;
        #[cfg(not(bevy_shell))]
        assert!(link.cyclopedia_character_request(Intent::OwnVocation));
    }
    assert!(
        outbox.scope_command(&receiver).is_err(),
        "extra source exchange"
    );
    let mut result = reply(CharacterTab::GeneralStats, accepted)?;
    if accepted {
        result.payload = TabView::GeneralStats(GeneralStats {
            stamina_minutes: 125,
            ..Default::default()
        })
        .encode_extended(&TabExtension {
            vocation_id: Some(7),
            deaths: None,
        })
        .map_err(|error| format!("{error:?}"))?;
    }
    if !interrupted {
        actor_reply(&outbox, source, &result);
    }

    let mut peer = destination(2);
    peer.scope.selection.extend([449, 487]);
    assert!(outbox.scope_publish(&mut peer));
    link.scope_presented(peer.scope.session);
    assert!(outbox.scope_needs_initialize());
    assert!(
        outbox.scope_command(&receiver).is_err(),
        "dispatched before init"
    );
    crate::play::session_initialize::initialize_scope(&peer, &outbox)?;

    if interrupted {
        let command = outbox
            .scope_command(&receiver)
            .map_err(|_| "missing destination replay")?;
        let replay = actor_exchange(&outbox, command, read)?;
        // The old outcome must leave the new exchange and its Journal join intact.
        let refused = reply(CharacterTab::GeneralStats, false)?;
        actor_reply(&outbox, source, &refused);
        #[cfg(bevy_shell)]
        if read != ActorRead::HudStamina {
            open_journal(&mut app, &outbox, &receiver)?;
            assert!(has_text(
                &mut app,
                "Waiting for character vocation. Try again after character stats arrive."
            ));
        }
        actor_reply(&outbox, replay, &result);
    } else {
        assert!(
            outbox.scope_command(&receiver).is_err(),
            "completed read replayed"
        );
    }
    #[cfg(bevy_shell)]
    if read != ActorRead::HudStamina {
        if !interrupted {
            open_journal(&mut app, &outbox, &receiver)?;
        }
        app.update();
        if accepted {
            activate_text(&mut app, "My vocation")?;
            if !has_text(&mut app, "Elite Knight") {
                return Err("confirmed vocation did not reach the rendered filter".into());
            }
            let PlayCommand::Feature(query) = outbox.scope_command(&receiver)? else {
                return Err("expected filtered spellbook query".into());
            };
            assert_eq!(query.capability, 449);
        } else if !has_text(
            &mut app,
            "The server refused the character statistics request.",
        ) {
            return Err("Journal refusal was not rendered".into());
        }
    }
    assert!(
        outbox.scope_command(&receiver).is_err(),
        "extra destination exchange"
    );
    Ok(())
}

#[test]
fn actor_read_lifecycle_matches_model_at_handoff() {
    let mut failures = Vec::new();
    for read in [
        ActorRead::Journal,
        ActorRead::HudStamina,
        ActorRead::JournalJoinsHud,
    ] {
        for interrupted in [true, false] {
            for accepted in [true, false] {
                if let Err(error) = actor_trace(read, interrupted, accepted) {
                    failures.push(format!(
                        "{read:?}, started exchange, {}, handoff, init, {}: {error}",
                        if interrupted {
                            "interrupted"
                        } else {
                            "completed"
                        },
                        if accepted { "accepted" } else { "refused" },
                    ));
                }
            }
        }
    }
    assert!(failures.is_empty(), "{failures:#?}");
}

#[cfg(bevy_shell)]
fn lifecycle_app(link: &PlayLink, journal: bool) -> Result<bevy::prelude::App, Error> {
    crate::bevy_shell::lifecycle_app(
        PlayLink {
            owns_session: false,
            commands: link.commands.clone(),
            mailbox: link.mailbox.clone(),
        },
        journal,
    )
}

#[cfg(bevy_shell)]
fn open_journal(
    app: &mut bevy::prelude::App,
    outbox: &Outbox,
    receiver: &Arc<Mutex<tokio::sync::mpsc::UnboundedReceiver<PlayCommand>>>,
) -> Result<(), Error> {
    use oteryn_client_runtime::spell_catalog::spellbook_details::Page;

    crate::bevy_shell::lifecycle_open_journal(app);
    let PlayCommand::Feature(query) = outbox.scope_command(receiver)? else {
        return Err("expected Journal spellbook query".into());
    };
    assert_eq!(query.capability, 449);
    outbox.bevy_journal_spellbook_result(&GatedCommandResult {
        payload: Page {
            page: 0,
            total: 0,
            entries: vec![],
        }
        .encode()
        .ok_or("spellbook page")?,
        ..reply(CharacterTab::GeneralStats, true)?
    });
    app.update();
    Ok(())
}

#[cfg(bevy_shell)]
fn text_control(app: &mut bevy::prelude::App, label: &str) -> Option<bevy::prelude::Entity> {
    use bevy::prelude::*;
    app.world_mut()
        .query::<(&Text, &ChildOf)>()
        .iter(app.world())
        .find_map(|(text, parent)| (text.0 == label).then_some(parent.parent()))
}

#[cfg(bevy_shell)]
fn has_text(app: &mut bevy::prelude::App, label: &str) -> bool {
    use bevy::prelude::*;
    app.world_mut()
        .query::<&Text>()
        .iter(app.world())
        .any(|text| text.0 == label)
}

#[cfg(bevy_shell)]
fn activate_text(app: &mut bevy::prelude::App, label: &str) -> Result<(), Error> {
    let entity = text_control(app, label).ok_or_else(|| format!("missing control: {label}"))?;
    app.world_mut()
        .trigger(bevy::ui_widgets::Activate { entity });
    app.update();
    Ok(())
}

#[cfg(bevy_shell)]
#[test]
fn store_inbox_claim_lifecycle_matches_model_at_handoff() -> Result<(), Error> {
    use bevy::{ui::InteractionDisabled, ui_widgets::Activate};
    use oteryn_client_runtime::{cui3::store as wire, server_mechanic};

    let (link, commands, outbox) = play_channel();
    let receiver = Arc::new(Mutex::new(commands));
    outbox.scope_receiver(&receiver);
    outbox.store_initialize(true, false);
    let mut app = lifecycle_app(&link, false)?;
    let claim_list = |command| {
        matches!(command, Ok(PlayCommand::ServerMechanic(command))
            if command.command_type == wire::COMMAND_TYPE_STORE_INBOX_CLAIM
                && wire::decode_inbox_query(&command.payload) == Some(None))
    };
    let publish_list = |key, item_id| -> Result<(), Error> {
        let payload = wire::encode_inbox_entries(&[wire::StoreInboxEntry {
            fulfilment_unit_id: key,
            item_id,
        }])
        .map_err(|error| format!("{error:?}"))?;
        outbox.store_result(&server_mechanic::ServerMechanicResponse {
            command_id: 1,
            server_sequence: 1,
            status: server_mechanic::CommandStatus::Accepted,
            payload,
        });
        Ok(())
    };

    link.store_inbox_set_open(true);
    assert!(claim_list(outbox.scope_command(&receiver)));
    let opening = Window::Inbox.opening(&lock(&link.mailbox));
    assert!(opening.is_some());
    publish_list(destination(1).scope.session, 42)?;
    app.update();
    let stale = text_control(&mut app, "Claim item 42").ok_or("source claim control")?;
    assert!(app.world().get::<InteractionDisabled>(stale).is_none());

    let mut peer = destination(2);
    // Only claim-list traffic is relevant for this Store trace.
    peer.scope.selection = vec![117, 154];
    assert!(outbox.scope_publish(&mut peer));
    link.scope_presented(peer.scope.session);
    app.world_mut().trigger(Activate { entity: stale });
    link.pump_store_inbox_refresh();
    assert!(outbox.scope_command(&receiver).is_err());
    crate::play::session_initialize::initialize_scope(&peer, &outbox)?;
    assert_eq!(Window::Inbox.opening(&lock(&link.mailbox)), opening);
    app.world_mut().trigger(Activate { entity: stale });
    assert!(
        outbox.scope_command(&receiver).is_err(),
        "stale claim sent after init"
    );
    link.pump_store_inbox_refresh();
    assert!(
        claim_list(outbox.scope_command(&receiver)),
        "rendered claim list, handoff, init, refresh pump: missing fresh first-page query"
    );
    app.update();
    assert!(text_control(&mut app, "Claim item 42").is_none());

    publish_list(peer.scope.session, 43)?;
    app.update();
    assert!(text_control(&mut app, "Claim item 42").is_none());
    let fresh = text_control(&mut app, "Claim item 43").ok_or("destination claim control")?;
    assert!(app.world().get::<InteractionDisabled>(fresh).is_none());
    link.pump_store_inbox_refresh();
    assert!(
        outbox.scope_command(&receiver).is_err(),
        "repeated claim-list query"
    );
    app.world_mut().trigger(Activate { entity: fresh });
    let PlayCommand::ServerMechanic(claim) = outbox.scope_command(&receiver)? else {
        return Err("expected destination claim".into());
    };
    let request =
        wire::decode_inbox_claim_request(&claim.payload).map_err(|error| format!("{error:?}"))?;
    assert_eq!(
        request.fulfilment_unit_id,
        wire::StoreInboxEntry {
            fulfilment_unit_id: peer.scope.session,
            item_id: 43,
        }
        .claim_key()
    );
    Ok(())
}
