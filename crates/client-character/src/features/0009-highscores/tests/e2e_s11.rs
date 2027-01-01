//! Live S11 request and reply envelopes replayed at the native session boundary.
use super::{App, HostOwner, Kind, Skins, State, finish, project, setup, source};
use crate::combat_input::{CombatCommand, CombatReport};
use crate::play::{Stepper, play_channel, run_session};
use bevy::{input_focus::InputFocus, prelude::*};
use oteryn_client_runtime::highscores::{
    catalogue,
    wire::{self, HighscoreRow},
};
use oteryn_client_runtime::server_mechanic::{
    CommandStatus, ServerMechanicCommand, ServerMechanicResponse,
};
use oteryn_client_ui::highscores::{HighscoresPanel, panel_text};
use oteryn_input_actions::{ButtonState, KeyCode, Modifier, Modifiers, NormalizedInputEvent};
use oteryn_protocol_oteryn::{
    FoundationProtocolError, MessageType, decode_command_result, decode_wire_envelope,
};
use oteryn_session::{LogoutResult, SessionError, SessionEvent, StepDirection, StepOutcome};
use std::collections::VecDeque;
use std::path::Path;
use std::path::PathBuf;
use std::time::{Duration, Instant};

type BoxError = Box<dyn std::error::Error>;

fn row(rank: u64, name: &str, vocation: &str, level: u32, value: u64) -> HighscoreRow {
    HighscoreRow {
        rank,
        name: name.into(),
        vocation: vocation.into(),
        level,
        value,
    }
}

fn row_text(row: &HighscoreRow) -> String {
    format!(
        "{}|{}|{}|{}|{}",
        row.rank, row.name, row.vocation, row.level, row.value
    )
}

fn parse_row(text: &str) -> Result<HighscoreRow, BoxError> {
    let parts: Vec<&str> = text.split('|').collect();
    let [rank, name, vocation, level, value] = parts.as_slice() else {
        return Err(format!("s11 row {text:?} lacks five fields").into());
    };
    Ok(row(
        rank.parse()?,
        name,
        vocation,
        level.parse()?,
        value.parse()?,
    ))
}

fn live_reply(
    root: &Path,
    label: &str,
    expected_session: &str,
    command: &ServerMechanicCommand,
    expected_error: u32,
) -> Result<(String, ServerMechanicResponse), BoxError> {
    let capture: serde_json::Value =
        serde_json::from_slice(&std::fs::read(root.join(format!("s11-{label}-wire.json")))?)?;
    assert_eq!(
        capture["run"].as_str(),
        root.file_name().and_then(|name| name.to_str())
    );
    let session = capture["session"].as_str().ok_or("missing live session")?;
    assert_eq!(session, expected_session);
    assert_eq!(session.len(), 36);
    for (index, byte) in session.bytes().enumerate() {
        if matches!(index, 8 | 13 | 18 | 23) {
            assert_eq!(byte, b'-', "malformed admitted session ID");
        } else {
            assert!(byte.is_ascii_hexdigit(), "malformed admitted session ID");
        }
    }
    assert_eq!(session.as_bytes()[14], b'7');
    assert!(matches!(session.as_bytes()[19], b'8' | b'9' | b'a' | b'b'));
    let generation = capture["generation"]
        .as_u64()
        .ok_or("missing live generation")?;
    let request: Vec<u8> = serde_json::from_value(capture["request"].clone())?;
    let request = decode_wire_envelope(&request)?.client_command(generation)?;
    assert_eq!(request.command_type, command.command_type);
    assert_eq!(request.payload, command.payload);
    let result: Vec<u8> = serde_json::from_value(capture["result"].clone())?;
    let envelope = decode_wire_envelope(&result)?;
    assert_eq!(envelope.message_type(), MessageType::CommandResult);
    assert_eq!(envelope.connection_generation(), generation);
    assert_ne!(envelope.server_sequence(), 0);
    let result = decode_command_result(envelope.payload())?;
    assert_eq!(result.command_id, request.command_id);
    assert_eq!(result.error_code, expected_error);
    Ok((
        session.to_owned(),
        ServerMechanicResponse {
            command_id: result.command_id,
            status: result.status,
            server_sequence: envelope.server_sequence(),
            payload: result.payload.to_vec(),
        },
    ))
}

