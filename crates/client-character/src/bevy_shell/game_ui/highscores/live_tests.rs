//! Drive native Activate observers through the real retained session owner.
use super::*;
use bevy::input_focus::InputFocus;

mod battleye;
mod loyalty;
use crate::{
    combat_input::{CombatCommand, CombatReport},
    play::{Stepper, play_channel, run_session},
};
use oteryn_client_runtime::{
    highscores::wire,
    server_mechanic::{ServerMechanicCommand, ServerMechanicResponse},
};
use oteryn_session::{
    CommandStatus, LogoutResult, SessionError, SessionEvent, StepDirection, StepOutcome,
};
use std::{
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};
type Result<T = ()> = std::result::Result<T, String>;
struct Peer(Arc<Mutex<Vec<wire::HighscoresQuery>>>);
impl Stepper for Peer {
    async fn feature_exchange(
        &mut self,
        command: &oteryn_client_runtime::raw_feature::FeatureCommand,
        _: Option<crate::play::feature_0195_weapon_proficiency::protocol::receipt::SubmissionStamp>,
        progress: &oteryn_session::ExchangeProgress,
    ) -> std::result::Result<oteryn_session::GatedCommandResult, oteryn_session::SessionError> {
        let reply = self
            .server_mechanic(
                &oteryn_client_runtime::server_mechanic::ServerMechanicCommand {
                    capability: command.capability,
                    command_type: command.kind,
                    payload: command.payload.clone(),
                },
            )
            .await?;
        crate::play::fixture_feature_exchange(command, progress, reply)
    }

    fn drain(&mut self) -> Vec<SessionEvent> {
        Vec::new()
    }
    async fn step(&mut self, _: StepDirection) -> std::result::Result<StepOutcome, SessionError> {
        Err(SessionError::SessionUnusable)
    }
    async fn combat(
        &mut self,
        _: CombatCommand,
    ) -> std::result::Result<CombatReport, SessionError> {
        Err(SessionError::SessionUnusable)
    }
    async fn logout(&mut self) -> std::result::Result<Option<LogoutResult>, SessionError> {
        Ok(None)
    }
    async fn serve(&mut self, duration: Duration) -> std::result::Result<(), SessionError> {
        tokio::time::sleep(duration).await;
        Ok(())
    }
    fn server_mechanic_selected(&self, capability: u32) -> bool {
        capability == 9
    }
    async fn server_mechanic(
        &mut self,
        command: &ServerMechanicCommand,
    ) -> std::result::Result<ServerMechanicResponse, SessionError> {
        let query = wire::decode_highscores_query(&command.payload)
            .map_err(|_| SessionError::SessionUnusable)?;
        self.0
            .lock()
            .map_err(|_| SessionError::SessionUnusable)?
            .push(query);
        let own = wire::HighscoreRow {
            rank: 51,
            name: "Own Hero".into(),
            vocation: "knight".into(),
            level: 100,
            value: 900,
        };
        let rows = (0..50)
            .map(|index| wire::HighscoreRow {
                rank: u64::from((query.page - 1) * 50 + index + 1),
                ..own.clone()
            })
            .collect();
        let reply = wire::HighscoresResult {
            world: query.world.or(wire::WorldId::decode(&[
                1, 2, 3, 4, 5, 6, 0x70, 8, 0x80, 10, 11, 12, 13, 14, 15, 1,
            ])
            .ok()),
            total_pages: None,
            own_page: Some(2),
            category: query.category,
            snapshot_id: 7,
            computed_at: 60000,
            page: query.page,
            has_more: query.page < 3,
            rows,
            own_row: Some(own),
        };
        Ok(ServerMechanicResponse {
            command_id: 1,
            server_sequence: 2,
            status: CommandStatus::Accepted,
            payload: wire::encode_highscores_result(&reply)
                .map_err(|_| SessionError::SessionUnusable)?,
        })
    }
}
fn settle(app: &mut App) -> Result {
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        app.update();
        let state = app.world().resource::<State>();
        let owner = app.world().non_send::<HostOwner>();
        let panel = owner.play.as_ref().ok_or("play")?.link.highscores_panel();
        if !panel.pending
            && panel.reply.is_some()
            && state.seek.is_none()
            && state.seen.as_ref() == Some(&panel)
        {
            return Ok(());
        }
        if Instant::now() >= deadline {
            return Err("highscores UI deadline".into());
        }
        std::thread::yield_now();
    }
}
fn activate_kind(app: &mut App, kind: Kind) -> Result {
    let entity = app
        .world_mut()
        .query::<(Entity, &Action)>()
        .iter(app.world())
        .find_map(|(entity, action)| (action.kind == kind).then_some(entity))
        .ok_or("button")?;
    app.world_mut().trigger(Activate { entity });
    app.update();
    Ok(())
}

