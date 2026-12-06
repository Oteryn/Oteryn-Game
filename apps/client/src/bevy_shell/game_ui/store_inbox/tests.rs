use super::*;
use crate::{
    bevy_shell::owner::ActivePlay,
    combat_input::PlayCommand,
    play::{Outbox, PlayView, play_channel},
};
use bevy::asset::AssetPlugin;
use oteryn_client_runtime::{
    cyclopedia_character::items::{Page, Row},
    raw_feature::{CommandStatus, GatedCommandResult},
};
type TestResult = Result<(), Box<dyn std::error::Error>>;
type Receiver = tokio::sync::mpsc::UnboundedReceiver<PlayCommand>;
fn fixture(selected: bool) -> Result<(App, Receiver, Outbox), Box<dyn std::error::Error>> {
    fixture_with(selected, |_| {})
}
fn fixture_with(
    selected: bool,
    configure: impl FnOnce(&mut App),
) -> Result<(App, Receiver, Outbox), Box<dyn std::error::Error>> {
    let (link, rx, outbox) = play_channel();
    outbox.bevy_cyclopedia_initialize(selected, false, false);
    let mut owner = HostOwner::new(None)?;
    let mut view = PlayView::new(oteryn_renderer::TileCoord::new(100, 100), 7, &[])?;
    view.use_shared_frontend();
    link.use_shared_frontend();
    owner.play = Some(ActivePlay { view, link });
    owner.phase = Phase::Playing;
    let mut app = App::new();
    app.add_plugins((MinimalPlugins, AssetPlugin::default()))
        .init_asset::<Font>()
        .init_asset::<Image>()
        .init_resource::<InputFocus>()
        .insert_non_send(owner)
        .add_systems(Startup, crate::bevy_shell::ui::setup);
    super::super::modal::install(&mut app);
    install(&mut app);
    configure(&mut app);
    app.world()
        .non_send::<HostOwner>()
        .play
        .as_ref()
        .ok_or("play")?
        .link
        .store_inbox_set_open(true);
    app.update();
    Ok((app, rx, outbox))
}
fn request(outbox: &Outbox, rx: &mut Receiver) -> Result<Vec<u8>, Box<dyn std::error::Error>> {
    let PlayCommand::Feature(c) = outbox.poll_cyclopedia_command(rx)? else {
        return Err("expected summary".into());
    };
    assert_eq!((c.capability, c.kind), (199, 388));
    Ok(c.payload)
}
fn reply(outbox: &Outbox, page: Page) -> TestResult {
    outbox.bevy_cyclopedia_result(&GatedCommandResult {
        command_id: 1,
        server_sequence: 1,
        status: CommandStatus::Accepted,
        payload: page.encode().map_err(|e| format!("{e:?}"))?,
    });
    Ok(())
}
fn texts(app: &mut App) -> Vec<String> {
    app.world_mut()
        .query::<&Text>()
        .iter(app.world())
        .map(|t| t.0.clone())
        .collect()
}
fn button(app: &mut App, kind: Kind) -> Result<Entity, Box<dyn std::error::Error>> {
    app.world_mut()
        .query::<(Entity, &Control)>()
        .iter(app.world())
        .find_map(|(e, c)| (c.kind == kind).then_some(e))
        .ok_or("button absent".into())
}
fn click(app: &mut App, kind: Kind) -> TestResult {
    let entity = button(app, kind)?;
    app.world_mut().trigger(Activate { entity });
    app.update();
    Ok(())
}
#[test]
fn store_inbox_projects_confirmed_quantities_and_pages_remote_summary() -> TestResult {
    let (mut app, mut rx, outbox) = fixture(true)?;
    assert_eq!(request(&outbox, &mut rx)?, [130, 0, 0]);
    app.update();
    assert!(
        texts(&mut app)
            .iter()
            .any(|t| t == "Waiting for the server…")
    );
    let rows = (0..24)
        .map(|i| Row {
            definition: format!("oteryn:item/test-{i:02}"),
            quantities: [5, 0, 0, if i == 1 { 7 } else { 0 }],
        })
        .collect();
    reply(
        &outbox,
        Page {
            offset: 0,
            total: 25,
            rows,
        },
    )?;
    app.update();
    let text = texts(&mut app);
    assert!(text.iter().any(|t| t == "oteryn:item/test-01 × 7"));
    assert!(!text.iter().any(|t| t.contains("test-00")));
    click(&mut app, Kind::Next)?;
    assert_eq!(request(&outbox, &mut rx)?, [130, 24, 0]);
    click(&mut app, Kind::Next)?;
    assert!(rx.try_recv().is_err());
    reply(
        &outbox,
        Page {
            offset: 24,
            total: 25,
            rows: vec![Row {
                definition: "oteryn:item/z-last".into(),
                quantities: [1, 0, 0, 0],
            }],
        },
    )?;
    app.update();
    assert!(
        texts(&mut app)
            .iter()
            .any(|t| t == "No inbox items on this summary page.")
    );
    let next = button(&mut app, Kind::Next)?;
    assert!(app.world().get::<InteractionDisabled>(next).is_some());
    click(&mut app, Kind::Previous)?;
    assert_eq!(request(&outbox, &mut rx)?, [130, 0, 0]);
    // A refusal keeps confirmed rows and exposes the actual owner error.
    outbox.bevy_cyclopedia_result(&GatedCommandResult {
        command_id: 2,
        server_sequence: 2,
        status: CommandStatus::Rejected,
        payload: vec![],
    });
    app.update();
    assert!(texts(&mut app).iter().any(|t| t.contains("server refused")));
    click(&mut app, Kind::Refresh)?;
    assert_eq!(request(&outbox, &mut rx)?, [130, 0, 0]);
    click(&mut app, Kind::Close)?;
    assert!(app.world().resource::<State>().root.is_none());
    assert!(rx.try_recv().is_err());
    Ok(())
}
#[test]
fn store_inbox_unavailable_session_and_stale_controls_send_nothing() -> TestResult {
    let (mut app, mut rx, _) = fixture(false)?;
    assert!(rx.try_recv().is_err());
    assert!(
        texts(&mut app)
            .iter()
            .any(|t| t == "Inbox summary is unavailable in this session.")
    );
    click(&mut app, Kind::Refresh)?;
    assert!(rx.try_recv().is_err());
    let close = button(&mut app, Kind::Close)?;
    let mut stale = *app.world().get::<Control>(close).ok_or("close")?;
    stale.generation = stale.generation.wrapping_add(1);
    let entity = app.world_mut().spawn(stale).observe(activate).id();
    app.world_mut().trigger(Activate { entity });
    assert!(app.world().resource::<State>().root.is_some());
    app.world_mut().non_send_mut::<HostOwner>().play = None;
    app.update();
    assert!(app.world().resource::<State>().root.is_none());
    assert!(rx.try_recv().is_err());
    Ok(())
}

