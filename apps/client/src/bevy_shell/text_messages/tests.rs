use super::*;
use crate::play::{PlayView, ReferencePreferences, play_channel};
use oteryn_session::{AppliedDelta, ServerMessage, SessionEvent};
use std::time::Duration;

type TestResult = Result<(), Box<dyn std::error::Error>>;

#[test]
fn screen_messages_reset_watermark_on_scope_namespace_change() -> TestResult {
    let (link, _, outbox) = play_channel();
    let mut view = PlayView::new(oteryn_renderer::TileCoord::new(100, 100), 7, &[])?;
    let message = |sequence, text: &str| {
        SessionEvent::ServerMessage(AppliedDelta {
            server_sequence: sequence,
            base_revision: 0,
            new_revision: 1,
            value: ServerMessage::StatusText(text.into()),
        })
    };
    outbox.push(vec![message(1000, "source")]);
    view.tick(&link).map_err(|_| "tick")?;
    let mut state = ScreenMessages::default();
    state.observe(&view, Duration::ZERO);
    view.apply_pushed(&crate::play::Pushed {
        scope_changed: true,
        ..Default::default()
    })?;
    outbox.push(vec![message(1, "destination")]);
    view.tick(&link).map_err(|_| "tick")?;
    state.observe(&view, Duration::from_secs(1));
    assert_eq!(
        state
            .visible(Area::Bottom, Duration::from_secs(1))
            .ok_or("message")?
            .text,
        "destination"
    );
    Ok(())
}

fn screen_app() -> (App, Entity) {
    let mut app = App::new();
    let world = app.world_mut().spawn_empty().id();
    app.insert_resource(GameRegions {
        vitals: world,
        minimap: world,
        equipment: world,
        containers: world,
        battle: world,
        skills: world,
        vip: world,
        analyzers: world,
        chat: world,
        bars: world,
        world,
    })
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
    });
    (app, world)
}

#[test]
fn otc_textmsg_setup_mounts_wrapping_noninteractive_areas_in_world() -> TestResult {
    let (mut app, world) = screen_app();
    app.add_systems(Startup, setup);
    app.update();
    let mut mounted_areas = Vec::new();
    for (area, node, layout, pickable, parent) in app
        .world_mut()
        .query::<(&ScreenArea, &Node, &TextLayout, &Pickable, &ChildOf)>()
        .iter(app.world())
    {
        assert_eq!(parent.parent(), world);
        assert_eq!(node.width, percent(80.));
        assert_eq!(layout.justify, Justify::Center);
        assert_eq!(layout.linebreak, TextLayout::default().linebreak);
        assert_eq!(*pickable, Pickable::IGNORE);
        mounted_areas.push(area.0);
    }
    assert_eq!(mounted_areas.len(), 7);
    assert!(Area::ALL.iter().all(|area| mounted_areas.contains(area)));
    Ok(())
}

#[test]
fn otc_textmsg_look_is_green_and_replaces_only_its_own_area() -> TestResult {
    let mut state = ScreenMessages::default();
    state.show(Area::Center, "warning", [245, 94, 94], Duration::ZERO);
    state.observe_look(
        &LookMessage {
            receipt: 1,
            text: "You see a sword.".into(),
        },
        Duration::ZERO,
    );
    let look = state
        .visible(Area::Look, Duration::ZERO)
        .ok_or("look area")?;
    assert_eq!(look.text, "You see a sword.");
    assert_eq!(look.colour, [0, 235, 0]);
    assert_eq!(
        state
            .visible(Area::Center, Duration::ZERO)
            .ok_or("warning")?
            .text,
        "warning"
    );
    state.observe_look(
        &LookMessage {
            receipt: 2,
            text: "You see a shield.".into(),
        },
        Duration::from_secs(1),
    );
    assert_eq!(
        state
            .visible(Area::Look, Duration::from_secs(1))
            .ok_or("replacement")?
            .text,
        "You see a shield."
    );
    assert!(state.visible(Area::Look, Duration::from_secs(5)).is_none());
    Ok(())
}

#[test]
fn otc_textmsg_default_bars_and_explicit_saved_choice() -> TestResult {
    let defaults = ReferencePreferences::default();
    assert!(defaults.creature_bars);
    assert_eq!(defaults.hud_names, [true; 3]);
    let mut saved = serde_json::to_value(defaults)?;
    saved
        .as_object_mut()
        .ok_or("settings object")?
        .remove("creature_bars");
    assert!(serde_json::from_value::<ReferencePreferences>(saved.clone())?.creature_bars);
    saved["creature_bars"] = false.into();
    assert!(!serde_json::from_value::<ReferencePreferences>(saved)?.creature_bars);
    Ok(())
}

