//! Loot messages above the player.
use super::*;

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
                code: KeyCode::new(65)?,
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
    // Once its value is known, the same report shows the item in the colour of that value.
    outbox.analyser_catalogue_result(&oteryn_session::GatedCommandResult {
        command_id: 1,
        server_sequence: 3,
        status: oteryn_session::CommandStatus::Accepted,
        payload: oteryn_session::analyser_catalogue::encode_reply(&[
            oteryn_session::analyser_catalogue::ItemInfo {
                item_type: 31829,
                name: "silver token".into(),
                coin_worth: 10_000,
            },
        ])?,
    });
    app.update();
    assert_eq!(
        app.world().get::<Text>(loot).ok_or("loot")?.0,
        "Loot of a cave troll: "
    );
    assert!(
        app.world_mut()
            .query::<(&TextSpan, &TextColor)>()
            .iter(app.world())
            .any(|(span, color)| span.0 == "7 silver tokens."
                && color.0 == Color::srgb_u8(159, 157, 253))
    );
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
        assert_eq!(
            localized_loot("Loot of an orc: 2 bones, 2 daggers,").as_deref(),
            Some("Łup (orc): 2 kości, 2 sztylety,")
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