fn store_command(rx: &mut Receiver) -> Result<(u32, Vec<u8>), Box<dyn std::error::Error>> {
    let PlayCommand::ServerMechanic(command) = rx.try_recv()? else {
        return Err("expected Store command".into());
    };
    assert_eq!(command.capability, wire::CAPABILITY_STORE_V1);
    Ok((command.command_type, command.payload))
}

fn item_reply(outbox: &Outbox, payload: Vec<u8>) {
    use oteryn_client_runtime::server_mechanic::{CommandStatus, ServerMechanicResponse};
    outbox.bevy_store_reply(&ServerMechanicResponse {
        command_id: 1,
        server_sequence: 1,
        status: CommandStatus::Accepted,
        payload,
    });
}

fn inbox_entry(key: [u8; 16], item_id: u8) -> Vec<u8> {
    let mut row = vec![10, 20, 10, 16];
    row.extend(key);
    row.extend([16, item_id]);
    row
}

fn inbox_key(ordinal: u8) -> [u8; 16] {
    [0, 0, 0, 0, 0, 0, 0x70, 0, 0x80, 0, 0, 0, 0, 0, 0, ordinal]
}

#[test]
fn store_inbox_loads_claim_button_after_delayed_store_browse() -> TestResult {
    let (mut app, mut rx, outbox) = fixture(false)?;
    outbox.bevy_store_initialize();
    {
        let owner = app.world().non_send::<HostOwner>();
        let link = &owner.play.as_ref().ok_or("play")?.link;
        link.store_inbox_set_open(false);
        link.store_set_open(true);
        assert_eq!(store_command(&mut rx)?.0, wire::browse::COMMAND_TYPE);
        link.store_set_open(false);
        link.store_inbox_set_open(true);
    }
    app.update();
    assert!(rx.try_recv().is_err());
    assert!(button(&mut app, Kind::Claim(0)).is_err());

    let browse = wire::browse::Page {
        categories: Vec::new(),
        products: Vec::new(),
        next: String::new(),
        total: 0,
        transferable: 0,
        transferable_known: true,
    };
    item_reply(&outbox, browse.encode().map_err(|e| format!("{e:?}"))?);
    {
        let mut owner = app.world_mut().non_send_mut::<HostOwner>();
        let play = owner.play.as_mut().ok_or("play")?;
        play.view.tick(&play.link).map_err(|_| "play tick")?;
    }
    assert!(
        matches!(store_command(&mut rx), Ok((186, payload)) if payload == wire::encode_inbox_query(None)),
        "opening the Inbox during a browse must query claim entries after the browse reply"
    );
    item_reply(&outbox, inbox_entry(inbox_key(1), 42));
    app.update();
    let claim = button(&mut app, Kind::Claim(0))?;
    assert!(app.world().get::<InteractionDisabled>(claim).is_none());
    assert!(texts(&mut app).iter().any(|title| title == "Claim item 42"));

    {
        let owner = app.world().non_send::<HostOwner>();
        let link = &owner.play.as_ref().ok_or("play")?.link;
        link.store_inbox_set_open(false);
        link.store_set_open(true);
        assert_eq!(store_command(&mut rx)?.0, wire::browse::COMMAND_TYPE);
        link.store_set_open(false);
        link.store_inbox_set_open(true);
    }
    app.update();
    click(&mut app, Kind::Close)?;
    item_reply(&outbox, browse.encode().map_err(|e| format!("{e:?}"))?);
    {
        let mut owner = app.world_mut().non_send_mut::<HostOwner>();
        let play = owner.play.as_mut().ok_or("play")?;
        play.view.tick(&play.link).map_err(|_| "play tick")?;
    }
    assert!(
        rx.try_recv().is_err(),
        "closing the Inbox must cancel its queued query"
    );
    Ok(())
}

