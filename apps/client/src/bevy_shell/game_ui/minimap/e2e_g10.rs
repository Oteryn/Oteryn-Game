use super::*;
use bevy::{
    input::{
        ButtonState, InputPlugin,
        keyboard::{Key, KeyboardInput},
    },
    input_focus::InputDispatchPlugin,
    picking::{
        backend::HitData,
        events::{Pointer, PointerClick, PointerPress, PointerRelease, PointerState},
        pointer::{Location, PointerButton, PointerId},
    },
    ui_widgets::{ButtonPlugin, TextInputPlugin},
    window::{PrimaryWindow, WindowPlugin},
};
use oteryn_protocol_oteryn::{CharacterId, decode_server_accepted, decode_wire_envelope};
use oteryn_session::world_map::WorldMapViewSnapshot;
use oteryn_session::{Admission, CLIENT_SUPPORTED_CAPABILITIES, Session, read_frame};
use sha2::{Digest, Sha256};
use std::{
    path::{Path, PathBuf},
    time::Duration,
};
use tokio::io::AsyncWriteExt;

type Error = Box<dyn std::error::Error>;

fn uuid(text: &str) -> Result<[u8; 16], Error> {
    Ok(u128::from_str_radix(&text.replace('-', ""), 16)?.to_be_bytes())
}

async fn admission(
    path: &Path,
    character: CharacterId,
    world: [u8; 16],
    session_id: [u8; 16],
    sequence: u64,
    expected_sha256: &str,
) -> Result<WorldMapViewSnapshot, Error> {
    let capture = std::fs::read(path)?;
    let digest: String = Sha256::digest(&capture)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    assert_eq!(digest, expected_sha256);
    let accepted = read_frame(&mut capture.as_slice()).await?;
    let envelope = decode_wire_envelope(&accepted)?;
    assert_eq!(
        *decode_server_accepted(envelope.payload())?
            .world_id
            .as_bytes(),
        world
    );

    let (client, mut peer) = tokio::io::duplex(capture.len().max(64 * 1024));
    let transfer = tokio::spawn(async move {
        read_frame(&mut peer).await?;
        peer.write_all(&capture).await?;
        peer.shutdown().await?;
        Ok::<_, oteryn_session::SessionError>(())
    });
    let session = Session::admit(
        client,
        Admission {
            appearance_items: None,
            schema_revision: 1,
            character_id: character,
            admission_material: b"offline-replay",
            client_build_id: "oteryn-client/g10-replay",
            supported_capabilities: CLIENT_SUPPORTED_CAPABILITIES,
            deadline: Duration::from_secs(5),
        },
    )
    .await?;
    tokio::time::timeout(Duration::from_secs(5), transfer).await???;
    assert_eq!(
        *session.join_snapshot().game_session_id.as_bytes(),
        session_id
    );
    assert_eq!(session.last_server_sequence(), sequence);
    let map = session.world_map_snapshot().ok_or("missing admitted map")?;
    assert_eq!(map.header.origin, session.world_spatial().actor_position);
    assert!(
        map.tiles
            .iter()
            .any(|tile| tile.position == map.header.origin && tile.ground_speed > 0)
    );
    Ok(map)
}

fn click_marker_button(app: &mut App, caption: &str) -> Result<(), Error> {
    let mut captions = app.world_mut().query::<(&Text, &ChildOf)>();
    let mut buttons = captions
        .iter(app.world())
        .filter_map(|(text, parent)| (text.0 == caption).then_some(parent.parent()));
    let entity = buttons.next().ok_or("missing marker button")?;
    assert!(
        buttons.next().is_none(),
        "duplicate marker button: {caption}"
    );
    let pointer = Pointer::new(
        PointerId::Mouse,
        Location {
            target: bevy::camera::NormalizedRenderTarget::None {
                width: 124,
                height: 100,
            },
            position: Vec2::ZERO,
        },
    );
    let button = PointerButton::Primary;
    let hit = HitData::new(Entity::PLACEHOLDER, 0., None, None);
    app.world_mut().trigger(PointerPress {
        entity,
        pointer: pointer.clone(),
        button,
        hit: hit.clone(),
        count: 1,
    });
    app.world_mut().flush();
    assert!(app.world().get::<bevy::ui::Pressed>(entity).is_some());
    app.world_mut().trigger(PointerClick {
        entity,
        pointer: pointer.clone(),
        button,
        hit: hit.clone(),
        duration: Duration::ZERO,
        count: 1,
    });
    app.world_mut().flush();
    app.world_mut().trigger(PointerRelease {
        entity,
        pointer,
        button,
        hit,
    });
    app.update();
    Ok(())
}

fn assert_editor_closed(app: &mut App) {
    assert!(
        app.world_mut()
            .query::<&bevy::text::EditableText>()
            .iter(app.world())
            .next()
            .is_none(),
        "marker editor remained visible"
    );
}