#[test]
fn otc_textmsg_routes_real_server_delivery_and_keeps_chat() -> TestResult {
    let mut view = PlayView::new(oteryn_renderer::TileCoord::new(100, 100), 7, &[])?;
    view.use_shared_frontend();
    let (link, _commands, outbox) = play_channel();
    let messages = [
        (
            ServerMessage::StatusText("status".into()),
            Area::Bottom,
            [255; 3],
        ),
        (
            ServerMessage::Warning("warning".into()),
            Area::Center,
            [245, 94, 94],
        ),
        (
            ServerMessage::Advance("advance".into()),
            Area::Top,
            [255; 3],
        ),
    ];
    for (index, (value, _, _)) in messages.iter().enumerate() {
        outbox.push(vec![SessionEvent::ServerMessage(AppliedDelta {
            server_sequence: index as u64 + 1,
            base_revision: index as u64,
            new_revision: index as u64 + 1,
            value: value.clone(),
        })]);
    }
    view.tick(&link).map_err(|_| "tick")?;
    let mut state = ScreenMessages::default();
    state.observe(&view, Duration::ZERO);
    for (message, area, colour) in messages {
        let text = match message {
            ServerMessage::StatusText(text)
            | ServerMessage::Warning(text)
            | ServerMessage::Advance(text) => text,
            ServerMessage::BossDefeated(_)
            | ServerMessage::PartyLoot(_)
            | ServerMessage::LeaderMonsterKilled { .. } => {
                return Err("expected a text message".into());
            }
        };
        let shown = state
            .visible(area, Duration::ZERO)
            .ok_or("routed message")?;
        assert_eq!(shown.text, text);
        assert_eq!(shown.colour, colour);
        assert!(
            link.chat_panel()
                .console
                .notices
                .text(Default::default(), Default::default())
                .contains(&text)
        );
    }
    assert_eq!(view.server_messages().count(), 3);
    assert!(view.notification_text(false).is_empty());
    assert!(view.notification_text(true).is_empty());
    Ok(())
}

#[path = "boss_defeat_tests.rs"]
mod boss_defeat_tests;

#[test]
fn otc_textmsg_expiry_replacement_and_identical_new_receipt() -> TestResult {
    let mut view = PlayView::new(oteryn_renderer::TileCoord::new(100, 100), 7, &[])?;
    let (link, _commands, outbox) = play_channel();
    let mut state = ScreenMessages::default();
    for sequence in 1..=2 {
        outbox.push(vec![SessionEvent::ServerMessage(AppliedDelta {
            server_sequence: sequence,
            base_revision: sequence - 1,
            new_revision: sequence,
            value: ServerMessage::Warning("same".into()),
        })]);
        view.tick(&link).map_err(|_| "tick")?;
        state.observe(&view, Duration::from_secs(sequence - 1));
    }
    assert_eq!(
        state
            .visible(Area::Center, Duration::from_secs(1))
            .ok_or("replacement")?
            .text,
        "same"
    );
    assert!(
        state
            .visible(Area::Center, Duration::from_millis(4999))
            .is_some()
    );
    assert!(
        state
            .visible(Area::Center, Duration::from_secs(5))
            .is_none()
    );
    state.observe(&view, Duration::from_secs(6));
    assert!(
        state
            .visible(Area::Center, Duration::from_secs(6))
            .is_none()
    );
    state.show(
        Area::Center,
        "replacement",
        [245, 94, 94],
        Duration::from_secs(6),
    );
    assert_eq!(
        state
            .visible(Area::Center, Duration::from_secs(6))
            .ok_or("replacement")?
            .text,
        "replacement"
    );
    assert_eq!(visible_time("short"), Duration::from_secs(4));
    assert_eq!(visible_time(&"é".repeat(50)), Duration::from_secs(5));
    Ok(())
}

#[test]
fn otc_textmsg_existing_notice_controls_apply_to_screen_areas() -> TestResult {
    use crate::bevy_shell::owner::ActivePlay;
    use oteryn_input_actions::{ButtonState, KeyCode, Modifier, Modifiers, NormalizedInputEvent};
    let mut host = HostOwner::new(None)?;
    let (link, _commands, outbox) = play_channel();
    let mut view = PlayView::new(oteryn_renderer::TileCoord::new(100, 100), 7, &[])?;
    outbox.push(vec![SessionEvent::ServerMessage(AppliedDelta {
        server_sequence: 1,
        base_revision: 0,
        new_revision: 1,
        value: ServerMessage::Warning("Danger".into()),
    })]);
    view.tick(&link).map_err(|_| "tick")?;
    view.configure_notifications(false, false);
    host.play = Some(ActivePlay { view, link });
    let mut app = App::new();
    app.insert_non_send(host)
        .insert_resource(Time::<()>::default())
        .insert_resource(Time::<Real>::default());
    let text = app
        .world_mut()
        .spawn((
            ScreenArea(Area::Center),
            Text::new(""),
            TextColor::default(),
        ))
        .id();
    app.init_resource::<ScreenMessages>()
        .add_systems(Update, project);
    app.update();
    assert!(app.world().get::<Text>(text).ok_or("text")?.0.is_empty());
    {
        let host = app.world().non_send::<HostOwner>();
        host.play
            .as_ref()
            .ok_or("play")?
            .view
            .configure_notifications(true, true);
    }
    app.update();
    assert_eq!(app.world().get::<Text>(text).ok_or("text")?.0, "Danger");
    {
        let host = app.world().non_send::<HostOwner>();
        assert!(
            host.play.as_ref().ok_or("play")?.view.notification_input(&[
                NormalizedInputEvent::Key {
                    code: KeyCode::new(69)?,
                    state: ButtonState::Pressed,
                    modifiers: Modifiers::one(Modifier::Control)
                        .with(Modifier::Alt)
                        .with(Modifier::Shift),
                    repeat: false,
                }
            ])
        );
    }
    app.update();
    assert!(app.world().get::<Text>(text).ok_or("text")?.0.is_empty());
    Ok(())
}