#[test]
fn store_inbox_next_claim_page_selects_the_item_after_twenty_deliveries() -> TestResult {
    let (mut app, mut rx, outbox) = fixture(false)?;
    outbox.bevy_store_initialize();
    app.world()
        .non_send::<HostOwner>()
        .play
        .as_ref()
        .ok_or("play")?
        .link
        .store_inbox_set_open(true);
    assert_eq!(
        store_command(&mut rx)?,
        (186, wire::encode_inbox_query(None))
    );
    let first_page = (1..=20)
        .flat_map(|ordinal| inbox_entry(inbox_key(ordinal), 43))
        .chain([18, 16])
        .chain(inbox_key(20))
        .collect();
    item_reply(&outbox, first_page);
    app.update();
    let button = app
        .world_mut()
        .query::<(Entity, &Control, &Children)>()
        .iter(app.world())
        .find(|(_, _, children)| {
            children.iter().any(|child| {
                app.world()
                    .get::<Text>(child)
                    .is_some_and(|text| text.0 == "Next claim page")
            })
        })
        .map(|(entity, _, _)| entity);
    assert!(
        button.is_some(),
        "the Inbox must offer a separate next claim page"
    );
    let entity = button.ok_or("next claim page")?;
    assert!(app.world().get::<InteractionDisabled>(entity).is_none());
    app.world_mut().trigger(Activate { entity });
    assert_eq!(
        store_command(&mut rx)?,
        (186, wire::encode_inbox_query(Some(inbox_key(20))))
    );
    item_reply(&outbox, inbox_entry(inbox_key(21), 42));
    app.update();
    assert!(texts(&mut app).iter().any(|title| title == "Claim item 42"));
    assert!(!texts(&mut app).iter().any(|title| title == "Claim item 43"));
    click(&mut app, Kind::Claim(0))?;
    let (kind, payload) = store_command(&mut rx)?;
    assert_eq!(kind, wire::COMMAND_TYPE_STORE_INBOX_CLAIM);
    let claim = wire::decode_inbox_claim_request(&payload).map_err(|e| format!("{e:?}"))?;
    assert_eq!(
        claim.fulfilment_unit_id,
        "00000000-0000-7000-8000-000000000015"
    );
    item_reply(
        &outbox,
        wire::encode_claim_receipt(&wire::StoreClaimReceipt {
            operation_id: inbox_key(22),
            fulfilment_unit_id: claim.fulfilment_unit_id,
            result: wire::StoreClaimCode::Committed,
            recovery_generation: 1,
            decided_at_unix_ms: 1,
        })
        .map_err(|e| format!("{e:?}"))?,
    );
    app.update();
    click(&mut app, Kind::FirstClaimPage)?;
    assert_eq!(
        store_command(&mut rx)?,
        (186, wire::encode_inbox_query(None))
    );
    Ok(())
}