fn value<'a>(expected: &'a str, key: &str) -> Result<&'a str, BoxError> {
    expected
        .lines()
        .find_map(|line| {
            line.strip_prefix(key)
                .and_then(|rest| rest.strip_prefix('='))
        })
        .ok_or_else(|| format!("s11 expected lacks {key}").into())
}

struct LivePeer {
    root: PathBuf,
    session: String,
    capabilities: Vec<u32>,
    exchanges: VecDeque<String>,
}

impl Stepper for LivePeer {
    fn drain(&mut self) -> Vec<SessionEvent> {
        Vec::new()
    }
    async fn step(&mut self, _: StepDirection) -> Result<StepOutcome, SessionError> {
        Err(SessionError::SessionUnusable)
    }
    async fn combat(&mut self, _: CombatCommand) -> Result<CombatReport, SessionError> {
        Err(SessionError::SessionUnusable)
    }
    async fn logout(&mut self) -> Result<Option<LogoutResult>, SessionError> {
        if !self.exchanges.is_empty() {
            return Err(SessionError::SessionUnusable);
        }
        Ok(None)
    }
    async fn serve(&mut self, duration: Duration) -> Result<(), SessionError> {
        tokio::time::sleep(duration).await;
        Ok(())
    }
    fn feature_selected(&self, capability: u32) -> bool {
        self.capabilities.contains(&capability)
    }
    fn server_mechanic_selected(&self, capability: u32) -> bool {
        self.feature_selected(capability)
    }
    async fn server_mechanic(
        &mut self,
        command: &ServerMechanicCommand,
    ) -> Result<ServerMechanicResponse, SessionError> {
        let label = self
            .exchanges
            .pop_front()
            .ok_or(SessionError::SessionUnusable)?;
        live_reply(&self.root, &label, &self.session, command, 0)
            .map(|(_, reply)| reply)
            .map_err(|error| {
                eprintln!("S11 native exchange {label}: {error}");
                SessionError::SessionUnusable
            })
    }
}

fn open_panel(
    runtime: &oteryn_client_runtime::ClientRuntime,
    root: &Path,
    label: &str,
    session: &str,
    exchanges: Vec<String>,
) -> Result<App, BoxError> {
    let capture: serde_json::Value =
        serde_json::from_slice(&std::fs::read(root.join(format!("s11-{label}-wire.json")))?)?;
    let capabilities = serde_json::from_value(capture["capabilities"].clone())?;
    let (link, commands, outbox) = play_channel();
    runtime
        .spawn(run_session(
            LivePeer {
                root: root.into(),
                session: session.into(),
                capabilities,
                exchanges: exchanges.into(),
            },
            commands,
            outbox,
        ))
        .map_err(|error| error.to_string())?;
    let deadline = Instant::now() + Duration::from_secs(5);
    while !link.highscores_panel().catalogue_selected {
        if Instant::now() >= deadline {
            return Err("S11 native Highscores catalogue capability did not initialize".into());
        }
        std::thread::yield_now();
    }
    let event = NormalizedInputEvent::Key {
        code: KeyCode::new(11).map_err(|error| error.to_string())?,
        state: ButtonState::Pressed,
        modifiers: Modifiers::one(Modifier::Control),
        repeat: false,
    };
    let mut owner = HostOwner::new(None).map_err(|error| error.to_string())?;
    owner.play = Some(crate::bevy_shell::owner::ActivePlay {
        view: crate::play::PlayView::new(oteryn_renderer::TileCoord::new(100, 100), 7, &[])
            .map_err(|error| error.to_string())?,
        link,
    });
    owner.route_input(&[event], false);
    let mut app = App::new();
    app.insert_non_send(owner)
        .init_resource::<State>()
        .init_resource::<InputFocus>()
        .insert_resource(Skins {
            buttons: source::ButtonImages {
                up: Handle::default(),
                down: Handle::default(),
            },
            checked: Handle::default(),
            unchecked: Handle::default(),
            frame: Handle::default(),
            inset: Handle::default(),
            font: Handle::default(),
        })
        .add_systems(Startup, setup)
        .add_systems(Update, project)
        .add_systems(PostUpdate, finish);
    Ok(app)
}