#[test]
fn otc_textmsg_bevy_areas_clear_on_session_end() -> TestResult {
    use crate::bevy_shell::owner::ActivePlay;
    let mut host = HostOwner::new(None)?;
    let (link, _commands, outbox) = play_channel();
    let mut view = PlayView::new(oteryn_renderer::TileCoord::new(100, 100), 7, &[])?;
    outbox.push(vec![SessionEvent::ServerMessage(AppliedDelta {
        server_sequence: 1,
        base_revision: 0,
        new_revision: 1,
        value: ServerMessage::Warning("Danger".into()),
    })]);
    view.tick(&link).map_err(|_| "tick")?;
    host.play = Some(ActivePlay { view, link });
    let mut app = App::new();
    app.insert_non_send(host)
        .insert_resource(Time::<()>::default())
        .insert_resource(Time::<Real>::default());
    for area in Area::ALL {
        app.world_mut()
            .spawn((ScreenArea(area), Text::new(""), TextColor::default()));
    }
    app.init_resource::<ScreenMessages>()
        .add_systems(Update, project);
    app.update();
    for (area, text, colour) in app
        .world_mut()
        .query::<(&ScreenArea, &Text, &TextColor)>()
        .iter(app.world())
    {
        assert_eq!(text.0, if area.0 == Area::Center { "Danger" } else { "" });
        if area.0 == Area::Center {
            assert_eq!(colour.0, Color::srgb_u8(245, 94, 94));
        }
    }
    app.world_mut()
        .resource_mut::<Time<Real>>()
        .advance_by(Duration::from_secs(4));
    app.update();
    assert!(
        app.world_mut()
            .query::<&Text>()
            .iter(app.world())
            .all(|text| text.0.is_empty())
    );
    app.world_mut().non_send_mut::<HostOwner>().play = None;
    app.update();
    assert_eq!(app.world().resource::<ScreenMessages>().last_sequence, None);
    Ok(())
}

#[test]
fn incoming_private_message_projects_over_world() -> TestResult {
    let mut host = HostOwner::new(None)?;
    let (link, _, outbox) = play_channel();
    host.play = Some(crate::bevy_shell::owner::ActivePlay {
        view: PlayView::new(oteryn_renderer::TileCoord::new(100, 100), 7, &[])?,
        link,
    });
    let mut app = App::new();
    app.insert_non_send(host)
        .init_resource::<Time<Real>>()
        .init_resource::<ScreenMessages>()
        .add_systems(Update, project);
    for area in Area::ALL {
        app.world_mut()
            .spawn((ScreenArea(area), Text::default(), TextColor::default()));
    }
    app.update();
    let line = oteryn_session::ChatLine::Private {
        speaker_name: "Ann".into(),
        text: "Here".into(),
    };
    outbox.push(vec![SessionEvent::ChatLine(AppliedDelta {
        server_sequence: 1,
        base_revision: 0,
        new_revision: 1,
        value: line.clone(),
    })]);
    crate::play::feature_0007_chat::protocol::bevy_chat_fixture(
        &outbox,
        Default::default(),
        vec![line],
    );
    app.update();
    assert_eq!(
        app.world_mut()
            .query::<(&ScreenArea, &Text)>()
            .iter(app.world())
            .filter_map(|(area, text)| (text.0 == "Ann: Here").then_some(area.0))
            .collect::<Vec<_>>(),
        [Area::Private]
    );
    outbox.push(vec![SessionEvent::ChatSnapshot(AppliedDelta {
        server_sequence: 2,
        base_revision: 1,
        new_revision: 2,
        value: oteryn_session::ChatLog::default(),
    })]);
    app.update();
    assert!(
        app.world_mut()
            .query::<&Text>()
            .iter(app.world())
            .all(|t| t.0.is_empty()),
        "a recovery snapshot must not replay the previous private message"
    );
    outbox.bevy_party_selected(true, true, "Ann");
    outbox.push(vec![SessionEvent::ChatLine(AppliedDelta {
        server_sequence: 3,
        base_revision: 2,
        new_revision: 3,
        value: oteryn_session::ChatLine::Private {
            speaker_name: "Ann".into(),
            text: "Own echo".into(),
        },
    })]);
    app.update();
    assert!(
        app.world_mut()
            .query::<&Text>()
            .iter(app.world())
            .all(|t| t.0.is_empty())
    );
    let echo = oteryn_session::ChatLine::Private {
        speaker_name: "Sender".into(),
        text: "Outgoing".into(),
    };
    outbox.push(vec![SessionEvent::ChatLine(AppliedDelta {
        server_sequence: 4,
        base_revision: 3,
        new_revision: 4,
        value: echo.clone(),
    })]);
    crate::play::feature_0007_chat::protocol::bevy_chat_fixture(
        &outbox,
        Default::default(),
        vec![echo],
    );
    let play = app
        .world()
        .non_send::<HostOwner>()
        .play
        .as_ref()
        .ok_or("play")?;
    crate::play::feature_0007_chat::protocol::edit_chat_fixture(&play.link, |panel| {
        panel.recipients = vec![Some("Recipient".into())];
    });
    app.update();
    assert!(
        app.world_mut()
            .query::<&Text>()
            .iter(app.world())
            .all(|t| t.0.is_empty())
    );
    // History has published the first message but the next receipt is already in the mailbox.
    for (seq, message) in [(5, "Published"), (6, "Newest")] {
        let line = oteryn_session::ChatLine::Private {
            speaker_name: "Bryn".into(),
            text: message.into(),
        };
        outbox.push(vec![SessionEvent::ChatLine(AppliedDelta {
            server_sequence: seq,
            base_revision: seq - 1,
            new_revision: seq,
            value: line.clone(),
        })]);
        if seq == 5 {
            crate::play::feature_0007_chat::protocol::bevy_chat_fixture(
                &outbox,
                Default::default(),
                vec![line],
            );
        }
    }
    app.update();
    assert!(
        app.world_mut()
            .query::<&Text>()
            .iter(app.world())
            .any(|text| text.0 == "Bryn: Newest")
    );
    Ok(())
}