#[test]
fn store_inbox_closed_during_claim_still_announces_receipt() -> TestResult {
    use crate::bevy_shell::{game_ui, text_messages, ui};

    let (mut app, mut rx, outbox) = fixture_with(false, |app| {
        app.add_systems(Startup, game_ui::setup.after(ui::setup))
            .add_systems(Update, game_ui::project);
        text_messages::install(app);
    })?;
    outbox.bevy_store_initialize();
    app.world()
        .non_send::<HostOwner>()
        .play
        .as_ref()
        .ok_or("play")?
        .link
        .store_inbox_set_open(true);
    assert_eq!(
        store_command(&mut rx)?,
        (186, wire::encode_inbox_query(None))
    );
    item_reply(&outbox, inbox_entry(inbox_key(1), 42));
    app.update();
    click(&mut app, Kind::Claim(0))?;
    let (kind, payload) = store_command(&mut rx)?;
    assert_eq!(kind, wire::COMMAND_TYPE_STORE_INBOX_CLAIM);
    let claim = wire::decode_inbox_claim_request(&payload).map_err(|error| format!("{error:?}"))?;
    let owner = app.world().non_send::<HostOwner>();
    assert!(
        owner
            .play
            .as_ref()
            .ok_or("play")?
            .link
            .store_panel()
            .pending
    );

    click(&mut app, Kind::Close)?;
    assert!(app.world().resource::<State>().root.is_none());
    item_reply(
        &outbox,
        wire::encode_claim_receipt(&wire::StoreClaimReceipt {
            operation_id: inbox_key(2),
            fulfilment_unit_id: claim.fulfilment_unit_id,
            result: wire::StoreClaimCode::Committed,
            recovery_generation: 1,
            decided_at_unix_ms: 1,
        })
        .map_err(|error| format!("{error:?}"))?,
    );

    app.update();
    let text = "Inbox claim: Committed";
    assert!(
        texts(&mut app).iter().any(|label| label == text),
        "closing the Inbox dropped the on-screen claim notice"
    );
    let owner = app.world().non_send::<HostOwner>();
    let link = &owner.play.as_ref().ok_or("play")?.link;
    let store = link.store_panel();
    assert!(!store.pending);
    assert!(store.claim.is_none());
    assert_eq!(store.inbox.entries.len(), 1);
    let console = link.chat_panel().console;
    assert!(
        console
            .notices
            .text(console.filters, console.display)
            .contains(text)
    );
    Ok(())
}

#[test]
fn store_inbox_separates_claim_pages_and_places_lamps_with_native_use() -> TestResult {
    use oteryn_client_runtime::world_interaction::world_object as use_wire;
    let (mut app, mut rx, outbox) = fixture(true)?;
    let _ = request(&outbox, &mut rx)?;
    outbox.bevy_store_initialize();
    app.update();
    click(&mut app, Kind::Refresh)?;
    assert!(
        matches!(rx.try_recv(), Ok(PlayCommand::ServerMechanic(command))
        if command.payload == wire::encode_inbox_query(None))
    );
    let cursor = [0, 0, 0, 0, 0, 0, 0x70, 0, 0x80, 0, 0, 0, 0, 0, 0, 2];
    let lamp_definition = std::num::NonZeroU32::new(33).ok_or("lamp definition")?;
    let page = wire::StoreInboxPage {
        entries: vec![wire::StoreInboxEntry {
            fulfilment_unit_id: cursor,
            item_id: 28552,
        }],
        next: Some(cursor),
        lamp_definition: Some(lamp_definition),
        claims_require_channel: true,
    };
    let response = |page: &wire::StoreInboxPage| -> Result<_, Box<dyn std::error::Error>> {
        Ok(GatedCommandResult {
            command_id: 2,
            server_sequence: 2,
            status: CommandStatus::Accepted,
            payload: wire::encode_inbox_page(page).map_err(|e| format!("{e:?}"))?,
        })
    };
    outbox.bevy_store_reply(&response(&page)?);
    app.update();
    assert!(
        texts(&mut app)
            .iter()
            .any(|text| text.contains("Return to the Channel"))
    );
    let claim = button(&mut app, Kind::Claim(0))?;
    assert!(app.world().get::<InteractionDisabled>(claim).is_some());
    click(&mut app, Kind::Claim(0))?;
    assert!(
        rx.try_recv().is_err(),
        "ordinary claims require leaving the House"
    );
    click(&mut app, Kind::NextClaims)?;
    assert!(
        matches!(rx.try_recv(), Ok(PlayCommand::ServerMechanic(command))
        if command.payload == wire::encode_inbox_query(Some(cursor)))
    );

    outbox.bevy_store_reply(&response(&wire::StoreInboxPage { next: None, ..page })?);
    app.update();
    click(&mut app, Kind::PlaceLamp)?;
    let PlayCommand::ServerMechanic(command) = rx.try_recv()? else {
        return Err("missing native USE".into());
    };
    assert_eq!(command.capability, use_wire::CAPABILITY_ITEM_USE_V1);
    assert_eq!(command.command_type, use_wire::COMMAND_TYPE_USE_INTENT);
    let use_intent = use_wire::decode_use_intent_target(&[4, 15], &command.payload)
        .map_err(|e| format!("{e:?}"))?;
    assert_eq!(
        use_intent.target,
        use_wire::UseTarget::ItemByDefinition(lamp_definition)
    );
    Ok(())
}

