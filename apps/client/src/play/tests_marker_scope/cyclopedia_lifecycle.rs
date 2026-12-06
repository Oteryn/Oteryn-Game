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
    use oteryn_client_runtime::cyclopedia_character::{
        gallery,
        items::{self, filtered},
    };

    #[derive(Clone, Copy, Debug)]
    enum Read {
        Items,
        Inbox,
        Filter,
        Gallery,
    }

    let mut failures = Vec::new();
    for read in [Read::Items, Read::Inbox, Read::Filter, Read::Gallery] {
        for (published_199, extended_selected) in
            [false, true].into_iter().flat_map(|published_199| {
                [false, true].map(|extended_selected| (published_199, extended_selected))
            })
        {
            if matches!(read, Read::Filter) && !extended_selected {
                continue;
            }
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
            let gallery_selected = matches!(read, Read::Gallery) && extended_selected;
            let holdings_selected = !matches!(read, Read::Gallery) && extended_selected;
            if gallery_selected {
                peer.scope.selection.push(gallery::owned::CAPABILITY);
            }
            if holdings_selected {
                peer.scope.selection.push(filtered::CAPABILITY);
            }
            assert!(outbox.scope_publish(&mut peer));
            link.scope_presented(peer.scope.session);
            assert!(outbox.scope_needs_initialize());
            if published_199 {
                outbox.cyclopedia_character_initialize_with_gallery(true, gallery_selected);
            }
            assert_eq!(link.cyclopedia_character_panel().selected, published_199);
            assert!(!link.cyclopedia_character_panel().holdings_selected);

            let accepted = match read {
                Read::Inbox => {
                    link.store_inbox_set_open(true);
                    true
                }
                Read::Items => link.cyclopedia_character_request(Intent::Items),
                Read::Filter => {
                    link.cyclopedia_holdings_filter("sword", Some(items::Location::Stash))
                }
                Read::Gallery => link.cyclopedia_character_request(Intent::Appearances),
            };
            if !accepted {
                failures.push(format!(
                    "{read:?} click declined (199 published={published_199})"
                ));
            }
            assert!(
                receiver
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .is_empty()
            );
            crate::play::session_initialize::initialize_scope(&peer, &outbox)?;

            let expected = match read {
                Read::Gallery if gallery_selected => gallery::owned::Query {
                    offset: 0,
                    outfit_source: None,
                }
                .encode()
                .into(),
                Read::Gallery => gallery::request(0),
                Read::Filter => filtered::Query {
                    offset: 0,
                    search: "sword".into(),
                    location: Some(items::Location::Stash),
                }
                .encode()
                .map_err(|error| format!("{error:?}"))?,
                _ if holdings_selected => filtered::Query {
                    offset: 0,
                    search: String::new(),
                    location: None,
                }
                .encode()
                .map_err(|error| format!("{error:?}"))?,
                _ => items::request(0),
            };
            let sent = outbox.scope_command(&receiver);
            if !matches!(&sent, Ok(PlayCommand::Feature(command)) if command.payload == expected) {
                failures.push(format!(
                    "handoff, 199 published={published_199}, click {read:?}, complete init (extension={extended_selected}): {sent:?}",
                ));
            }
            assert!(outbox.scope_command(&receiver).is_err());
        }
    }
    assert!(failures.is_empty(), "{failures:#?}");
    Ok(())
}