fn wait_page(app: &mut App, category: u32) -> Result<HighscoresPanel, BoxError> {
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        app.update();
        let owner = app.world().non_send::<HostOwner>();
        let panel = owner
            .play
            .as_ref()
            .ok_or("missing admitted UI owner")?
            .link
            .highscores_panel();
        if app.world().resource::<State>().seen.as_ref() == Some(&panel)
            && !panel.pending
            && panel
                .reply
                .as_ref()
                .is_some_and(|page| page.category == category)
        {
            assert!(
                panel.catalogue_loaded && !panel.catalogue.is_empty() && panel.feedback.is_none()
            );
            return Ok(panel);
        }
        if Instant::now() >= deadline {
            return Err(
                format!("S11 native Highscores page {category} timed out: {panel:?}").into(),
            );
        }
        std::thread::yield_now();
    }
}

fn wire_query(category: u32, snapshot_id: u64) -> Result<ServerMechanicCommand, BoxError> {
    let query = wire::HighscoresQuery {
        world: None,
        page_count: true,
        details: true,
        category,
        vocation: 0,
        page: 1,
        snapshot_id,
    };
    Ok(ServerMechanicCommand {
        capability: catalogue::CAPABILITY,
        command_type: catalogue::COMMAND_QUERY,
        payload: catalogue::encode_query(query, None).map_err(|error| format!("{error:?}"))?,
    })
}

#[test]
fn e2e_s11_ranking_page_replays_into_the_highscores_panel() -> Result<(), BoxError> {
    if std::env::var_os("E2E_ALL_CAPTURE_DIR").is_none() {
        return synthetic_replay();
    }
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| replay().map_err(|error| error.to_string()))?
        .join()
        .map_err(|_| "S11 replay panicked")??;
    Ok(())
}

fn labels(initial: &[&str], phase: Option<&str>) -> Vec<String> {
    let mut labels: Vec<_> = initial.iter().map(ToString::to_string).collect();
    if let Some(phase) = phase {
        labels.extend((2..=12).map(|category| format!("{phase}-category-{category}")));
        labels.push(phase.into());
    }
    labels
}

fn verify_chain(root: &Path, session: &str, labels: &[String]) -> Result<(), BoxError> {
    let mut previous = None;
    for label in labels {
        let capture: serde_json::Value =
            serde_json::from_slice(&std::fs::read(root.join(format!("s11-{label}-wire.json")))?)?;
        assert_eq!(capture["session"].as_str(), Some(session));
        let generation = capture["generation"].as_u64().ok_or("missing generation")?;
        let mut sequence = capture["previous_server_sequence"]
            .as_u64()
            .ok_or("missing previous sequence")?;
        let request: Vec<u8> = serde_json::from_value(capture["request"].clone())?;
        let command_id = decode_wire_envelope(&request)?
            .client_command(generation)?
            .command_id;
        if let Some((prior_generation, prior_id, prior_sequence)) = previous {
            assert_eq!(generation, prior_generation);
            assert_eq!(command_id.checked_sub(1), Some(prior_id));
            assert_eq!(sequence, prior_sequence);
        }
        let pushed: Vec<Vec<u8>> = serde_json::from_value(capture["pushed"].clone())?;
        for frame in &pushed {
            let envelope = decode_wire_envelope(frame)?;
            assert_eq!(envelope.message_type(), MessageType::StateDelta);
            assert_eq!(envelope.connection_generation(), generation);
            assert_eq!(envelope.server_sequence().checked_sub(1), Some(sequence));
            sequence = envelope.server_sequence();
        }
        let result: Vec<u8> = serde_json::from_value(capture["result"].clone())?;
        let envelope = decode_wire_envelope(&result)?;
        assert_eq!(envelope.message_type(), MessageType::CommandResult);
        assert_eq!(envelope.connection_generation(), generation);
        assert_eq!(envelope.server_sequence().checked_sub(1), Some(sequence));
        assert_eq!(
            decode_command_result(envelope.payload())?.command_id,
            command_id
        );
        previous = Some((generation, command_id, envelope.server_sequence()));
    }
    Ok(())
}