#[test]
fn confirmed_loot_paints_each_item_at_its_own_value() -> TestResult {
    use oteryn_session::analyser_transport::{AnalyserFact, AnalyserItemCount};
    let mut host = HostOwner::new(None)?;
    let (link, mut commands, outbox) = play_channel();
    host.play = Some(crate::bevy_shell::owner::ActivePlay {
        link,
        view: PlayView::new(oteryn_renderer::TileCoord::new(100, 100), 7, &[])?,
    });
    let mut app = App::new();
    app.insert_non_send(host)
        .init_resource::<Time<Real>>()
        .init_resource::<ScreenMessages>()
        .add_systems(Update, (project, loot::project).chain());
    for area in Area::ALL {
        app.world_mut()
            .spawn((ScreenArea(area), Text::default(), TextColor::default()));
    }
    app.update();
    let item = std::num::NonZeroU32::MIN;
    outbox.bevy_hud_fixture(&[], None);
    outbox.push(vec![SessionEvent::AnalyserFacts(AppliedDelta {
        server_sequence: 1,
        base_revision: 0,
        new_revision: 1,
        value: vec![AnalyserFact::KillLoot {
            race: None,
            corpse_items: vec![AnalyserItemCount {
                item_type: item,
                count: std::num::NonZeroU16::MIN,
            }],
            gold: 10000,
        }],
    })]);
    app.update();
    let crate::combat_input::PlayCommand::Feature(command) = commands.try_recv()? else {
        return Err("item query".into());
    };
    assert_eq!(command.kind, 734);
    outbox.analyser_catalogue_result(&oteryn_session::GatedCommandResult {
        command_id: 1,
        server_sequence: 2,
        status: oteryn_session::CommandStatus::Accepted,
        payload: oteryn_session::analyser_catalogue::encode_reply(&[
            oteryn_session::analyser_catalogue::ItemInfo {
                item_type: 1,
                name: "Crystal coin".into(),
                coin_worth: 10000,
            },
        ])?,
    });
    app.update();
    assert_eq!(
        app.world_mut()
            .query::<&TextSpan>()
            .iter(app.world())
            .count(),
        0
    );
    app.world_mut()
        .resource_mut::<Time<Real>>()
        .advance_by(Duration::from_millis(400));
    app.update();
    assert!(
        app.world_mut()
            .query::<(&TextSpan, &TextColor)>()
            .iter(app.world())
            .any(|(span, color)| span.0.contains("Crystal coin")
                && color.0 == Color::srgb_u8(159, 157, 253))
    );
    assert_eq!(
        app.world_mut()
            .query::<&TextSpan>()
            .iter(app.world())
            .count(),
        1,
        "the currency total already includes the coin shown on the corpse"
    );
    // These are separate wire fragments of one committed loot batch.
    use oteryn_protocol_oteryn::market_details as market;
    let value = 125_000;
    let stats = market::Statistics {
        definition: 2,
        as_of_us: 2_592_000_000_000,
        trades: 1,
        units: 1,
        minimum: Some(value),
        maximum: Some(value),
        average: Some(value),
        sell: market::PriceSummary {
            trades: 1,
            units: 1,
            minimum: Some(value),
            maximum: Some(value),
            average: Some(value),
        },
        ..Default::default()
    };
    outbox.bevy_market_initialize(true);
    assert!(
        app.world()
            .non_send::<HostOwner>()
            .play
            .as_ref()
            .ok_or("play")?
            .link
            .market_query(market::Query::Statistics { definition: 2 })
    );
    let crate::combat_input::PlayCommand::Feature(query) = commands.try_recv()? else {
        return Err("market query".into());
    };
    outbox.bevy_market_reply(
        &query,
        &oteryn_session::GatedCommandResult {
            command_id: 2,
            server_sequence: 3,
            status: oteryn_session::CommandStatus::Accepted,
            payload: market::encode_reply(&market::Reply::Statistics(stats))
                .map_err(|e| format!("{e:?}"))?,
        },
    );
    outbox.push(vec![SessionEvent::AnalyserFacts(AppliedDelta {
        server_sequence: 4,
        base_revision: 1,
        new_revision: 2,
        value: [
            std::num::NonZeroU32::MIN,
            std::num::NonZeroU32::new(2).ok_or("item definition")?,
        ]
        .into_iter()
        .map(|id| AnalyserFact::KillLoot {
            race: None,
            corpse_items: vec![AnalyserItemCount {
                item_type: id,
                count: std::num::NonZeroU16::MIN,
            }],
            gold: 0,
        })
        .collect(),
    })]);
    app.update();
    // A market quote is not an item name. Wait for the second catalogue entry.
    outbox.analyser_catalogue_result(&oteryn_session::GatedCommandResult {
        command_id: 3,
        server_sequence: 5,
        status: oteryn_session::CommandStatus::Accepted,
        payload: oteryn_session::analyser_catalogue::encode_reply(&[
            oteryn_session::analyser_catalogue::ItemInfo {
                item_type: 2,
                name: "Royal shield".into(),
                coin_worth: 0,
            },
        ])?,
    });
    app.world_mut()
        .resource_mut::<Time<Real>>()
        .advance_by(Duration::from_millis(400));
    app.update();
    let mut spans = app.world_mut().query::<(&TextSpan, &TextColor)>();
    assert_eq!(spans.iter(app.world()).count(), 2);
    assert!(
        spans
            .iter(app.world())
            .any(|(_, color)| color.0 == Color::srgb_u8(170, 85, 255)),
        "confirmed market value colours the non-currency item"
    );
    for (enabled, count) in [(false, 0), (true, 2)] {
        app.world_mut()
            .non_send_mut::<HostOwner>()
            .settings
            .preferences
            .game_window
            .messages = enabled;
        app.update();
        assert_eq!(spans.iter(app.world()).count(), count);
    }
    use oteryn_input_actions::{ButtonState, KeyCode, Modifier, Modifiers, NormalizedInputEvent};
    assert!(
        app.world()
            .non_send::<HostOwner>()
            .play
            .as_ref()
            .ok_or("play")?
            .view
            .notification_input(&[NormalizedInputEvent::Key {
                code: KeyCode::new(69)?,
                state: ButtonState::Pressed,
                modifiers: Modifiers::one(Modifier::Control)
                    .with(Modifier::Alt)
                    .with(Modifier::Shift),
                repeat: false,
            }])
    );
    app.update();
    app.world_mut().non_send_mut::<HostOwner>().play = None;
    app.update();
    let (link, _commands, outbox) = play_channel();
    app.world_mut().non_send_mut::<HostOwner>().play = Some(crate::bevy_shell::owner::ActivePlay {
        link,
        view: PlayView::new(oteryn_renderer::TileCoord::new(100, 100), 7, &[])?,
    });
    outbox.push(vec![SessionEvent::AnalyserFacts(AppliedDelta {
        server_sequence: 1,
        base_revision: 0,
        new_revision: 1,
        value: vec![AnalyserFact::KillLoot {
            race: None,
            corpse_items: vec![],
            gold: 5,
        }],
    })]);
    app.update();
    app.world_mut()
        .resource_mut::<Time<Real>>()
        .advance_by(Duration::from_millis(400));
    app.update();
    assert!(
        app.world_mut()
            .query::<&TextSpan>()
            .iter(app.world())
            .any(|text| text.0.contains('5')),
        "first loot of new session"
    );
    Ok(())
}