#[test]
fn queued_cyclopedia_store_inbox_refresh_captures_all_locations() -> TestResult {
    use oteryn_client_runtime::cyclopedia_character::items::{Location, filtered};

    let (mut app, mut commands, outbox) = fixture(true)?;
    request(&outbox, &mut commands)?;
    reply(
        &outbox,
        Page {
            offset: 0,
            total: 0,
            rows: vec![],
        },
    )?;
    app.update();
    click(&mut app, Kind::Close)?;
    outbox.bevy_holdings_initialize();
    let owner = app.world().non_send::<HostOwner>();
    let play = owner.play.as_ref().ok_or("play")?;
    assert!(
        play.link
            .cyclopedia_holdings_filter("sword", Some(Location::Stash))
    );
    let filtered_reply = filtered::Page {
        holdings: Page {
            offset: 0,
            total: 0,
            rows: vec![],
        },
        names: vec![],
    }
    .encode()
    .map_err(|_| "holdings page")?;
    assert_eq!(
        filtered::Query::decode(&request(&outbox, &mut commands)?)
            .map_err(|_| "stash request")?
            .search,
        "sword"
    );
    outbox.bevy_cyclopedia_result(&GatedCommandResult {
        command_id: 2,
        server_sequence: 2,
        status: CommandStatus::Accepted,
        payload: filtered_reply,
    });
    play.link.blessings_request();
    assert_eq!(request(&outbox, &mut commands)?, [6, 0, 0, 20]);
    play.link.store_inbox_set_open(true);
    app.update();
    click(&mut app, Kind::Refresh)?;
    assert!(commands.try_recv().is_err());
    outbox.bevy_cyclopedia_result(&GatedCommandResult {
        command_id: 3,
        server_sequence: 3,
        status: CommandStatus::Rejected,
        payload: vec![],
    });
    let summary = filtered::Query::decode(&request(&outbox, &mut commands)?)
        .map_err(|_| "store summary query")?;
    assert_eq!(
        summary,
        filtered::Query {
            offset: 0,
            search: String::new(),
            location: None
        }
    );
    Ok(())
}

#[test]
fn reply_bound_store_inbox_never_labels_stash_sword_results_all_locations() -> TestResult {
    use oteryn_client_runtime::cyclopedia_character::items::{Location, filtered};
    let (mut app, mut commands, outbox) = fixture(true)?;
    request(&outbox, &mut commands)?;
    reply(
        &outbox,
        Page {
            offset: 0,
            total: 0,
            rows: vec![],
        },
    )?;
    click(&mut app, Kind::Close)?;
    outbox.bevy_holdings_initialize();
    let play = app
        .world()
        .non_send::<HostOwner>()
        .play
        .as_ref()
        .ok_or("play")?;
    play.link.blessings_request();
    assert_eq!(request(&outbox, &mut commands)?, [6, 0, 0, 20]);
    assert!(
        play.link
            .cyclopedia_holdings_filter("sword", Some(Location::Stash))
    );
    play.link.store_inbox_set_open(true);
    let refuse = |command_id| {
        outbox.bevy_cyclopedia_result(&GatedCommandResult {
            command_id,
            server_sequence: command_id,
            status: CommandStatus::Rejected,
            payload: vec![],
        })
    };
    refuse(2);
    let stash =
        filtered::Query::decode(&request(&outbox, &mut commands)?).map_err(|_| "stash query")?;
    assert_eq!(
        (stash.location, stash.search.as_str()),
        (Some(Location::Stash), "sword")
    );
    outbox.bevy_cyclopedia_result(&GatedCommandResult {
        command_id: 3,
        server_sequence: 3,
        status: CommandStatus::Accepted,
        payload: filtered::Page {
            holdings: Page {
                offset: 0,
                total: 1,
                rows: vec![Row {
                    definition: "oteryn:item/stash-sword".into(),
                    quantities: [0, 0, 1, 1],
                }],
            },
            names: vec!["Stash sword".into()],
        }
        .encode()
        .map_err(|_| "stash page")?,
    });
    let inbox =
        filtered::Query::decode(&request(&outbox, &mut commands)?).map_err(|_| "inbox query")?;
    assert_eq!((inbox.location, inbox.search.as_str()), (None, ""));
    app.update();
    let while_pending = texts(&mut app);
    refuse(4);
    app.update();
    for lines in [while_pending, texts(&mut app)] {
        assert!(
            !lines
                .iter()
                .any(|line| line.contains("stash-sword") || line.contains("Summary entries")),
            "Inbox showed the Stash reply as an all-locations summary: {lines:?}"
        );
    }
    Ok(())
}

