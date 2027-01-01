use crate::{combat_input::PlayCommand, play::play_channel};
use oteryn_client_runtime::{
    charm_progression::catalogue as wire,
    raw_feature::{CommandStatus, GatedCommandResult},
};

#[test]
fn t080_bestiary_catalogue_caller_keeps_confirmed_art_combat_and_loot()
-> Result<(), Box<dyn std::error::Error>> {
    let (link, mut receiver, outbox) = play_channel();
    crate::play::mailbox::lock(&link.mailbox)
        .properties
        .charm_progression
        .selected = true;
    link.bestiary_catalogue_request(0);
    let PlayCommand::Feature(command) = receiver.try_recv()? else {
        return Err("missing catalogue query".into());
    };
    assert_eq!((command.capability, command.kind), (67, 84));
    assert_eq!(
        wire::decode_request(&command.payload)
            .map_err(|e| format!("{e:?}"))?
            .race,
        0
    );
    link.bestiary_catalogue_request(0);
    assert!(receiver.try_recv().is_err());
    let stale = oteryn_client_runtime::raw_feature::FeatureCommand {
        capability: 67,
        kind: 84,
        payload: vec![8, 1],
    };
    outbox.properties_result(
        &stale,
        &GatedCommandResult {
            command_id: 99,
            server_sequence: 1,
            status: CommandStatus::Accepted,
            payload: vec![],
        },
    );
    assert!(link.charm_progression_panel().pending);
    let page = wire::Page {
        next: Some(9),
        categories: vec!["Forest dwellers".into()],
        cards: vec![
            wire::Card { echo_warden_completed: None, tracker_key: None,
                race: 7, outfit_look_type: 128, object_look_type: None,
                name: "Grove watcher".into(),
                category: "Forest dwellers".into(),
                detail: String::new(),
            },
            wire::Card { echo_warden_completed: None, tracker_key: None,
                race: 9, outfit_look_type: 0, object_look_type: Some(3058),
                name: "Moss keeper".into(),
                category: "Forest dwellers".into(),
                detail: String::new(),
            },
        ],
    };
    outbox.properties_result(
        &command,
        &GatedCommandResult {
            command_id: 1,
            server_sequence: 1,
            status: CommandStatus::Accepted,
            payload: wire::encode_page(&page).map_err(|e| format!("{e:?}"))?,
        },
    );
    assert!(
        oteryn_client_ui::charm_progression::bestiary_text(&link.charm_progression_panel())
            .contains("Grove watcher")
    );
    assert_eq!(link.charm_progression_panel().catalogue.page.cards[0].outfit_look_type, 128);
    assert_eq!(link.charm_progression_panel().catalogue.page.cards[1].object_look_type, Some(3058));
    link.bestiary_catalogue_request(7);
    assert_eq!(link.charm_progression_panel().fields[1], "9");
    assert!(
        oteryn_client_ui::charm_progression::bestiary_text(&link.charm_progression_panel())
            .contains("Moss keeper — category illustration")
    );
    link.bestiary_catalogue_request(6);
    assert_eq!(link.charm_progression_panel().fields[1], "7");
    assert!(receiver.try_recv().is_err());
    // Full creature details require a server-confirmed completed entry.
    crate::play::mailbox::lock(&link.mailbox)
        .properties
        .charm_progression
        .reply = Some(
        oteryn_client_runtime::charm_progression::CharmProgressionReply {
            totals: None,
            outcome: oteryn_client_runtime::charm_progression::CharmProgressionOutcome::Query,
            fee_gold: 0,
            bestiary: vec![
                oteryn_client_runtime::charm_progression::bestiary::BestiaryRaceProgress {
                    race: std::num::NonZeroU32::new(7).ok_or("race")?,
                    kill_count: 3,
                    kill_thresholds: [1, 2, 3],
                },
            ],
            charms: Default::default(),
        },
    );
    link.charm_progression_edit(1, "7".into());
    link.bestiary_catalogue_request(2);
    let PlayCommand::Feature(command) = receiver.try_recv()? else {
        return Err("missing creature detail query".into());
    };
    assert_eq!(
        wire::decode_request(&command.payload)
            .map_err(|e| format!("{e:?}"))?
            .race,
        7
    );
    let page = wire::Page { next: None, categories: page.categories, cards: vec![wire::Card { echo_warden_completed: None, tracker_key: None,
        race: 7, outfit_look_type: 128, object_look_type: None, name: "Grove watcher".into(), category: "Forest dwellers".into(),
        detail: "Health: 90\r\nExperience: 25\r\nResistance fire: 20/1%\r\nLoot:\r\nTwig: 1-2, 250000 ppm".into(),
    }] };
    outbox.properties_result(
        &command,
        &GatedCommandResult {
            command_id: 2,
            server_sequence: 2,
            status: CommandStatus::Accepted,
            payload: wire::encode_page(&page).map_err(|e| format!("{e:?}"))?,
        },
    );
    assert_eq!(link.charm_progression_panel().catalogue.detail_card.as_ref().ok_or("detail art")?.outfit_look_type, 128);
    let text = oteryn_client_ui::charm_progression::bestiary_text(&link.charm_progression_panel());
    assert!(text.contains("Grove watcher — category illustration"));
    assert!(text.contains("███████"));
    assert!(text.contains("Health: 90"));
    assert!(text.contains("Resistance fire: 20/1%"));
    assert!(text.contains("Twig: 1-2"));
    outbox.logged_out();
    link.bestiary_catalogue_request(0);
    assert!(receiver.try_recv().is_err());
    assert!(
        link.charm_progression_panel()
            .catalogue
            .page
            .cards
            .is_empty()
    );
    Ok(())
}

