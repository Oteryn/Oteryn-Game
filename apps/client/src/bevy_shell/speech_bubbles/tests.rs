use super::logic::*;
use oteryn_client_runtime::chat::{ActorPosition, ChatLine, ChatSpeaker, ChatSpeechMode};
use std::num::NonZeroU64;

mod live_speech;
mod map_voices;
mod placement;

fn speech(name: &str, mode: Mode, text: &str, position: Position) -> Speech {
    Speech {
        name: name.into(),
        mode,
        text: text.into(),
        position,
    }
}

fn local(name: &str, text: &str, x: i32) -> ChatLine {
    ChatLine::Local {
        speaker: ChatSpeaker {
            identity: Default::default(),
            generation: NonZeroU64::MIN,
        },
        speaker_name: name.into(),
        mode: ChatSpeechMode::Say,
        text: text.into(),
        position: ActorPosition { x, y: 2, floor: 7 },
    }
}

const HERE: Position = (10, 20, 7);

fn first(texts: &Texts) -> Option<&StaticText> {
    texts.iter().next()
}

#[test]
fn same_position_name_and_mode_join_one_text() {
    let mut texts = Texts::default();
    texts.add(&speech("Ann", Mode::Say, "one", HERE), 0);
    texts.add(&speech("Ann", Mode::Say, "two", HERE), 10);
    assert_eq!(texts.iter().count(), 1);
    assert_eq!(
        first(&texts).map(StaticText::compose).as_deref(),
        Some("Ann says:\none\ntwo")
    );
}

#[test]
fn another_name_mode_or_position_is_a_separate_text() {
    let mut texts = Texts::default();
    texts.add(&speech("Ann", Mode::Say, "a", HERE), 0);
    texts.add(&speech("Bob", Mode::Say, "b", HERE), 0);
    texts.add(&speech("Ann", Mode::Yell, "c", HERE), 0);
    texts.add(&speech("Ann", Mode::Say, "d", (11, 20, 7)), 0);
    assert_eq!(texts.iter().count(), 4);
}

#[test]
fn a_text_keeps_ten_messages_and_drops_the_oldest() {
    let mut texts = Texts::default();
    for n in 0..12 {
        texts.add(&speech("Ann", Mode::Say, &format!("m{n}"), HERE), 0);
    }
    let text = first(&texts).map(|t| (t.len(), t.compose()));
    let expected = format!(
        "Ann says:\n{}",
        (2..12)
            .map(|n| format!("m{n}"))
            .collect::<Vec<_>>()
            .join("\n")
    );
    assert_eq!(text, Some((MAX_MESSAGES, expected)));
}

#[test]
fn lifetime_is_sixty_ms_per_char_at_least_three_seconds_and_doubled_for_a_yell() {
    assert_eq!(lifetime_ms(Mode::Say, "hi"), 3000);
    assert_eq!(lifetime_ms(Mode::Say, &"x".repeat(50)), 3000);
    assert_eq!(lifetime_ms(Mode::Say, &"x".repeat(100)), 6000);
    assert_eq!(lifetime_ms(Mode::Whisper, &"x".repeat(100)), 6000);
    assert_eq!(lifetime_ms(Mode::Yell, "hi"), 6000);
    assert_eq!(lifetime_ms(Mode::Yell, &"x".repeat(100)), 12000);
    assert_eq!(lifetime_ms(Mode::Say, &"ł".repeat(100)), 6000);
}

#[test]
fn the_first_message_expires_alone_then_the_empty_text_goes() {
    let mut texts = Texts::default();
    texts.add(&speech("Ann", Mode::Say, "one", HERE), 0);
    texts.add(&speech("Ann", Mode::Say, "two", HERE), 2000);
    texts.expire(2999);
    assert_eq!(first(&texts).map(StaticText::len), Some(2));
    texts.expire(3000);
    assert_eq!(
        first(&texts).map(StaticText::compose).as_deref(),
        Some("Ann says:\ntwo")
    );
    texts.expire(5000);
    assert!(first(&texts).is_none());
}