#[test]
fn earlier_store_inbox_opening_reply_is_drained_without_publishing() -> TestResult {
    use crate::combat_input::{CombatCommand, CombatReport};
    use crate::play::Stepper;
    use oteryn_client_runtime::raw_feature::FeatureCommand;
    use oteryn_session::{LogoutResult, SessionError, SessionEvent, StepDirection, StepOutcome};
    use std::time::Duration;
    use tokio::sync::mpsc;

    struct Peer {
        seen: mpsc::UnboundedSender<FeatureCommand>,
        replies: mpsc::UnboundedReceiver<GatedCommandResult>,
    }
    impl Stepper for Peer {
        fn feature_selected(&self, capability: u32) -> bool {
            capability == 199
        }
        async fn feature(
            &mut self,
            command: &FeatureCommand,
        ) -> Result<GatedCommandResult, SessionError> {
            self.seen
                .send(command.clone())
                .map_err(|_| SessionError::SessionUnusable)?;
            self.replies
                .recv()
                .await
                .ok_or(SessionError::SessionUnusable)
        }
        async fn step(&mut self, _: StepDirection) -> Result<StepOutcome, SessionError> {
            Err(SessionError::SessionUnusable)
        }
        async fn serve(&mut self, duration: Duration) -> Result<(), SessionError> {
            tokio::time::sleep(duration).await;
            Ok(())
        }
        fn drain(&mut self) -> Vec<SessionEvent> {
            vec![]
        }
        async fn combat(&mut self, _: CombatCommand) -> Result<CombatReport, SessionError> {
            Err(SessionError::SessionUnusable)
        }
        async fn logout(&mut self) -> Result<Option<LogoutResult>, SessionError> {
            Ok(None)
        }
    }

    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| -> Result<(), String> {
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_time()
                .build()
                .map_err(|error| error.to_string())?;
            runtime.block_on(async {
                tokio::time::timeout(Duration::from_secs(10), async {
                    let (mut app, commands, outbox) = fixture(true)?;
                    let (seen, mut received) = mpsc::unbounded_channel();
                    let (reply, replies) = mpsc::unbounded_channel();
                    let task = tokio::spawn(crate::play::run_session(
                        Peer { seen, replies },
                        commands,
                        outbox,
                    ));
                    let page = |offset, count| Page {
                        offset,
                        total: 25,
                        rows: (0..count)
                            .map(|i| Row {
                                definition: format!("oteryn:item/old-{i:02}"),
                                quantities: [0, 0, 0, 1],
                            })
                            .collect(),
                    };
                    let send = |id, status, payload| {
                        reply.send(GatedCommandResult {
                            command_id: id,
                            server_sequence: id,
                            status,
                            payload,
                        })
                    };
                    assert_eq!(
                        received.recv().await.ok_or("first page")?.payload,
                        [130, 0, 0]
                    );
                    send(
                        1,
                        CommandStatus::Accepted,
                        page(0, 24).encode().map_err(|_| "first page encode")?,
                    )?;
                    loop {
                        app.update();
                        if texts(&mut app)
                            .iter()
                            .any(|text| text.contains("Summary entries 1–24 of 25"))
                        {
                            break;
                        }
                        tokio::task::yield_now().await;
                    }
                    click(&mut app, Kind::Next)?;
                    assert_eq!(
                        received.recv().await.ok_or("next page")?.payload,
                        [130, 24, 0]
                    );
                    click(&mut app, Kind::Close)?;
                    assert!(crate::bevy_shell::ui::toolbar::open_toolbar(
                        &mut app.world_mut().non_send_mut::<HostOwner>(),
                        crate::bevy_shell::ui::Control::StoreInbox,
                    ));
                    app.update();
                    send(
                        2,
                        CommandStatus::Accepted,
                        page(24, 1).encode().map_err(|_| "old page encode")?,
                    )?;
                    assert_eq!(
                        received.recv().await.ok_or("reopened first page")?.payload,
                        [130, 0, 0]
                    );
                    app.update();
                    assert!(
                        !texts(&mut app)
                            .iter()
                            .any(|text| text.contains("Summary entries 25–25 of 25")),
                        "the earlier opening's page was published in the reopened Inbox"
                    );
                    send(3, CommandStatus::Rejected, vec![])?;
                    loop {
                        app.update();
                        if texts(&mut app).iter().any(|text| text.contains("refused")) {
                            break;
                        }
                        tokio::task::yield_now().await;
                    }
                    assert!(
                        !texts(&mut app)
                            .iter()
                            .any(|text| text.contains("Summary entries 25–25 of 25"))
                    );
                    task.abort();
                    Ok::<(), Box<dyn std::error::Error>>(())
                })
                .await
                .map_err(|error| error.to_string())?
                .map_err(|error| error.to_string())
            })
        })?
        .join()
        .map_err(|_| "Store Inbox opening test panicked")??;
    Ok(())
}