#[test]
fn t185_echo_warden_progress_survives_real_play_queue() -> Result<(), Box<dyn std::error::Error>> {
    let (link, mut receiver, outbox) = play_channel();
    crate::play::mailbox::lock(&link.mailbox)
        .properties
        .charm_progression
        .selected = true;
    link.charm_progression_edit(1, "7".into());
    for (completed, expected) in [
        (Some(0), "Echo Warden: 0/1 first defeat (incomplete)"),
        (Some(1), "Echo Warden: 1/1 first defeat (complete)"),
        (None, ""),
    ] {
        link.bestiary_catalogue_request(2);
        let PlayCommand::Feature(command) = receiver.try_recv()? else {
            return Err("missing detail request".into());
        };
        assert_eq!(command.payload.len(), 8);
        assert_eq!(command.payload[7], 1);
        // A server creature card with the explicit optional boolean at field 7.
        let mut row = vec![8, 7, 18, 3, b'R', b'a', b't', 26, 1, b'F', 34, 0];
        if let Some(completed) = completed {
            row.extend([56, completed]);
        }
        let mut payload = vec![18, u8::try_from(row.len())?];
        payload.extend(row);
        payload.extend([26, 1, b'F']);
        outbox.properties_result(
            &command,
            &GatedCommandResult {
                command_id: 1,
                server_sequence: 1,
                status: CommandStatus::Accepted,
                payload,
            },
        );
        let panel = link.charm_progression_panel();
        let text = oteryn_client_ui::charm_progression::bestiary_text(&panel);
        assert_eq!(
            panel.catalogue.echo_warden_progress("7"),
            completed.map(|n| (n, 1))
        );
        assert_eq!(panel.catalogue.echo_warden_progress("9"), None);
        if completed.is_some() {
            assert!(text.contains(expected));
        } else {
            assert!(
                !text.contains("Echo Warden:"),
                "missing server data is not zero progress"
            );
        }
        link.charm_progression_edit(1, "9".into());
        let text =
            oteryn_client_ui::charm_progression::bestiary_text(&link.charm_progression_panel());
        assert!(
            !text.contains("Echo Warden:"),
            "another creature must not inherit progress"
        );
        link.charm_progression_edit(1, "7".into());
    }
    outbox.logged_out();
    assert!(link.charm_progression_panel().catalogue.detail.is_empty());
    assert_eq!(
        link.charm_progression_panel()
            .catalogue
            .echo_warden_progress("7"),
        None
    );
    Ok(())
}