pub(super) fn click(app: &mut App, kind: Kind) -> Result {
    activate_kind(app, kind)?;
    settle(app)
}
/// Pick one filter from its list and ask for the ranking with Submit.
pub(super) fn submit(app: &mut App, pick: Kind) -> Result {
    let menu = match pick {
        Kind::PickCategory(_) => dropdown::Filter::Category,
        Kind::PickVocation(_) => dropdown::Filter::Vocation,
        Kind::World(_) => dropdown::Filter::World,
        _ => return Err(format!("{pick:?} is in no list")),
    };
    click(app, Kind::Menu(menu))?;
    click(app, pick)?;
    click(app, Kind::Submit)
}
#[test]
fn highscores_bevy_buttons_request_filters_and_bounded_pages() -> Result {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(scenario)
        .map_err(|e| e.to_string())?
        .join()
        .map_err(|_| "highscores UI scenario panicked".to_string())?
}
fn open_highscores(link: crate::play::PlayLink) -> Result<App> {
    use oteryn_input_actions::{ButtonState, KeyCode, Modifier, Modifiers, NormalizedInputEvent};
    let deadline = Instant::now() + Duration::from_secs(5);
    while !link.highscores_panel().selected {
        if Instant::now() >= deadline {
            return Err("highscores initialization deadline".into());
        }
        std::thread::yield_now();
    }
    let mut owner = HostOwner::new(None).map_err(|e| e.to_string())?;
    let (bridge, selector) = crate::bevy_shell::selection_bridge::SelectionBridge::new();
    owner.selection = bridge;
    let picker = std::thread::spawn(move || {
        selector(
            &[crate::character_selection::CharacterRow {
                character: oteryn_platform_client::native_login::OwnerCharacter {
                    level: None,
                    vocation: None,
                    character_id: "hero".into(),
                    world_id: "01020304-0506-7008-800a-0b0c0d0e0f02".into(),
                    name: "Own Hero".into(),
                    availability:
                        oteryn_platform_client::native_login::CharacterAvailability::Available,
                },
                world_name: "Named World".into(),
                channels: vec![],
                available: true,
            }],
            "",
            oteryn_foundation::CancellationToken::new(),
        )
    });
    let deadline = Instant::now() + Duration::from_secs(5);
    while owner.selection.pending().is_none() {
        owner.selection.poll();
        if Instant::now() >= deadline {
            return Err("selection deadline".into());
        }
        std::thread::yield_now();
    }
    let id = owner.selection.pending().ok_or("selection")?.id;
    assert!(owner.selection.respond(
        id,
        crate::character_selection::SelectionAction::Play {
            character_id: "hero".into(),
            channel_id: None,
        }
    ));
    while !picker.is_finished() {
        if Instant::now() >= deadline {
            return Err("highscores picker did not reply".into());
        }
        std::thread::yield_now();
    }
    picker.join().map_err(|_| "picker panicked")?;
    owner.play = Some(crate::bevy_shell::owner::ActivePlay {
        view: crate::play::PlayView::new(oteryn_renderer::TileCoord::new(100, 100), 7, &[])
            .map_err(|e| e.to_string())?,
        link,
    });
    owner
        .settings
        .preferences
        .rebind("0009-highscores-open", "ALT+H")
        .map_err(|e| e.to_string())?;
    owner.route_input(
        &[NormalizedInputEvent::Key {
            code: KeyCode::new(11).map_err(|e| e.to_string())?,
            state: ButtonState::Pressed,
            modifiers: Modifiers::one(Modifier::Alt),
            repeat: false,
        }],
        false,
    );
    Ok(highscores_app(owner))
}