#[test]
fn header_and_colour_follow_the_mode() {
    assert_eq!(header(Mode::Say, "Ann"), "Ann says:\n");
    assert_eq!(header(Mode::Whisper, "Ann"), "Ann whispers:\n");
    assert_eq!(header(Mode::Yell, "Ann"), "Ann yells:\n");
    assert_eq!(header(Mode::MonsterSay, "Rat"), "");
    let yell = Mode::from(ChatSpeechMode::MonsterYell);
    assert_eq!(header(yell, "Rat"), "");
    assert_eq!(colour(yell), colour(Mode::MonsterSay));
    assert_eq!(
        lifetime_ms(yell, "A"),
        2 * lifetime_ms(Mode::MonsterSay, "A")
    );
    for mode in [Mode::Say, Mode::Whisper, Mode::Yell] {
        assert_eq!(colour(mode), [240, 240, 0]);
    }
    assert_eq!(colour(Mode::MonsterSay), [254, 101, 0]);
    let mut texts = Texts::default();
    texts.add(&speech("Rat", Mode::MonsterSay, "squeak", HERE), 0);
    assert_eq!(
        first(&texts).map(StaticText::compose).as_deref(),
        Some("squeak")
    );
}

/// As on the map, each floor above is drawn a tile further north west, each below south east.
#[test]
fn speech_of_another_floor_hangs_where_that_floor_is_drawn() {
    let mut texts = Texts::default();
    for floor in 6..=9 {
        texts.add(&speech("Ann", Mode::Say, "hi", (30, 40, floor)), 0);
    }
    // Chat carries the legacy floor (surface 7); a live map view is on its native floor (-7).
    for camera in [7, -7] {
        let tiles: Vec<_> = texts.iter().map(|text| text.tile(camera)).collect();
        assert_eq!(tiles, [(29, 39), (30, 40), (31, 41), (32, 42)]);
    }
}

#[test]
fn what_an_npc_says_aloud_is_yellow_without_the_braces_of_its_keywords() {
    let line = local("Ned", "I {trade} {goods, wares} for {} {gold", 5);
    let npc = Speech::from_line(&line, |_| true);
    assert_eq!(
        npc,
        Some(speech(
            "Ned",
            Mode::NpcAloud,
            "I trade goods, wares for {} {gold",
            (5, 2, 7)
        ))
    );
    // A crier yells; the braces go all the same.
    let mut yelled = line;
    if let ChatLine::Local { mode, .. } = &mut yelled {
        *mode = ChatSpeechMode::Yell;
    }
    assert_eq!(
        Speech::from_line(&yelled, |_| true),
        Some(speech(
            "Ned",
            Mode::Yell,
            "I trade goods, wares for {} {gold",
            (5, 2, 7)
        ))
    );
    for mode in [Mode::Npc, Mode::NpcAloud] {
        assert_eq!(header(mode, "Ned"), "Ned says:\n");
    }
    assert_eq!(colour(Mode::NpcAloud), [240, 240, 0]);
    assert_eq!(colour(Mode::Npc), [95, 247, 247]);
}

#[test]
fn wrap_width_is_275() {
    assert_eq!(WRAP_WIDTH_PX, 275.0);
}

#[test]
fn rect_is_centred_above_the_tile_and_bound_inside_the_viewport() {
    assert_eq!(
        layout_rect((200.0, 100.0), (80.0, 30.0), (500.0, 400.0), 2.0),
        (176.0, 41.0)
    );
    assert_eq!(
        layout_rect((0.0, 10.0), (80.0, 30.0), (500.0, 400.0), 2.0),
        (0.0, 0.0)
    );
    assert_eq!(
        layout_rect((490.0, 430.0), (80.0, 30.0), (500.0, 400.0), 2.0),
        (420.0, 370.0)
    );
}

#[test]
fn only_local_lines_become_speech_and_only_new_ones_are_taken() {
    assert_eq!(Speech::from_line(&ChatLine::Dropped, |_| false), None);
    assert_eq!(
        Speech::from_line(&local("Ann", "hi", 5), |_| false),
        Some(speech("Ann", Mode::Say, "hi", (5, 2, 7)))
    );
    let a = local("Ann", "a", 1);
    let b = local("Ann", "b", 2);
    let c = local("Ann", "c", 3);
    assert_eq!(
        new_lines(0, 1, std::slice::from_ref(&a)),
        std::slice::from_ref(&a)
    );
    assert_eq!(
        new_lines(2, 3, &[a.clone(), b.clone(), c.clone()]),
        std::slice::from_ref(&c)
    );
    // A full log drops its oldest line as it takes the newest.
    assert_eq!(
        new_lines(2, 3, &[b.clone(), c.clone()]),
        std::slice::from_ref(&c)
    );
    assert!(new_lines(3, 3, std::slice::from_ref(&b)).is_empty());
}