#[test]
fn store_inbox_paging_model_uses_visible_summary_after_unprojected_reply() -> TestResult {
    let mut failures = Vec::new();
    for (direction, status) in [Kind::Next, Kind::Previous]
        .into_iter()
        .flat_map(|direction| {
            [CommandStatus::Accepted, CommandStatus::Rejected].map(|status| (direction, status))
        })
    {
        let (mut app, mut rx, outbox) = fixture(true)?;
        assert_eq!(request(&outbox, &mut rx)?, [130, 0, 0]);
        let page = |offset: u16| Page {
            offset,
            total: 73,
            rows: (0..24)
                .map(|index| Row {
                    definition: format!("oteryn:item/inbox-{offset}-{index:02}"),
                    quantities: [0, 0, 0, 1],
                })
                .collect(),
        };
        reply(&outbox, page(0))?;
        app.update();
        let shown = if direction == Kind::Next { 0 } else { 48 };
        for offset in [24, 48].into_iter().filter(|&offset| offset <= shown) {
            click(&mut app, Kind::Next)?;
            assert_eq!(request(&outbox, &mut rx)?, [130, offset as u8, 0]);
            reply(&outbox, page(offset))?;
            app.update();
        }
        let control = button(&mut app, direction)?;
        app.world_mut().trigger(Activate { entity: control });
        assert_eq!(request(&outbox, &mut rx)?, [130, 24, 0]);
        outbox.bevy_cyclopedia_result(&GatedCommandResult {
            command_id: 2,
            server_sequence: 2,
            status,
            payload: page(24).encode().map_err(|e| format!("{e:?}"))?,
        });
        let page_visible = |app: &mut App, offset: u16| {
            texts(app)
                .iter()
                .any(|row| row.contains(&format!("Summary entries {}–{}", offset + 1, offset + 24)))
        };
        assert!(page_visible(&mut app, shown));
        app.world_mut().trigger(Activate { entity: control });
        let sent = request(&outbox, &mut rx);
        if !matches!(&sent, Ok(payload) if payload == &[130, 24, 0]) {
            failures.push(format!(
                "render offset {shown}, page, reply {status:?}, page before projection: {sent:?}"
            ));
        }
        app.update();
        let confirmed = if status == CommandStatus::Accepted {
            24
        } else {
            shown
        };
        if !page_visible(&mut app, confirmed) {
            failures.push(format!(
                "{status:?} did not project Inbox offset {confirmed}"
            ));
        }
    }
    assert!(failures.is_empty(), "{failures:#?}");
    Ok(())
}

#[test]
fn cyclo3_inbox_page_repeat_ignores_an_unrelated_queued_intent() -> TestResult {
    use oteryn_client_ui::cyclopedia_character::Intent;

    let (mut app, mut rx, outbox) = fixture(true)?;
    outbox.bevy_cyclopedia_initialize(true, true, false);
    assert_eq!(request(&outbox, &mut rx)?, [130, 0, 0]);
    let page = |offset| Page {
        offset,
        total: 48,
        rows: (0..24)
            .map(|index| Row {
                definition: format!("oteryn:item/test-{index:02}"),
                quantities: [0, 0, 0, 1],
            })
            .collect(),
    };
    reply(&outbox, page(0))?;
    app.update();
    click(&mut app, Kind::Next)?;
    let PlayCommand::Feature(first) = outbox.poll_cyclopedia_command(&mut rx)? else {
        return Err("expected first Next command".into());
    };
    assert_eq!(first.payload, [130, 24, 0]);
    assert!(outbox.bevy_start_cyclopedia_exchange(&first));
    let owner = app.world().non_send::<HostOwner>();
    assert!(
        owner
            .play
            .as_ref()
            .ok_or("play")?
            .link
            .cyclopedia_character_request(Intent::OwnVocation)
    );
    click(&mut app, Kind::Next)?;
    reply(&outbox, page(24))?;
    assert_eq!(request(&outbox, &mut rx)?, [1, 0, 0, 20]);
    outbox.bevy_cyclopedia_result(&GatedCommandResult {
        command_id: 3,
        server_sequence: 3,
        status: CommandStatus::Rejected,
        payload: vec![],
    });
    let extra = outbox.poll_cyclopedia_command(&mut rx);
    assert!(
        extra.is_err(),
        "repeat was sent after the queued vocation: {extra:?}"
    );
    Ok(())
}