fn assert_grid(
    app: &mut App,
    page: &wire::HighscoresResult,
    expected_world: &str,
) -> Result<(), BoxError> {
    use super::super::dialog::RememberScroll;
    let world = app.world_mut();
    let mut grids = world.query::<(&RememberScroll, &Children)>();
    let mut grids = grids
        .iter(world)
        .filter(|(scroll, _)| scroll.0 == "highscores");
    let (_, rows) = grids.next().ok_or("missing Highscores grid")?;
    assert!(grids.next().is_none(), "stale Highscores grid");
    let mut rows = rows.iter();
    let header = rows.next().ok_or("missing Highscores header")?;
    let cells = |row| -> Result<Vec<&str>, BoxError> {
        world
            .get::<Children>(row)
            .ok_or("missing Highscores row cells")?
            .iter()
            .map(|cell| {
                Ok(world
                    .get::<Text>(cell)
                    .ok_or("missing Highscores cell text")?
                    .0
                    .as_str())
            })
            .collect()
    };
    assert_eq!(
        cells(header)?,
        ["Rank", "Name", "Vocation", "World", "Level", "Points"]
    );
    assert_eq!(rows.len(), page.rows.len());
    for (entity, row) in rows.zip(&page.rows) {
        assert_eq!(
            cells(entity)?,
            [
                format!("{}.", row.rank).as_str(),
                row.name.as_str(),
                super::widgets::term(&row.vocation),
                expected_world,
                row.level.to_string().as_str(),
                super::super::shared::grouped(row.value).as_str(),
            ]
        );
    }
    let label = page.own_row.as_ref().map_or_else(
        || "Your character is not ranked in this list".to_owned(),
        |own| {
            format!(
                "Your rank: {} — {} | {} | level {} | {} points",
                own.rank, own.name, own.vocation, own.level, own.value
            )
        },
    );
    let mut texts = world.query::<&Text>();
    assert_eq!(texts.iter(world).filter(|text| text.0 == label).count(), 1);
    Ok(())
}