#[test]
fn an_unmeasured_text_stays_visible_to_layout_and_transparent() {
    use bevy::prelude::{Alpha, Color, TextColor, Visibility, World};
    let mut world = World::new();
    let entity = world.spawn(super::unmeasured(Color::WHITE)).id();
    assert_ne!(world.get::<Visibility>(entity), Some(&Visibility::Hidden));
    assert_eq!(
        world.get::<TextColor>(entity).map(|c| c.0.alpha()),
        Some(0.)
    );
}

fn bubble_app() -> Result<(bevy::prelude::App, crate::play::Outbox), Box<dyn std::error::Error>> {
    use super::super::{
        game_ui::viewport::WorldViewport,
        owner::{ActivePlay, HostOwner},
        ui::Skins,
    };
    use bevy::prelude::*;
    let mut host = HostOwner::new(None)?;
    let (link, _, outbox) = crate::play::play_channel();
    host.play = Some(ActivePlay {
        view: crate::play::PlayView::new(oteryn_renderer::TileCoord::new(10, 2), 7, &[])?,
        link,
    });
    let mut app = App::new();
    app.insert_non_send(host)
        .init_resource::<WorldViewport>()
        .init_resource::<Time>()
        .init_resource::<super::SpeechBubbles>()
        .insert_resource(Skins {
            buttons: oteryn_client_ui_bevy::ButtonImages {
                up: default(),
                down: default(),
            },
            checked: default(),
            unchecked: default(),
            frame: default(),
            inset: default(),
            font: default(),
        })
        .add_systems(Update, super::project);
    app.world_mut()
        .spawn((Window::default(), bevy::window::PrimaryWindow));
    app.update();
    Ok((app, outbox))
}

fn receive(
    app: &mut bevy::prelude::App,
    outbox: &crate::play::Outbox,
    lines: Vec<ChatLine>,
    serial: u64,
) {
    let line = lines.last().cloned();
    if let Some(line) = line {
        outbox.push(vec![oteryn_session::SessionEvent::ChatLine(
            oteryn_session::AppliedDelta {
                server_sequence: serial,
                base_revision: serial - 1,
                new_revision: serial,
                value: line,
            },
        )]);
    }
    crate::play::feature_0007_chat::protocol::bevy_chat_fixture(outbox, Default::default(), lines);
    app.update();
}

#[test]
fn repeated_speech_in_a_full_log_refreshes_through_project()
-> Result<(), Box<dyn std::error::Error>> {
    let (mut app, outbox) = bubble_app()?;
    let lines = vec![local("Ann", "again", 10); 64];
    receive(&mut app, &outbox, lines.clone(), 1);
    receive(&mut app, &outbox, lines, 2);
    let state = app.world().resource::<super::SpeechBubbles>();
    assert_eq!(first(&state.texts).map(StaticText::len), Some(2));
    Ok(())
}

#[test]
fn communication_filters_apply_before_speech_is_retained() -> Result<(), Box<dyn std::error::Error>>
{
    use oteryn_client_ui::chat::CommunicationList;
    for list in [CommunicationList::Ignore, CommunicationList::Blacklist] {
        let (mut app, outbox) = bubble_app()?;
        app.world()
            .non_send::<super::super::owner::HostOwner>()
            .play
            .as_ref()
            .ok_or("play")?
            .link
            .chat_communication(Some(list), "Ann", true);
        receive(&mut app, &outbox, vec![local("Ann", "hidden", 10)], 1);
        assert!(first(&app.world().resource::<super::SpeechBubbles>().texts).is_none());
    }
    Ok(())
}