fn scenario() -> Result {
    let queries = Arc::new(Mutex::new(Vec::new()));
    let (link, commands, outbox) = play_channel();
    let runtime = oteryn_client_runtime::ClientRuntime::new().map_err(|e| e.to_string())?;
    runtime
        .spawn(run_session(Peer(queries.clone()), commands, outbox))
        .map_err(|e| e.to_string())?;
    let mut app = open_highscores(link)?;
    settle(&mut app)?;
    assert!(
        app.world_mut()
            .query::<&Text>()
            .iter(app.world())
            .any(|text| text.0 == "Game World:")
    );
    assert!(
        app.world_mut()
            .query::<&Text>()
            .iter(app.world())
            .any(|text| text.0.contains("World type unavailable"))
    );
    assert!(
        app.world_mut()
            .query::<&Text>()
            .iter(app.world())
            .any(|text| text.0 == "Current world")
    );
    // Dismissal and reselecting the active row must not submit a request.
    click(&mut app, Kind::Menu(dropdown::Filter::Category))?;
    click(&mut app, Kind::Dismiss)?;
    assert!(app.world().resource::<State>().menu.is_none());
    click(&mut app, Kind::Menu(dropdown::Filter::Vocation))?;
    click(&mut app, Kind::PickVocation(0))?;
    assert!(app.world().resource::<State>().menu.is_none());
    assert_eq!(queries.lock().map_err(|e| e.to_string())?.len(), 1);
    // A picked filter waits for Submit.
    click(&mut app, Kind::Menu(dropdown::Filter::Category))?;
    click(&mut app, Kind::PickCategory(2))?;
    assert_eq!(queries.lock().map_err(|e| e.to_string())?.len(), 1);
    click(&mut app, Kind::Submit)?;
    submit(&mut app, Kind::PickVocation(1))?;
    let world =
        wire::WorldId::decode(&[1, 2, 3, 4, 5, 6, 0x70, 8, 0x80, 10, 11, 12, 13, 14, 15, 2])
            .map_err(|e| format!("{e:?}"))?;
    click(&mut app, Kind::Menu(dropdown::Filter::World))?;
    let named = app
        .world_mut()
        .query::<(Entity, &Action)>()
        .iter(app.world())
        .find_map(|(entity, action)| (action.kind == Kind::World(Some(world))).then_some(entity))
        .ok_or("named world button")?;
    assert!(
        app.world_mut()
            .query::<&Text>()
            .iter(app.world())
            .any(|text| text.0 == "Named World")
    );
    app.world_mut().trigger(Activate { entity: named });
    app.update();
    settle(&mut app)?;
    click(&mut app, Kind::Submit)?;
    assert!(
        app.world_mut()
            .query::<&Text>()
            .iter(app.world())
            .any(|text| text.0 == "Named World")
    );
    for kind in [
        Kind::Next,
        Kind::Previous,
        Kind::Last,
        Kind::First,
        Kind::Own,
    ] {
        click(&mut app, kind)?;
    }
    let queries = queries.lock().map_err(|e| e.to_string())?;
    assert_eq!(
        queries.iter().map(|q| q.page).collect::<Vec<_>>(),
        [1, 1, 1, 1, 2, 1, 2, 3, 1, 2]
    );
    assert_eq!(queries[1].category, 2);
    assert_eq!(queries[2].vocation, 1);
    assert_eq!(queries[3].world, Some(world));
    assert!(queries[..4].iter().all(|q| q.snapshot_id == 0));
    assert!(
        queries
            .iter()
            .skip(4)
            .all(|q| q.snapshot_id == 7 && q.world == Some(world))
    );
    drop(queries);
    for pick in [Kind::PickCategory(7), Kind::PickVocation(4)] {
        submit(&mut app, pick)?;
        assert!(app.world().resource::<State>().menu.is_none());
    }
    let panel = app
        .world()
        .resource::<State>()
        .seen
        .as_ref()
        .ok_or("missing ranking")?;
    assert_eq!((panel.category, panel.vocation), (7, 4));

    // Closing removes the visible window and its controls.
    let close = app
        .world_mut()
        .query::<(Entity, &Action)>()
        .iter(app.world())
        .find_map(|(e, a)| (a.kind == Kind::Close).then_some(e))
        .ok_or("close")?;
    app.world_mut().trigger(Activate { entity: close });
    app.update();
    app.update();
    assert!(app.world().resource::<State>().frame.is_none());
    let mut owner = app.world_mut().non_send_mut::<HostOwner>();
    assert_eq!(owner.selection.known_worlds().len(), 1);
    owner.close();
    assert!(owner.selection.known_worlds().is_empty());
    Ok(())
}