async fn replay() -> Result<(), Error> {
    let capture = PathBuf::from(std::env::var_os("G10_REPLAY_DIR").ok_or("missing run capture")?);
    let character = CharacterId::decode(&uuid(&std::env::var("G10_REPLAY_CHARACTER")?)?)?;
    let world = std::env::var("G10_REPLAY_WORLD")?;
    let entry_session = uuid(&std::env::var("G10_REPLAY_ENTRY_SESSION")?)?;
    let relog_session = uuid(&std::env::var("G10_REPLAY_RELOG_SESSION")?)?;
    assert_ne!(entry_session, relog_session);
    let entry = admission(
        &capture.join("entry.frames"),
        character,
        uuid(&world)?,
        entry_session,
        std::env::var("G10_REPLAY_ENTRY_SEQUENCE")?.parse()?,
        &std::env::var("G10_REPLAY_ENTRY_SHA256")?,
    )
    .await?;
    let cache = tempfile::tempdir_in(&capture)?;
    let origin = entry.header.origin;
    let at = (origin.x, origin.y, origin.floor);
    let label = "Cyclopedia waypoint";
    let open = |snapshot: &WorldMapViewSnapshot| -> Result<App, Error> {
        let origin = snapshot.header.origin;
        let mut app = fixture()?;
        app.add_plugins((
            InputPlugin,
            InputDispatchPlugin,
            WindowPlugin::default(),
            bevy::text::TextPlugin,
            TextInputPlugin,
            ButtonPlugin,
        ))
        .init_resource::<UiScale>()
        .init_resource::<PointerState>()
        .add_message::<PointerRelease>()
        .add_systems(PostUpdate, bevy::ui::widget::update_editable_text_styles);
        let font = app
            .world_mut()
            .resource_mut::<Assets<Font>>()
            .add(Font::from_bytes(
                include_bytes!(concat!(
                    env!("CARGO_MANIFEST_DIR"),
                    "/tests/assets/FiraMono-subset.ttf"
                ))
                .to_vec(),
            ));
        app.world_mut()
            .resource_mut::<crate::bevy_shell::ui::Skins>()
            .font = font;
        let mut view = PlayView::new(
            oteryn_renderer::TileCoord::new(origin.x, origin.y),
            origin.floor,
            &[],
        )?;
        view.set_minimap_replay_cache(cache.path().to_owned());
        view.bind_minimap_world(&world);
        view.set_live_map(snapshot)?;
        app.world_mut()
            .non_send_mut::<HostOwner>()
            .play
            .as_mut()
            .ok_or("missing native play")?
            .view = view;
        app.update();
        Ok(app)
    };
    let marks = |app: &App| -> Result<Vec<(i32, i32, i16, String, u8)>, Error> {
        Ok(app
            .world()
            .non_send::<HostOwner>()
            .play
            .as_ref()
            .ok_or("missing native play")?
            .view
            .satellite_map(|_, marks| {
                marks
                    .iter()
                    .map(|mark| (mark.x, mark.y, mark.floor, mark.label.clone(), mark.color))
                    .collect()
            }))
    };
    let expected = vec![(at.0, at.1, at.2, label.to_owned(), 0)];
    {
        let mut app = open(&entry)?;
        assert!(marks(&app)?.is_empty());
        open_marker_editor(&mut app)?;
        let caption = format!("Map mark: {}, {}, floor {}", at.0, at.1, at.2);
        assert!(
            app.world_mut()
                .query::<&Text>()
                .iter(app.world())
                .any(|text| text.0 == caption)
        );
        let window = app
            .world_mut()
            .query_filtered::<Entity, With<PrimaryWindow>>()
            .single(app.world())?;
        let mut key = |key_code, logical_key, state, text: Option<&str>| {
            app.world_mut().write_message(KeyboardInput {
                key_code,
                logical_key,
                state,
                text: text.map(Into::into),
                repeat: false,
                window,
            });
            app.update();
        };
        let (modifier_code, modifier) = if cfg!(target_os = "macos") {
            (KeyCode::SuperLeft, Key::Super)
        } else {
            (KeyCode::ControlLeft, Key::Control)
        };
        key(modifier_code, modifier.clone(), ButtonState::Pressed, None);
        key(
            KeyCode::KeyA,
            Key::Character("a".into()),
            ButtonState::Pressed,
            None,
        );
        key(
            KeyCode::KeyA,
            Key::Character("a".into()),
            ButtonState::Released,
            None,
        );
        key(modifier_code, modifier, ButtonState::Released, None);
        key(
            KeyCode::Unidentified(bevy::input::keyboard::NativeKeyCode::Unidentified),
            Key::Unidentified(bevy::input::keyboard::NativeKey::Unidentified),
            ButtonState::Pressed,
            Some(label),
        );
        assert_eq!(
            app.world_mut()
                .query::<&bevy::text::EditableText>()
                .single(app.world())?
                .value(),
            label
        );
        click_marker_button(&mut app, "Save mark")?;
        assert_editor_closed(&mut app);
        assert_eq!(marks(&app)?, expected);
    }

    let relog = admission(
        &capture.join("relog.frames"),
        character,
        uuid(&world)?,
        relog_session,
        std::env::var("G10_REPLAY_RELOG_SEQUENCE")?.parse()?,
        &std::env::var("G10_REPLAY_RELOG_SHA256")?,
    )
    .await?;
    let mut app = open(&relog)?;
    assert_eq!(marks(&app)?, expected);
    open_marker_editor(&mut app)?;
    assert_eq!(
        app.world_mut()
            .query::<&bevy::text::EditableText>()
            .single(app.world())?
            .value(),
        label
    );
    click_marker_button(&mut app, "Remove mark")?;
    assert_editor_closed(&mut app);
    assert!(marks(&app)?.is_empty());
    drop(app);
    assert!(marks(&open(&relog)?)?.is_empty());
    println!(
        "G10_MINIMAP_REPLAY position={},{},{} icon=0 description={label:?} persisted=true removed=true",
        at.0, at.1, at.2
    );
    Ok(())
}

#[test]
#[ignore = "requires both original G10 live admission recordings"]
fn g10_replays_live_admissions_and_persists_exact_marker() -> Result<(), Error> {
    let result = std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| {
            let run = || -> Result<(), Error> {
                tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()?
                    .block_on(replay())
            };
            run().map_err(|error| error.to_string())
        })?
        .join()
        .map_err(|_| "G10 minimap replay panicked")?;
    Ok(result?)
}