#[test]
fn general_message_switch_only_hides_game_window_text() -> TestResult {
    let mut owner = HostOwner::new(None)?;
    let (link, _commands, outbox) = play_channel();
    let mut view = PlayView::new(oteryn_renderer::TileCoord::new(100, 100), 7, &[])?;
    outbox.push(vec![SessionEvent::ServerMessage(AppliedDelta {
        server_sequence: 1,
        base_revision: 0,
        new_revision: 1,
        value: ServerMessage::StatusText("Confirmed status".into()),
    })]);
    view.tick(&link).map_err(|_| "tick")?;
    owner.play = Some(crate::bevy_shell::owner::ActivePlay { view, link });
    let mut app = App::new();
    app.insert_non_send(owner)
        .init_resource::<Time<Real>>()
        .init_resource::<ScreenMessages>()
        .add_systems(Update, project);
    let text = app
        .world_mut()
        .spawn((
            ScreenArea(Area::Bottom),
            Text::default(),
            TextColor::default(),
        ))
        .id();
    for (enabled, expected) in [
        (true, "Confirmed status"),
        (false, ""),
        (true, "Confirmed status"),
    ] {
        let mut owner = app.world_mut().non_send_mut::<HostOwner>();
        let mut options = serde_json::to_value(owner.settings.preferences.game_window)?;
        options["messages"] = enabled.into();
        owner.settings.preferences.game_window = serde_json::from_value(options)?;
        app.update();
        assert_eq!(app.world().get::<Text>(text).ok_or("text")?.0, expected);
    }
    Ok(())
}