fn highscores_app(owner: HostOwner) -> App {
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
    app
}

/// Refreshing the page being read keeps the place in the table; turning the page starts at the top.
#[test]
fn highscores_refresh_keeps_the_place_and_a_new_page_starts_at_the_top() -> Result {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| {
            let (link, commands, outbox) = play_channel();
            let queries = Arc::new(Mutex::new(Vec::new()));
            let runtime = oteryn_client_runtime::ClientRuntime::new().map_err(|e| e.to_string())?;
            runtime
                .spawn(run_session(Peer(queries.clone()), commands, outbox))
                .map_err(|e| e.to_string())?;
            let mut app = open_highscores(link)?;
            settle(&mut app)?;
            let sent = || queries.lock().map(|q| q.len()).map_err(|e| e.to_string());
            for (kind, expected) in [(Kind::Submit, 120.), (Kind::Next, 0.)] {
                let table = table(&mut app)?;
                app.world_mut()
                    .entity_mut(table)
                    .insert(ScrollPosition(Vec2::new(0., 120.)));
                let before = sent()?;
                click(&mut app, kind)?;
                assert_eq!(sent()?, before + 1, "{kind:?}");
                // An equal reply before the next frame leaves the table as it is, so redraw it.
                app.world_mut().resource_mut::<State>().seen = None;
                app.update();
                let rebuilt = self::table(&mut app)?;
                assert_ne!(rebuilt, table, "{kind:?}");
                let offset = app.world().get::<ScrollPosition>(rebuilt);
                assert_eq!(offset.map(|p| p.0.y), Some(expected), "{kind:?}");
            }
            Ok(())
        })
        .map_err(|e| e.to_string())?
        .join()
        .map_err(|_| "highscores scroll scenario panicked".to_string())?
}

fn control(app: &mut App, kind: Kind) -> Result<Entity> {
    app.world_mut()
        .query::<(Entity, &Action)>()
        .iter(app.world())
        .find_map(|(entity, action)| (action.kind == kind).then_some(entity))
        .ok_or_else(|| format!("{kind:?} is absent"))
}