fn replay() -> Result<(), BoxError> {
    let root =
        std::env::var_os("E2E_ALL_CAPTURE_DIR").ok_or("S11 replay requires E2E_ALL_CAPTURE_DIR")?;
    let root = Path::new(&root);
    let expected = &std::fs::read_to_string(root.join("s11-expected.txt"))?;
    let runtime = oteryn_client_runtime::ClientRuntime::new().map_err(|error| error.to_string())?;
    let session = value(expected, "game_session_id")?;
    let before_session = value(expected, "before_session")?;
    assert_ne!(before_session, session);
    // The capture has no World list, and the window never shows an id.
    let world_name = "Unknown world";
    verify_chain(
        root,
        before_session,
        &labels(&["before-catalogue", "before"], None),
    )?;
    verify_chain(
        root,
        session,
        &labels(
            &["experience-catalogue", "prior", "experience", "refused"],
            Some("loyalty"),
        ),
    )?;
    let mut before_app = open_panel(
        &runtime,
        root,
        "before",
        before_session,
        labels(&["before-catalogue", "before"], None),
    )?;
    let before_panel = wait_page(&mut before_app, 1)?;
    let before_page = before_panel
        .reply
        .clone()
        .ok_or("missing rendered prior cut")?;
    assert!(
        panel_text(&before_panel)
            .lines()
            .any(|line| line == "No rankings on this page")
    );

    assert_grid(&mut before_app, &before_page, world_name)?;
    let mut app = open_panel(
        &runtime,
        root,
        "experience",
        session,
        labels(&["experience-catalogue", "experience"], Some("loyalty")),
    )?;
    let panel = wait_page(&mut app, 1)?;
    let page = panel
        .reply
        .clone()
        .ok_or("missing rendered Experience cut")?;
    let (_, response) = live_reply(root, "experience", session, &wire_query(1, 0)?, 0)?;
    let (_, prior) = live_reply(
        root,
        "prior",
        session,
        &wire_query(1, before_page.snapshot_id)?,
        0,
    )?;
    assert_eq!(prior.status, CommandStatus::Accepted);
    assert_eq!(prior.command_id.checked_add(1), Some(response.command_id));
    assert!(prior.server_sequence < response.server_sequence);
    assert_eq!(
        wire::decode_highscores_result(&prior.payload).map_err(|error| format!("{error:?}"))?,
        before_page
    );
    assert_eq!(
        (before_page.category, before_page.world, before_page.page),
        (page.category, page.world, page.page)
    );
    assert!(before_page.snapshot_id < page.snapshot_id);
    assert_eq!(
        before_page.snapshot_id,
        value(expected, "prior_snapshot")?.parse::<u64>()?
    );
    assert_eq!(
        before_page.computed_at,
        value(expected, "prior_time")?.parse::<i64>()?
    );
    assert!(before_page.rows.is_empty());
    assert!(before_page.own_row.is_none() && before_page.own_page.is_none());
    assert!(!before_page.has_more);
    let world = page.world.ok_or("S11 response lacks World details")?;
    let world = world
        .as_bytes()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect::<String>();
    assert_eq!(world, value(expected, "world")?.replace('-', ""));
    assert_eq!(page.own_page, Some(value(expected, "own_page")?.parse()?));
    assert_eq!(page.category, value(expected, "category")?.parse::<u32>()?);
    assert_eq!(page.page, value(expected, "page")?.parse::<u32>()?);
    assert_eq!(
        page.snapshot_id,
        value(expected, "snapshot_id")?.parse::<u64>()?
    );
    assert_eq!(
        page.computed_at,
        value(expected, "computed_at")?.parse::<i64>()?
    );
    assert_eq!(
        u8::from(page.has_more),
        value(expected, "has_more")?.parse::<u8>()?
    );
    let count: usize = value(expected, "rows")?.parse()?;
    assert!(count > 0);
    assert_eq!(page.rows.len(), count);
    let mut rendered = Vec::with_capacity(count);
    for (index, row) in page.rows.iter().enumerate() {
        let want = parse_row(value(expected, &format!("row{index}"))?)?;
        assert_eq!(*row, want);
        rendered.push(format!(
            "{} | {} | {} | {} | {}",
            want.rank, want.name, want.vocation, want.level, want.value
        ));
    }
    let text = panel_text(&panel);
    let (_, table) = text
        .split_once("Rank | Name | Vocation | Level | Value\n")
        .ok_or("missing rendered Highscores table")?;
    let (rows, own_text) = table
        .split_once("\nYour rank:")
        .ok_or("missing rendered own rank")?;
    assert_eq!(rows.lines().collect::<Vec<_>>(), rendered);
    let own = value(expected, "own")?;
    assert_eq!(
        page.own_row
            .as_ref()
            .map_or_else(|| "none".into(), row_text),
        own
    );

    let own_row = parse_row(own)?;
    assert_eq!(
        own_text.lines().next(),
        Some(
            format!(
                " {} — {} | {} | level {} | {}",
                own_row.rank, own_row.name, own_row.vocation, own_row.level, own_row.value
            )
            .as_str()
        )
    );

    assert_grid(&mut app, &page, world_name)?;
    // The unsupported category is a separate wire probe because it has no native control.
    let (_, refused) = live_reply(
        root,
        "refused",
        session,
        &wire_query(18, 0)?,
        FoundationProtocolError::NotSupported.code(),
    )?;
    assert_eq!(response.command_id.checked_add(1), Some(refused.command_id));
    assert!(response.server_sequence < refused.server_sequence);
    assert_eq!(refused.status, CommandStatus::Rejected);
    assert!(refused.payload.is_empty());
    for category in 2..=13 {
        super::live_tests::submit(&mut app, Kind::PickCategory(category))?;
        wait_page(&mut app, category)?;
    }
    let panel = wait_page(&mut app, 13)?;
    let loyalty_page = panel.reply.clone().ok_or("s11 Loyalty page not stored")?;
    assert_eq!(loyalty_page.category, 13);
    assert_eq!(loyalty_page.world, page.world);
    assert_eq!(loyalty_page.page, 1);
    assert_eq!(
        loyalty_page.snapshot_id,
        value(expected, "loyalty_snapshot")?.parse::<u64>()?
    );
    let loyalty_count: usize = value(expected, "loyalty_rows")?.parse()?;
    assert_eq!(loyalty_count, 2);
    let loyalty_rows = (0..loyalty_count)
        .map(|index| parse_row(value(expected, &format!("loyalty_row{index}"))?))
        .collect::<Result<Vec<_>, BoxError>>()?;
    assert_eq!(loyalty_page.rows, loyalty_rows);
    assert_eq!(
        loyalty_page.own_row,
        Some(parse_row(value(expected, "loyalty_own")?)?)
    );
    assert_eq!(
        loyalty_page.own_page,
        Some(value(expected, "loyalty_own_page")?.parse()?)
    );
    assert_eq!(
        u8::from(loyalty_page.has_more),
        value(expected, "loyalty_has_more")?.parse::<u8>()?
    );
    assert_eq!(loyalty_page.computed_at, page.computed_at);
    let loyalty_text = panel_text(&panel);
    let (_, table) = loyalty_text
        .split_once("Rank | Name | Vocation | Level | Value\n")
        .ok_or("missing rendered Loyalty table")?;
    let (displayed_rows, displayed_own) = table
        .split_once("\nYour rank: ")
        .ok_or("missing rendered own Loyalty rank")?;
    let expected_rendered_rows: Vec<_> = loyalty_rows
        .iter()
        .map(|row| {
            format!(
                "{} | {} | {} | {} | {}",
                row.rank, row.name, row.vocation, row.level, row.value
            )
        })
        .collect();
    assert_eq!(
        displayed_rows.lines().collect::<Vec<_>>(),
        expected_rendered_rows
    );
    let expected_own = parse_row(value(expected, "loyalty_own")?)?;
    assert_eq!(
        displayed_own,
        format!(
            "{} — {} | {} | level {} | {}",
            expected_own.rank,
            expected_own.name,
            expected_own.vocation,
            expected_own.level,
            expected_own.value
        )
    );

    let relog_session = value(expected, "relog_session")?;
    assert_ne!(session, relog_session);
    assert_ne!(before_session, relog_session);
    assert_grid(&mut app, &loyalty_page, world_name)?;
    verify_chain(
        root,
        relog_session,
        &labels(&["relog-catalogue", "relog"], Some("relog-loyalty")),
    )?;
    let mut relog_app = open_panel(
        &runtime,
        root,
        "relog",
        relog_session,
        labels(&["relog-catalogue", "relog"], Some("relog-loyalty")),
    )?;
    let relog_panel = wait_page(&mut relog_app, 1)?;
    assert_eq!(relog_panel.reply, Some(page));
    for category in 2..=13 {
        super::live_tests::submit(&mut relog_app, Kind::PickCategory(category))?;
        wait_page(&mut relog_app, category)?;
    }
    let relog_panel = wait_page(&mut relog_app, 13)?;
    assert_grid(&mut relog_app, &loyalty_page, world_name)?;
    assert_eq!(relog_panel.reply, Some(loyalty_page));
    assert_eq!(panel_text(&relog_panel), loyalty_text);
    Ok(())
}