#[test]
fn private_message_receipt_reaches_game_window_only_when_enabled() -> TestResult {
    private_message_receipt(true)?;
    private_message_receipt(false)
}

fn private_message_receipt(project_history: bool) -> TestResult {
    let mut owner = HostOwner::new(None)?;
    let (link, _commands, outbox) = play_channel();
    owner.play = Some(crate::bevy_shell::owner::ActivePlay {
        view: PlayView::new(oteryn_renderer::TileCoord::new(100, 100), 7, &[])?,
        link,
    });
    let mut app = App::new();
    app.insert_non_send(owner)
        .init_resource::<Time<Real>>()
        .init_resource::<ScreenMessages>()
        .add_systems(Update, project);
    let text = app
        .world_mut()
        .spawn((
            ScreenArea(Area::Private),
            Text::default(),
            TextColor::default(),
        ))
        .id();
    for (seq, enabled, ignored) in [(1, true, true), (2, true, false), (3, false, false)] {
        let mut host = app.world_mut().non_send_mut::<HostOwner>();
        let mut saved = serde_json::to_value(host.settings.preferences.game_window)?;
        assert!(host.play.as_ref().ok_or("play")?.link.chat_communication(
            Some(oteryn_client_ui::chat::CommunicationList::Ignore),
            "Bryn",
            ignored
        ));
        saved["private_messages"] = enabled.into();
        host.settings.preferences.game_window = serde_json::from_value(saved)?;
        let line = oteryn_session::ChatLine::Private {
            speaker_name: "Bryn".into(),
            text: "Hello".into(),
        };
        outbox.push(vec![SessionEvent::ChatLine(AppliedDelta {
            server_sequence: seq,
            base_revision: seq - 1,
            new_revision: seq,
            value: line.clone(),
        })]);
        if project_history {
            crate::play::feature_0007_chat::protocol::bevy_chat_fixture(
                &outbox,
                Default::default(),
                vec![line],
            );
        }
        // A second receipt for a different screen area arrives before Bevy's next frame.
        let play = host.play.as_ref().ok_or("play")?;
        let (_, action) = play
            .link
            .custom_hotkey_choices()
            .into_iter()
            .find(|(label, _)| label.to_lowercase().contains("whitelist"))
            .ok_or("ignore list shortcut")?;
        assert!(play.link.custom_hotkey_action(&play.view, &action));
        app.update();
        assert_eq!(
            app.world()
                .get::<Text>(text)
                .ok_or("text")?
                .0
                .contains("Bryn: Hello"),
            enabled && !ignored
        );
    }
    Ok(())
}

fn drop_tracker_screen_fixture(tracked: bool) -> Result<App, Box<dyn std::error::Error>> {
    use oteryn_session::analyser_transport::{AnalyserFact, AnalyserItemCount};
    use std::num::{NonZeroU16, NonZeroU32};

    let mut host = HostOwner::new(None)?;
    host.settings.preferences.game_window.loot_messages = false;
    let (link, _, outbox) = play_channel();
    outbox.bevy_analyser_initialize();
    outbox.bevy_drop_tracker_names();
    link.analyser_open();
    assert!(link.analyser_select("loot-tracker"));
    link.analyser_track_item("1", true);
    link.analyser_close();
    let item = NonZeroU32::new(if tracked { 1 } else { 2 }).ok_or("item type")?;
    host.play = Some(crate::bevy_shell::owner::ActivePlay {
        link,
        view: PlayView::new(oteryn_renderer::TileCoord::new(100, 100), 7, &[])?,
    });
    let (mut app, _) = screen_app();
    app.insert_non_send(host).init_resource::<Time<Real>>();
    install(&mut app);
    app.update();
    outbox.push(vec![SessionEvent::AnalyserFacts(AppliedDelta {
        server_sequence: 1,
        base_revision: 0,
        new_revision: 1,
        value: vec![AnalyserFact::KillLoot {
            race: Some(NonZeroU32::MIN),
            corpse_items: vec![AnalyserItemCount {
                item_type: item,
                count: NonZeroU16::MIN,
            }],
            gold: 0,
        }],
    })]);
    app.update();
    Ok(app)
}

#[test]
fn drop_tracker_tracked_kill_loot_shows_one_highlighted_alert() -> TestResult {
    let mut app = drop_tracker_screen_fixture(true)?;
    let alerts: Vec<_> = app
        .world_mut()
        .query::<(&Text, &TextColor)>()
        .iter(app.world())
        .filter(|(text, _)| !text.0.is_empty())
        .collect();
    assert_eq!(alerts.len(), 1);
    let (text, colour) = alerts[0];
    assert!(text.0.contains("Crystal coin"));
    assert!(text.0.contains("Cave rat"));
    assert_eq!(colour.0, Color::srgb_u8(255, 215, 0));

    app.world_mut()
        .resource_mut::<Time<Real>>()
        .advance_by(Duration::from_secs(10));
    app.update();
    assert!(
        app.world_mut()
            .query::<&Text>()
            .iter(app.world())
            .all(|text| text.0.is_empty())
    );
    Ok(())
}