#[test]
fn speech_tracks_the_walk_camera_before_layout() -> Result<(), Box<dyn std::error::Error>> {
    use bevy::prelude::*;
    let (mut app, outbox) = bubble_app()?;
    receive(&mut app, &outbox, vec![local("Ann", "hello", 10)], 1);
    app.update();
    let entity = app.world().resource::<super::SpeechBubbles>().entities[0];
    // Feed a measured layout to the real projector without loading external font assets.
    app.world_mut()
        .entity_mut(entity)
        .insert(bevy::text::TextLayoutInfo {
            size: Vec2::new(80., 20.),
            ..default()
        });
    app.update();
    let before = app
        .world()
        .get::<Transform>(entity)
        .ok_or("transform")?
        .translation;
    // The speaker stays on its tile while the own actor steps; the view recentres on the actor.
    let speaker = oteryn_renderer::TileCoord::new(10, 2);
    let view_of = |app: &App| -> Result<f32, Box<dyn std::error::Error>> {
        let host = app.world().non_send::<super::super::owner::HostOwner>();
        Ok(host
            .play
            .as_ref()
            .ok_or("play")?
            .view
            .scene()
            .view()
            .tile_to_screen(speaker)[0])
    };
    let glide_at =
        |app: &App, at: std::time::Instant| -> Result<Option<f32>, Box<dyn std::error::Error>> {
            let host = app.world().non_send::<super::super::owner::HostOwner>();
            Ok(host
                .play
                .as_ref()
                .ok_or("play")?
                .view
                .camera_offset(at)
                .map(|[x, _]| x))
        };
    let tile_before = view_of(&app)?;
    {
        let mut host = app
            .world_mut()
            .non_send_mut::<super::super::owner::HostOwner>();
        host.play
            .as_mut()
            .ok_or("play")?
            .view
            .apply(&oteryn_session::StepOutcome {
                step_wait_ms: 0,
                command_id: 1,
                status: oteryn_session::CommandStatus::Accepted,
                disposition: oteryn_session::StepDisposition::Moved,
                result_server_sequence: 1,
                world_spatial_delta: Some(oteryn_session::AppliedDelta {
                    server_sequence: 1,
                    base_revision: 0,
                    new_revision: 1,
                    value: oteryn_session::WorldSpatialObservation {
                        content_generation: [0; 32],
                        actor_position: ActorPosition {
                            x: 11,
                            y: 2,
                            floor: 7,
                        },
                    },
                }),
                world_object_overlay_delta: None,
                gate_message_id: None,
            })?;
    }
    let tile_after = view_of(&app)?;
    // The projector reads the wall clock inside the update, so the camera offset it used lies
    // between the offsets just before and just after that update.
    let started = std::time::Instant::now();
    let early =
        glide_at(&app, started)?.ok_or("the own step must still glide during the update")?;
    app.update();
    let late = glide_at(&app, std::time::Instant::now())?.unwrap_or(0.);
    let after = app
        .world()
        .get::<Transform>(entity)
        .ok_or("transform")?
        .translation;
    let scale = app
        .world_mut()
        .query::<&Window>()
        .single(app.world())?
        .scale_factor();
    let jump = tile_after - tile_before;
    let (low, high) = ((jump + early) / scale, (jump + late) / scale);
    let moved = after.x - before.x;
    assert!(
        moved >= low.min(high) - 0.01 && moved <= low.max(high) + 0.01,
        "bubble must glide with speaker: {before:?} -> {after:?}, camera bracket {low}..{high}"
    );
    Ok(())
}

#[test]
fn committed_activity_scope_discards_source_speech() -> Result<(), Box<dyn std::error::Error>> {
    use oteryn_session::{AppliedDelta, GatedSnapshot, SessionEvent, activity_scope::*};
    let (mut app, outbox) = bubble_app()?;
    receive(&mut app, &outbox, vec![local("Ann", "source", 10)], 1);
    assert!(first(&app.world().resource::<super::SpeechBubbles>().texts).is_some());
    let id = |n| {
        let mut id = [n; 16];
        id[6] = 0x70;
        id[8] = 0x80;
        id
    };
    let payload = encode_activity_scope(&ActivityScopeSnapshot {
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
    })
    .map_err(|e| format!("{e:?}"))?;
    outbox.push(vec![SessionEvent::GatedSnapshotReplaced(AppliedDelta {
        server_sequence: 2,
        base_revision: 0,
        new_revision: 1,
        value: GatedSnapshot {
            domain_id: STATE_DOMAIN_ACTIVITY_SCOPE,
            snapshot_type: 1,
            revision: 1,
            payload,
        },
    })]);
    app.update();
    assert!(first(&app.world().resource::<super::SpeechBubbles>().texts).is_none());
    Ok(())
}