/// Without a live capture a synthetic ranking page enters the panel through the same
/// `request` and `apply_result` seam, and refused or malformed replies keep it.
fn synthetic_replay() -> Result<(), BoxError> {
    use oteryn_client_ui::highscores::{Action, apply_result, request};
    let reply = |status, payload| ServerMechanicResponse {
        command_id: 7,
        status,
        server_sequence: 41,
        payload,
    };
    let page = wire::HighscoresResult {
        total_pages: None,
        own_page: None,
        world: None,
        category: 1,
        snapshot_id: 77,
        computed_at: 1_700_000_000_000,
        page: 1,
        has_more: false,
        rows: vec![
            row(1, "Ada", "Knight", 120, 9_000_000),
            row(2, "Bo", "Druid", 95, 4_500_000),
        ],
        own_row: Some(row(2, "Bo", "Druid", 95, 4_500_000)),
    };
    let payload = wire::encode_highscores_result(&page).map_err(|error| format!("{error:?}"))?;
    // The panel keeps its query bookkeeping private; set only the public selection.
    let mut panel = HighscoresPanel::default();
    panel.selected = true;
    panel.category = 1;
    panel.vocation = 0;
    let command = request(&mut panel, Action::Refresh).ok_or("s11 query command not produced")?;
    assert_eq!(command.capability, wire::CAPABILITY_HIGHSCORES_V1);
    assert!(panel.pending);
    apply_result(&mut panel, &reply(CommandStatus::Accepted, payload));
    assert!(!panel.pending && panel.feedback.is_none());
    assert_eq!(panel.reply.as_ref(), Some(&page));
    for want in &page.rows {
        assert!(panel_text(&panel).contains(&format!(
            "\n{} | {} | {} | {} | {}",
            want.rank, want.name, want.vocation, want.level, want.value
        )));
    }
    assert_eq!(
        page.own_row.as_ref().map(row_text).as_deref(),
        Some("2|Bo|Druid|95|4500000")
    );

    let kept = panel.reply.clone();
    request(&mut panel, Action::Refresh).ok_or("s11 second query not produced")?;
    apply_result(&mut panel, &reply(CommandStatus::Rejected, Vec::new()));
    assert_eq!(panel.reply, kept);
    assert_eq!(
        panel.feedback.as_deref(),
        Some("The server refused the highscores query.")
    );
    request(&mut panel, Action::Refresh).ok_or("s11 third query not produced")?;
    apply_result(
        &mut panel,
        &reply(CommandStatus::Accepted, vec![0xff, 0x01]),
    );
    assert_eq!(panel.reply, kept);
    assert_eq!(
        panel.feedback.as_deref(),
        Some("The server returned invalid highscores")
    );
    Ok(())
}