#[test]
fn creature_details_follow_confirmed_discovery_stages() -> Result<(), Box<dyn std::error::Error>> {
    use oteryn_client_runtime::charm_progression as w;
    for stage in 0..=3 {
        let (link, mut receiver, outbox) = play_channel();
        {
            let mut m = crate::play::mailbox::lock(&link.mailbox);
            let p = &mut m.properties.charm_progression;
            p.selected = true;
            p.fields[1] = "7".into();
            p.reply = Some(w::CharmProgressionReply {
                totals: None,
                outcome: w::CharmProgressionOutcome::Query,
                fee_gold: 0,
                bestiary: vec![w::bestiary::BestiaryRaceProgress {
                    race: std::num::NonZeroU32::new(7).ok_or("race")?,
                    kill_count: stage,
                    kill_thresholds: [1, 2, 3],
                }],
                charms: Default::default(),
            });
        }
        link.bestiary_catalogue_request(2);
        let PlayCommand::Feature(command) = receiver.try_recv()? else {
            return Err("details query".into());
        };
        outbox.properties_result(&command, &GatedCommandResult {
            command_id: 1, server_sequence: 1, status: CommandStatus::Accepted,
            payload: wire::encode_page(&wire::Page { next: Some(1), categories: vec!["Forest".into()], cards: vec![wire::Card {
                race: 7, name: "Creature".into(), category: "Forest".into(),
                detail: "Health: 90\r\nExperience: 25\r\nResistance fire: 20/1%\r\nLoot:\r\nTwig: 1-2, 250000 ppm".into(),
                ..Default::default()
            }] }).map_err(|e| format!("{e:?}"))?,
        });
        let panel = link.charm_progression_panel();
        let card = panel
            .catalogue
            .detail_card
            .as_ref()
            .ok_or("confirmed card")?;
        for detail in [&panel.catalogue.detail, &card.detail] {
            assert_eq!(detail.contains("Health: 90"), stage >= 1);
            assert_eq!(detail.contains("Experience: 25"), stage >= 1);
            assert_eq!(detail.contains("Resistance fire: 20/1%"), stage >= 2);
            assert_eq!(detail.contains("Twig:"), stage == 3);
        }
        assert_eq!(panel.catalogue.next_loot.is_some(), stage == 3);
    }
    Ok(())
}

#[test]
fn refused_search_page_keeps_its_cursor_and_retries_once() -> Result<(), Box<dyn std::error::Error>>
{
    let (link, mut receiver, outbox) = play_channel();
    {
        let mut m = crate::play::mailbox::lock(&link.mailbox);
        let p = &mut m.properties.charm_progression;
        p.selected = true;
        p.catalogue
            .search
            .insert(Default::default())
            .next = Some(9);
    }
    for attempt in 1..=2 {
        link.bestiary_catalogue_request(10);
        let PlayCommand::Feature(command) = receiver.try_recv()? else {
            return Err("search page".into());
        };
        outbox.properties_result(
            &command,
            &GatedCommandResult {
                command_id: attempt,
                server_sequence: attempt,
                status: CommandStatus::Rejected,
                payload: vec![],
            },
        );
        let panel = link.charm_progression_panel();
        assert_eq!(
            panel.catalogue.search.as_ref().and_then(|s| s.next),
            Some(9),
            "a refused page must not look like the last one"
        );
    }
    link.bestiary_catalogue_request(10);
    assert!(receiver.try_recv().is_err(), "refused page retried forever");
    Ok(())
}

#[test]
fn invalid_search_page_keeps_its_cursor_and_retries_once() -> Result<(), Box<dyn std::error::Error>>
{
    let (link, mut receiver, outbox) = play_channel();
    {
        let mut m = crate::play::mailbox::lock(&link.mailbox);
        let p = &mut m.properties.charm_progression;
        p.selected = true;
        p.catalogue
            .search
            .insert(Default::default())
            .next = Some(9);
    }
    let out_of_order = wire::encode_page(&wire::Page {
        next: None,
        categories: vec!["Forest".into()],
        cards: vec![wire::Card {
            race: 3,
            name: "Creature".into(),
            category: "Forest".into(),
            ..Default::default()
        }],
    })
    .map_err(|e| format!("{e:?}"))?;
    for (attempt, payload) in [(1, vec![1, 2, 3]), (2, out_of_order)] {
        link.bestiary_catalogue_request(10);
        let PlayCommand::Feature(command) = receiver.try_recv()? else {
            return Err("search page".into());
        };
        outbox.properties_result(
            &command,
            &GatedCommandResult {
                command_id: attempt,
                server_sequence: attempt,
                status: CommandStatus::Accepted,
                payload,
            },
        );
        let panel = link.charm_progression_panel();
        assert_eq!(
            panel.catalogue.search.as_ref().and_then(|s| s.next),
            Some(9),
            "an invalid page must not look like the last one"
        );
    }
    link.bestiary_catalogue_request(10);
    assert!(receiver.try_recv().is_err(), "invalid page retried forever");
    Ok(())
}