#[test]
fn cyclo3_inbox_open_before_store_selection_loads_claims_after_admission() -> TestResult {
    let (mut app, mut rx, outbox) = fixture(true)?;
    assert_eq!(request(&outbox, &mut rx)?, [130, 0, 0]);
    reply(
        &outbox,
        Page {
            offset: 0,
            total: 0,
            rows: vec![],
        },
    )?;
    assert!(rx.try_recv().is_err());

    outbox.bevy_store_initialize();
    {
        let mut owner = app.world_mut().non_send_mut::<HostOwner>();
        let play = owner.play.as_mut().ok_or("play")?;
        play.view.tick(&play.link).map_err(|_| "play tick")?;
    }
    assert!(
        matches!(store_command(&mut rx), Ok((186, payload)) if payload == wire::encode_inbox_query(None))
    );
    item_reply(&outbox, inbox_entry(inbox_key(1), 42));
    app.update();
    assert!(texts(&mut app).iter().any(|text| text == "Claim item 42"));
    Ok(())
}

#[test]
fn cyclo3_store_only_inbox_can_refresh_claims() -> TestResult {
    let (mut app, mut rx, outbox) = fixture(false)?;
    outbox.bevy_store_initialize();
    app.world()
        .non_send::<HostOwner>()
        .play
        .as_ref()
        .ok_or("play")?
        .link
        .store_inbox_set_open(true);
    assert_eq!(
        store_command(&mut rx)?,
        (186, wire::encode_inbox_query(None))
    );
    item_reply(&outbox, inbox_entry(inbox_key(1), 42));
    app.update();
    let refresh = button(&mut app, Kind::Refresh)?;
    assert!(app.world().get::<InteractionDisabled>(refresh).is_none());
    click(&mut app, Kind::Refresh)?;
    assert_eq!(
        store_command(&mut rx)?,
        (186, wire::encode_inbox_query(None))
    );
    item_reply(&outbox, inbox_entry(inbox_key(2), 43));
    app.update();
    assert!(texts(&mut app).iter().any(|text| text == "Claim item 43"));
    assert!(outbox.poll_cyclopedia_command(&mut rx).is_err());
    Ok(())
}

#[test]
fn cyclo3_claim_receipt_refreshes_the_separate_inbox_quantity_summary() -> TestResult {
    let (mut app, mut rx, outbox) = fixture(true)?;
    outbox.bevy_store_initialize();
    {
        let owner = app.world().non_send::<HostOwner>();
        let link = &owner.play.as_ref().ok_or("play")?.link;
        link.store_inbox_set_open(false);
        link.store_inbox_set_open(true);
    }
    assert_eq!(
        store_command(&mut rx)?,
        (186, wire::encode_inbox_query(None))
    );
    item_reply(&outbox, inbox_entry(inbox_key(1), 42));
    assert_eq!(request(&outbox, &mut rx)?, [130, 0, 0]);
    reply(
        &outbox,
        Page {
            offset: 0,
            total: 1,
            rows: vec![Row {
                definition: "oteryn:item/test".into(),
                quantities: [0, 0, 0, 1],
            }],
        },
    )?;
    app.update();
    assert!(
        texts(&mut app)
            .iter()
            .any(|text| text == "oteryn:item/test × 1")
    );

    click(&mut app, Kind::Claim(0))?;
    let (kind, payload) = store_command(&mut rx)?;
    assert_eq!(kind, wire::COMMAND_TYPE_STORE_INBOX_CLAIM);
    let claim = wire::decode_inbox_claim_request(&payload).map_err(|error| format!("{error:?}"))?;
    item_reply(
        &outbox,
        wire::encode_claim_receipt(&wire::StoreClaimReceipt {
            operation_id: inbox_key(2),
            fulfilment_unit_id: claim.fulfilment_unit_id,
            result: wire::StoreClaimCode::Committed,
            recovery_generation: 1,
            decided_at_unix_ms: 1,
        })
        .map_err(|error| format!("{error:?}"))?,
    );
    let refresh = request(&outbox, &mut rx);
    assert!(
        matches!(&refresh, Ok(payload) if payload == &[130, 0, 0]),
        "claim receipt did not refresh the quantity summary: {refresh:?}"
    );
    reply(
        &outbox,
        Page {
            offset: 0,
            total: 0,
            rows: vec![],
        },
    )?;
    app.update();
    assert!(
        !texts(&mut app)
            .iter()
            .any(|text| text == "oteryn:item/test × 1")
    );
    assert!(button(&mut app, Kind::Claim(0)).is_err());
    Ok(())
}