#[test]
fn speech_receipts_wait_for_the_matching_log_snapshot() -> Result<(), Box<dyn std::error::Error>> {
    let (mut app, outbox) = bubble_app()?;
    let first_line = local("Ann", "one", 10);
    let next_line = local("Bob", "two", 11);
    receive(&mut app, &outbox, vec![first_line.clone()], 1);
    outbox.push(vec![oteryn_session::SessionEvent::ChatLine(
        oteryn_session::AppliedDelta {
            server_sequence: 2,
            base_revision: 1,
            new_revision: 2,
            value: next_line.clone(),
        },
    )]);
    app.update();
    assert_eq!(
        first(&app.world().resource::<super::SpeechBubbles>().texts).map(StaticText::len),
        Some(1)
    );
    crate::play::feature_0007_chat::protocol::bevy_chat_fixture(
        &outbox,
        Default::default(),
        vec![first_line, next_line],
    );
    app.update();
    let state = app.world().resource::<super::SpeechBubbles>();
    assert_eq!(state.texts.iter().count(), 2);
    assert!(
        state
            .texts
            .iter()
            .any(|text| text.compose() == "Bob says:\ntwo")
    );
    Ok(())
}

#[test]
fn dismiss_screen_messages_clears_projected_speech() -> Result<(), Box<dyn std::error::Error>> {
    use crate::bevy_shell::owner::HostOwner;
    use oteryn_input_actions::{ButtonState, KeyCode, Modifier, Modifiers, NormalizedInputEvent};
    let (mut app, outbox) = bubble_app()?;
    receive(&mut app, &outbox, vec![local("Ann", "hello", 10)], 1);
    assert_eq!(
        app.world()
            .resource::<super::SpeechBubbles>()
            .entities
            .len(),
        1
    );
    let host = app.world().non_send::<HostOwner>();
    assert!(
        host.play
            .as_ref()
            .ok_or("play")?
            .view
            .notification_input(&[NormalizedInputEvent::Key {
                code: KeyCode::new(65)?,
                state: ButtonState::Pressed,
                modifiers: Modifiers::one(Modifier::Control)
                    .with(Modifier::Alt)
                    .with(Modifier::Shift),
                repeat: false,
            }])
    );
    app.update();
    assert!(
        app.world()
            .resource::<super::SpeechBubbles>()
            .entities
            .is_empty()
    );
    receive(&mut app, &outbox, vec![local("Ann", "later", 10)], 2);
    assert_eq!(
        app.world()
            .resource::<super::SpeechBubbles>()
            .entities
            .len(),
        1
    );
    Ok(())
}

/// The words over the map after the character drank a potion, with the option on or off.
async fn potion_words(shown: bool) -> Result<Vec<String>, Box<dyn std::error::Error>> {
    use super::{HostOwner, SpeechBubbles, WorldViewport, project};
    use crate::play::{PlayView, play_channel};
    use bevy::{asset::AssetPlugin, prelude::*, window::PrimaryWindow};
    use oteryn_renderer::TileCoord;

    let mut owner = HostOwner::new(None)?;
    owner.settings.preferences.game_window.potion_messages = shown;
    let (link, _, outbox) = play_channel();
    let mut view = PlayView::new(TileCoord::new(100, 100), 7, &[])?;
    view.set_preferences(owner.settings.preferences.clone())?;
    owner.play = Some(crate::bevy_shell::owner::ActivePlay { view, link });
    let mut app = App::new();
    app.add_plugins((MinimalPlugins, AssetPlugin::default()))
        .init_asset::<Font>()
        .init_asset::<Image>()
        .insert_non_send(owner)
        .init_resource::<Time>()
        .init_resource::<WorldViewport>()
        .init_resource::<SpeechBubbles>()
        .add_systems(Startup, crate::bevy_shell::ui::setup)
        .add_systems(Update, project);
    app.world_mut().spawn((Window::default(), PrimaryWindow));
    app.update();
    outbox
        .bevy_potion_receipt(ActorPosition {
            x: 100,
            y: 100,
            floor: 7,
        })
        .await?;
    app.update();
    let words = app
        .world_mut()
        .query::<&Text2d>()
        .iter(app.world())
        .map(|text| text.0.clone())
        .collect();
    let owner = app.world().non_send::<HostOwner>();
    assert!(
        owner
            .play
            .as_ref()
            .ok_or("play")?
            .link
            .take_window_notices()
            .is_empty()
    );
    Ok(words)
}

#[tokio::test]
async fn audit_lane02_potion_use_draws_speech_in_the_world()
-> Result<(), Box<dyn std::error::Error>> {
    assert!(
        potion_words(true).await?.contains(&"Aaaah...".to_owned()),
        "the committed use receipt should draw local speech"
    );
    Ok(())
}

#[tokio::test]
async fn a_potion_is_drunk_in_silence_without_its_option() -> Result<(), Box<dyn std::error::Error>>
{
    assert!(!potion_words(false).await?.contains(&"Aaaah...".to_owned()));
    Ok(())
}