#[test]
fn drop_tracker_untracked_kill_loot_shows_no_alert() -> TestResult {
    let mut app = drop_tracker_screen_fixture(false)?;
    assert!(
        app.world_mut()
            .query::<&Text>()
            .iter(app.world())
            .all(|text| text.0.is_empty())
    );
    Ok(())
}

#[test]
fn drop_tracker_queries_and_alerts_with_analyser_closed_and_loot_messages_off() -> TestResult {
    use oteryn_session::{
        CommandStatus, GatedCommandResult,
        analyser_catalogue::{ItemInfo, encode_reply},
        analyser_transport::{AnalyserFact, AnalyserItemCount},
    };
    use std::num::{NonZeroU16, NonZeroU32};

    let mut host = HostOwner::new(None)?;
    host.settings.preferences.game_window.loot_messages = false;
    let (link, mut commands, outbox) = play_channel();
    outbox.bevy_analyser_initialize();
    outbox.bevy_drop_tracker_names();
    link.analyser_auto_value("100");
    assert!(!link.analyser_panel().open);
    host.play = Some(crate::bevy_shell::owner::ActivePlay {
        link,
        view: PlayView::new(oteryn_renderer::TileCoord::new(100, 100), 7, &[])?,
    });
    let (mut app, _) = screen_app();
    app.insert_non_send(host).init_resource::<Time<Real>>();
    install(&mut app);
    app.update();
    outbox.push(vec![SessionEvent::AnalyserFacts(AppliedDelta {
        server_sequence: 1,
        base_revision: 0,
        new_revision: 1,
        value: vec![AnalyserFact::KillLoot {
            race: Some(NonZeroU32::MIN),
            corpse_items: vec![AnalyserItemCount {
                item_type: NonZeroU32::new(2).ok_or("item type")?,
                count: NonZeroU16::MIN,
            }],
            gold: 0,
        }],
    })]);
    app.update();
    let mut texts = app
        .world_mut()
        .query_filtered::<&Text, With<TrackedDropAlert>>();
    assert!(texts.single(app.world())?.0.is_empty());
    let crate::combat_input::PlayCommand::Feature(command) = commands.try_recv()? else {
        return Err("catalogue request".into());
    };
    assert_eq!(
        oteryn_session::analyser_catalogue::decode_request(&command.payload)?,
        vec![2]
    );
    outbox.analyser_catalogue_result(&GatedCommandResult {
        command_id: 1,
        server_sequence: 2,
        status: CommandStatus::Accepted,
        payload: encode_reply(&[ItemInfo {
            item_type: 2,
            name: "Gold coin".into(),
            coin_worth: 100,
        }])?,
    });
    app.update();
    assert_eq!(
        texts.single(app.world())?.0,
        "Tracked drop: Gold coin from Cave rat"
    );
    Ok(())
}

#[path = "tracked_drop_tests.rs"]
mod tracked_drops;

#[path = "audit_cases.rs"]
mod audit_cases;

#[test]
fn personal_loot_report_replaces_unresolved_item_above_player() -> TestResult {
    use oteryn_session::analyser_transport::{AnalyserFact, AnalyserItemCount};
    let mut host = HostOwner::new(None)?;
    let (link, _commands, outbox) = play_channel();
    let mut view = PlayView::new(oteryn_renderer::TileCoord::new(100, 100), 7, &[])?;
    let report = "Loot of a cave troll: 7 silver tokens.";
    outbox.bevy_hud_fixture(&[], None);
    outbox.push(vec![
        SessionEvent::AnalyserFacts(AppliedDelta {
            server_sequence: 1,
            base_revision: 0,
            new_revision: 1,
            value: vec![AnalyserFact::KillLoot {
                race: None,
                corpse_items: vec![AnalyserItemCount {
                    item_type: std::num::NonZeroU32::new(31829).ok_or("item")?,
                    count: std::num::NonZeroU16::new(7).ok_or("count")?,
                }],
                gold: 0,
            }],
        }),
        SessionEvent::ServerMessage(AppliedDelta {
            server_sequence: 2,
            base_revision: 0,
            new_revision: 1,
            value: ServerMessage::StatusText(report.into()),
        }),
    ]);
    view.tick(&link).map_err(|_| "tick")?;
    let fallback = link.loot_values();
    assert!(
        fallback.is_empty(),
        "unresolved names must not flash before the report"
    );
    host.play = Some(crate::bevy_shell::owner::ActivePlay { view, link });
    let mut app = App::new();
    app.insert_non_send(host)
        .init_resource::<Time<Real>>()
        .init_resource::<ScreenMessages>()
        .add_systems(Update, (project, loot::project).chain());
    let [loot, bottom] = [Area::Loot, Area::Bottom].map(|area| {
        app.world_mut()
            .spawn((ScreenArea(area), Text::default(), TextColor::default()))
            .id()
    });
    for (enabled, expected) in [(true, report), (false, ""), (true, report)] {
        app.world_mut()
            .non_send_mut::<HostOwner>()
            .settings
            .preferences
            .game_window
            .loot_messages = enabled;
        app.update();
        assert_eq!(app.world().get::<Text>(loot).ok_or("loot")?.0, expected);
        assert!(
            app.world()
                .get::<Text>(bottom)
                .ok_or("status")?
                .0
                .is_empty()
        );
        assert!(app.world().get::<Children>(loot).is_none());
    }
    app.world_mut()
        .resource_mut::<Time<Real>>()
        .advance_by(Duration::from_secs(5));
    app.update();
    assert!(
        app.world()
            .get::<Text>(loot)
            .ok_or("expired loot")?
            .0
            .is_empty()
    );
    Ok(())
}