#[test]
fn an_answer_keeps_the_highscores_and_an_equal_one_their_buttons() -> Result {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| {
            let (link, commands, outbox) = play_channel();
            let queries = Arc::new(Mutex::new(Vec::new()));
            let runtime = oteryn_client_runtime::ClientRuntime::new().map_err(|e| e.to_string())?;
            runtime
                .spawn(run_session(Peer(queries.clone()), commands, outbox))
                .map_err(|e| e.to_string())?;
            let mut app = open_highscores(link)?;
            settle(&mut app)?;
            let frame = app.world().resource::<State>().frame;
            assert!(frame.is_some());
            let before = (table(&mut app)?, control(&mut app, Kind::Submit)?);
            // The same page again: the question and its equal answer leave every part alone.
            click(&mut app, Kind::Submit)?;
            assert_eq!(queries.lock().map_err(|e| e.to_string())?.len(), 2);
            assert_eq!(app.world().resource::<State>().frame, frame);
            let after = (table(&mut app)?, control(&mut app, Kind::Submit)?);
            assert_eq!(after, before);
            // Another page is shown in the same window.
            click(&mut app, Kind::Next)?;
            assert_eq!(app.world().resource::<State>().frame, frame);
            assert!(
                app.world_mut()
                    .query::<&Text>()
                    .iter(app.world())
                    .any(|text| text.0 == "52.")
            );
            assert!(app.world().get_entity(before.0).is_err());
            Ok(())
        })
        .map_err(|e| e.to_string())?
        .join()
        .map_err(|_| "highscores scenario panicked".to_string())?
}

fn table(app: &mut App) -> Result<Entity> {
    app.world_mut()
        .query_filtered::<Entity, With<ResultTable>>()
        .single(app.world())
        .map_err(|e| e.to_string())
}

#[test]
fn highscores_close_when_a_reply_redraws_them_in_the_same_frame() -> Result {
    let (mut app, _commands, _outbox) = opened_during_admission()?;
    app.update();
    let close = app
        .world_mut()
        .query::<(Entity, &Action)>()
        .iter(app.world())
        .find_map(|(entity, action)| (action.kind == Kind::Close).then_some(entity))
        .ok_or("Close")?;
    app.world_mut().trigger(Activate { entity: close });
    // What a reply between two frames does: the window no longer shows the current panel.
    app.world_mut().resource_mut::<State>().seen = None;
    app.update();
    let controls = &app.world().non_send::<HostOwner>().controls;
    assert_eq!(controls.highscores_generation, None, "Close was lost");
    Ok(())
}
#[test]
fn highscores_closed_during_admission_sends_no_read() -> Result {
    let (mut app, mut commands, outbox) = opened_during_admission()?;
    app.update();
    activate_kind(&mut app, Kind::Close)?;
    assert_eq!(
        app.world()
            .non_send::<HostOwner>()
            .controls
            .highscores_generation,
        None
    );
    outbox.fixture_finish_admission();
    assert!(
        commands.try_recv().is_err(),
        "closed highscores enqueued a read"
    );
    Ok(())
}
type Opened = (
    App,
    tokio::sync::mpsc::UnboundedReceiver<crate::combat_input::PlayCommand>,
    crate::play::Outbox,
);
fn opened_during_admission() -> Result<Opened> {
    use oteryn_input_actions::{ButtonState, KeyCode, Modifier, Modifiers, NormalizedInputEvent};
    let (link, commands, outbox) = play_channel();
    outbox.fixture_begin_admission();
    outbox.fixture_select_highscores();
    let mut owner = HostOwner::new(None).map_err(|error| error.to_string())?;
    owner.play = Some(crate::bevy_shell::owner::ActivePlay {
        link,
        view: crate::play::PlayView::new(oteryn_renderer::TileCoord::new(100, 100), 7, &[])
            .map_err(|error| error.to_string())?,
    });
    owner
        .settings
        .preferences
        .rebind("0009-highscores-open", "ALT+H")
        .map_err(|error| error.to_string())?;
    owner.route_input(
        &[NormalizedInputEvent::Key {
            code: KeyCode::new(11).map_err(|error| error.to_string())?,
            state: ButtonState::Pressed,
            modifiers: Modifiers::one(Modifier::Alt),
            repeat: false,
        }],
        false,
    );
    assert_eq!(
        owner.controls.highscores_generation,
        Some(owner.generation())
    );
    Ok((highscores_app(owner), commands, outbox))
}