#[test]
fn polish_loot_preserves_unknown_names_and_inflects_counts() {
    use crate::play::feature_local_text_messages::view::localized_loot;
    use oteryn_client_ui::localization::{Language, with_language};
    let report = "Loot of a muglex clan footman: 14 simple arrow, 14 gold coins.";
    with_language(Language::Pl, || {
        assert_eq!(
            localized_loot(report).as_deref(),
            Some("Łup (muglex clan footman): 14 prostych strzał, 14 złotych monet.")
        );
        assert_eq!(
            localized_loot("Loot of an orc: a simple arrow, 22 gold coins, Silver Crest.")
                .as_deref(),
            Some("Łup (orc): prosta strzała, 22 złote monety, Silver Crest.")
        );
        assert_eq!(
            localized_loot("Loot of a muglex clan footman: a bone, a dagger, 14 gold coins.")
                .as_deref(),
            Some("Łup (muglex clan footman): kość, sztylet, 14 złotych monet.")
        );
        assert_eq!(
            localized_loot("Loot of a muglex clan footman: a short sword, 5 gold coins.")
                .as_deref(),
            Some("Łup (muglex clan footman): krótki miecz, 5 złotych monet.")
        );
        assert_eq!(
            localized_loot("Loot of a muglex clan footman: a leather helmet, a leather armor, a dagger, 11 gold coins.")
                .as_deref(),
            Some("Łup (muglex clan footman): skórzany hełm, skórzana zbroja, sztylet, 11 złotych monet.")
        );
        assert_eq!(
            localized_loot("Loot of an orc: 2 bones, 2 daggers, 12 daggers.").as_deref(),
            Some("Łup (orc): 2 kości, 2 sztylety, 12 sztyletów.")
        );
        assert_eq!(
            localized_loot("Loot of a rat: nothing.").as_deref(),
            Some("Łup (rat): brak.")
        );
        assert!(localized_loot("Loot of Cave Rat").is_none());
        assert!(localized_loot("You received 14 gold coins.").is_none());
    });
    with_language(Language::En, || {
        assert_eq!(localized_loot(report).as_deref(), Some(report))
    });
}

#[test]
fn late_loot_report_does_not_flash_an_unresolved_count() -> TestResult {
    use oteryn_session::analyser_transport::{AnalyserFact, AnalyserItemCount};
    let mut host = HostOwner::new(None)?;
    let (link, _commands, outbox) = play_channel();
    let mut view = PlayView::new(oteryn_renderer::TileCoord::new(100, 100), 7, &[])?;
    outbox.bevy_hud_fixture(&[], None);
    outbox.push(vec![SessionEvent::AnalyserFacts(AppliedDelta {
        server_sequence: 1,
        base_revision: 0,
        new_revision: 1,
        value: vec![AnalyserFact::KillLoot {
            race: None,
            corpse_items: vec![AnalyserItemCount {
                item_type: std::num::NonZeroU32::new(31829).ok_or("item")?,
                count: std::num::NonZeroU16::new(14).ok_or("count")?,
            }],
            gold: 14,
        }],
    })]);
    view.tick(&link).map_err(|_| "tick")?;
    host.play = Some(crate::bevy_shell::owner::ActivePlay { view, link });
    let mut app = App::new();
    app.insert_non_send(host)
        .init_resource::<Time<Real>>()
        .init_resource::<ScreenMessages>()
        .add_systems(Update, (project, loot::project).chain());
    let id = app
        .world_mut()
        .spawn((
            ScreenArea(Area::Loot),
            Text::default(),
            TextColor::default(),
        ))
        .id();
    for dt in [0, 600] {
        app.world_mut()
            .resource_mut::<Time<Real>>()
            .advance_by(Duration::from_millis(dt));
        app.update();
        assert!(app.world().get::<Text>(id).ok_or("loot")?.0.is_empty());
        assert!(app.world().get::<Children>(id).is_none());
    }
    let report = "Loot of a muglex clan footman: 14 simple arrow, 14 gold coins.";
    outbox.push(vec![SessionEvent::ServerMessage(AppliedDelta {
        server_sequence: 2,
        base_revision: 0,
        new_revision: 1,
        value: ServerMessage::StatusText(report.into()),
    })]);
    {
        let mut host = app.world_mut().non_send_mut::<HostOwner>();
        let play = host.play.as_mut().ok_or("play")?;
        play.view.tick(&play.link).map_err(|_| "tick")?;
    }
    app.update();
    assert_eq!(app.world().get::<Text>(id).ok_or("loot")?.0, report);
    assert!(app.world().get::<Children>(id).is_none());
    Ok(())
}
