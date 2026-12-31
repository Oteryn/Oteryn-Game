use super::*;
use crate::play::{feature_0010_analyser::input::submit_shared as submit, mailbox::lock};
use oteryn_client_runtime::{
    analyser::party::{self as wire, Member},
    raw_feature::{FeatureCommand, GatedCommandResult},
};
#[test]
fn party_summary_file_io_is_bounded_advisory_and_keeps_live_members_untouched()
-> Result<(), Box<dyn std::error::Error>> {
    let (link, mut incoming, outbox) = play_channel();
    outbox.analyser_initialize(true);
    let rows = vec![
        Member {
            handle: 9,
            name: "Alice".into(),
            available: true,
            loot_value: 1000,
            supply_cost: 100,
            ..Default::default()
        },
        Member {
            handle: 7,
            name: "Bob".into(),
            available: true,
            supply_cost: 300,
            ..Default::default()
        },
    ];
    lock(&link.mailbox).analyser.party_pending = true;
    outbox.analyser_result(
        &FeatureCommand {
            capability: 10,
            kind: wire::COMMAND_TYPE_ANALYSER_PARTY_QUERY,
            payload: wire::encode_request(&[])?,
        },
        &GatedCommandResult {
            command_id: 1,
            server_sequence: 1,
            status: oteryn_session::CommandStatus::Accepted,
            payload: wire::encode_reply(&rows)?,
        },
    );
    let fixture = tempfile::tempdir()?;
    let path = fixture.path().join("oteryn-party.tsv");
    link.analyser_export_party(&path)?;
    let original = std::fs::read_to_string(&path)?;
    let tools = oteryn_client_ui::analyser::Tool::ALL.len();
    {
        submit(
            &link.mailbox,
            &link.commands,
            tools + 18,
            vec![
                String::new(),
                String::new(),
                String::new(),
                path.to_string_lossy().into_owned(),
            ],
        );
    }
    assert!(link.analyser_text().contains("Alice pays Bob: 600 gold"));
    assert_eq!(link.analyser_panel().party, rows);
    assert!(
        incoming.try_recv().is_err(),
        "import never sends a gameplay command"
    );
    let prior = link.analyser_panel().party_import.ok_or("import")?;
    std::fs::write(
        &path,
        vec![b'x'; oteryn_client_ui::analyser::party_import::MAX_BYTES + 2],
    )?;
    assert!(link.analyser_import_party(&path).is_err());
    assert_eq!(link.analyser_panel().party_import.as_ref(), Some(&prior));
    std::fs::write(&path, &original)?;
    {
        submit(
            &link.mailbox,
            &link.commands,
            tools + 19,
            vec![
                String::new(),
                String::new(),
                String::new(),
                path.to_string_lossy().into_owned(),
            ],
        );
    }
    assert_eq!(std::fs::read_to_string(&path)?, original);
    link.analyser_party_refresh();
    assert_eq!(link.analyser_panel().party_import.as_ref(), Some(&prior));
    assert!(incoming.try_recv().is_err());
    outbox.party_initialize(true, false);
    for accepted in [false, true] {
        link.analyser_party_refresh();
        let crate::combat_input::PlayCommand::Feature(command) = incoming.try_recv()? else {
            return Err("party query".into());
        };
        assert_eq!(command.kind, wire::COMMAND_TYPE_ANALYSER_PARTY_QUERY);
        assert_eq!(link.analyser_panel().party_import.as_ref(), Some(&prior));
        outbox.analyser_result(
            &command,
            &GatedCommandResult {
                command_id: 2,
                server_sequence: 2,
                status: if accepted {
                    oteryn_session::CommandStatus::Accepted
                } else {
                    oteryn_session::CommandStatus::Rejected
                },
                payload: wire::encode_reply(&rows)?,
            },
        );
        assert_eq!(link.analyser_panel().party_import.is_none(), accepted);
    }
    // An import made while a read is on its way outlives that older answer.
    for imported in [true, false] {
        link.analyser_party_refresh();
        let crate::combat_input::PlayCommand::Feature(command) = incoming.try_recv()? else {
            return Err("party query".into());
        };
        if imported {
            link.analyser_import_party(&path)?;
        }
        outbox.analyser_result(
            &command,
            &GatedCommandResult {
                command_id: 3,
                server_sequence: 3,
                status: oteryn_session::CommandStatus::Accepted,
                payload: wire::encode_reply(&rows)?,
            },
        );
        assert_eq!(link.analyser_panel().party_import.is_some(), imported);
    }
    link.analyser_import_party(&path)?;
    outbox.logged_out();
    assert!(link.analyser_panel().party_import.is_none());
    assert!(link.analyser_import_party(&path).is_err());
    std::fs::remove_file(path)?;
    Ok(())
}

#[test]
fn party_split_edits_recalculate_and_roundtrip_through_native_actions()
-> Result<(), Box<dyn std::error::Error>> {
    let (link, mut incoming, outbox) = play_channel();
    outbox.analyser_initialize(true);
    let fixture = tempfile::tempdir()?;
    let path = fixture.path().join("oteryn-split.tsv");
    std::fs::write(
        &path,
        "OTERYN-PARTY-SUMMARY\t1\nName\tLoot\tSupplies\nAlice\t1000\t100\nBob\t0\t300\nCara\t0\t0\n",
    )?;
    link.analyser_import_party(&path)?;
    let tools = oteryn_client_ui::analyser::Tool::ALL.len();
    let edit = |action, name: &str, cost: &str| {
        submit(
            &link.mailbox,
            &link.commands,
            tools + action,
            vec![
                String::new(),
                name.into(),
                cost.into(),
                path.to_string_lossy().into_owned(),
            ],
        );
    };
    edit(20, "Bob", "200");
    edit(21, "Cara", "");
    assert!(link.analyser_text().contains("Alice pays Bob: 700 gold"));
    assert!(
        link.analyser_text()
            .contains("Cara | extra cost 0 | excluded")
    );
    let prior = link.analyser_panel().party_import.ok_or("import")?;
    for (name, cost) in [
        ("Bob", "-1"),
        ("Bob", "1.5"),
        ("Bob", "18446744073709551616"),
        ("Nobody", "100"),
    ] {
        edit(20, name, cost);
        assert_eq!(link.analyser_panel().party_import.as_ref(), Some(&prior));
    }
    edit(19, "", "");
    link.analyser_import_party(&path)?;
    assert!(link.analyser_text().contains("Alice pays Bob: 700 gold"));
    assert!(
        link.analyser_text()
            .contains("Cara | extra cost 0 | excluded")
    );
    edit(22, "Cara", "");
    assert!(
        !link
            .analyser_text()
            .contains("Cara | extra cost 0 | excluded")
    );
    edit(20, "Bob", "0");
    assert!(link.analyser_text().contains("Alice pays Bob: 500 gold"));
    assert!(
        incoming.try_recv().is_err(),
        "advisory edits never move currency"
    );
    std::fs::remove_file(path)?;
    Ok(())
}

#[test]
fn live_party_split_edits_survive_refresh_reset_and_export_without_changing_facts()
-> Result<(), Box<dyn std::error::Error>> {
    let (link, mut incoming, outbox) = play_channel();
    outbox.analyser_initialize(true);
    lock(&link.mailbox).party.selected = true;
    let mut rows = vec![
        Member {
            handle: 9,
            name: "Alice".into(),
            available: true,
            loot_value: 1000,
            supply_cost: 100,
            ..Default::default()
        },
        Member {
            handle: 7,
            name: "Bob".into(),
            available: true,
            supply_cost: 300,
            ..Default::default()
        },
        Member {
            handle: 5,
            name: "Cara".into(),
            available: true,
            loot_value: 600,
            ..Default::default()
        },
    ];
    let tools = oteryn_client_ui::analyser::Tool::ALL.len();
    let edit = |action, name: &str, cost: &str| {
        submit(
            &link.mailbox,
            &link.commands,
            tools + action,
            vec![String::new(), name.into(), cost.into()],
        )
    };
    for round in 0..2 {
        link.analyser_party_refresh();
        let crate::combat_input::PlayCommand::Feature(command) = incoming.try_recv()? else {
            return Err("party query".into());
        };
        outbox.analyser_result(
            &command,
            &GatedCommandResult {
                command_id: round + 1,
                server_sequence: round + 1,
                status: oteryn_session::CommandStatus::Accepted,
                payload: wire::encode_reply(&rows)?,
            },
        );
        if round == 0 {
            edit(20, "bob", "200");
            edit(21, "Cara", "");
        }
        assert!(link.analyser_text().contains("Alice pays Bob: 700 gold"));
        assert_eq!(link.analyser_panel().party, rows);
        assert!(incoming.try_recv().is_err());
        // Local analyser reset keeps independent server party counters and their settings.
        submit(&link.mailbox, &link.commands, tools, vec![]);
        assert!(link.analyser_text().contains("Alice pays Bob: 700 gold"));
        rows[0].handle = 19;
    }
    let fixture = tempfile::tempdir()?;
    let path = fixture.path().join("oteryn-live-split.tsv");
    link.analyser_export_party(&path)?;
    link.analyser_import_party(&path)?;
    assert!(link.analyser_text().contains("Alice pays Bob: 700 gold"));
    edit(21, "Alice", "");
    edit(21, "Bob", "");
    assert!(link.analyser_text().contains("Split unavailable"));
    edit(22, "Bob", "");
    assert!(link.analyser_text().contains("Already balanced"));
    edit(20, "Bob", "18446744073709551615");
    assert!(
        link.analyser_text()
            .contains("extra cost 18446744073709551615")
    );
    std::fs::remove_file(path)?;
    Ok(())
}

/// Shop and market quotes never touch the shared hunt; only a new hunt or member set drops edits.
#[test]
fn party_split_edits_survive_live_prices_until_the_hunt_or_members_change()
-> Result<(), Box<dyn std::error::Error>> {
    use oteryn_client_runtime::analyser::party::{HuntInterval, ValuationSource};
    use oteryn_client_ui::analyser::PriceSource;
    use oteryn_session::{AppliedDelta, SessionEvent, npc_service};
    let member = |handle, name: &str, loot_value, supply_cost| Member {
        handle,
        name: name.into(),
        available: true,
        loot_value,
        supply_cost,
        ..Default::default()
    };
    let rows = vec![
        member(9, "Alice", 1000, 100),
        member(7, "Bob", 0, 300),
        member(5, "Cara", 600, 0),
    ];
    // Last case: the third member leaves, the interval keeps its number.
    for (number, last, kept) in [(4, 3, true), (5, 3, false), (4, 2, false)] {
        let (link, mut incoming, outbox) = play_channel();
        outbox.analyser_initialize(true);
        {
            let mut mailbox = lock(&link.mailbox);
            mailbox.party.selected = true;
            let analyser = &mut mailbox.analyser;
            analyser.capabilities.party_interval = true;
            for (item, source) in [(42, PriceSource::Merchant), (43, PriceSource::Market)] {
                analyser.loot_sources.insert(item, source);
                std::sync::Arc::make_mut(&mut analyser.loot_prices).insert(item, 1);
            }
        }
        let mut sequence = 0;
        let mut refresh = |number, members: &[Member]| -> Result<(), Box<dyn std::error::Error>> {
            link.analyser_party_refresh();
            let crate::combat_input::PlayCommand::Feature(command) = incoming.try_recv()? else {
                return Err("party query".into());
            };
            assert_eq!(command.kind, wire::COMMAND_TYPE_ANALYSER_PARTY_INTERVAL);
            sequence += 1;
            outbox.analyser_result(
                &command,
                &GatedCommandResult {
                    command_id: sequence,
                    server_sequence: sequence,
                    status: oteryn_session::CommandStatus::Accepted,
                    payload: HuntInterval {
                        number,
                        elapsed_seconds: 60,
                        source: ValuationSource::Market,
                        members: members.to_vec(),
                    }
                    .encode()?,
                },
            );
            Ok(())
        };
        refresh(4, &rows)?;
        let tools = oteryn_client_ui::analyser::Tool::ALL.len();
        for (action, name, cost) in [(20, "Bob", "200"), (21, "Cara", "")] {
            submit(
                &link.mailbox,
                &link.commands,
                tools + action,
                vec![String::new(), name.into(), cost.into()],
            );
        }
        assert!(link.analyser_text().contains("Alice pays Bob: 700 gold"));

        outbox.push(vec![SessionEvent::NpcTradeWindow(AppliedDelta {
            server_sequence: 1,
            base_revision: 0,
            new_revision: 1,
            value: npc_service::NpcTradeWindow {
                details: Vec::new(),
                open: Some((
                    oteryn_session::EntityRef {
                        identity: [9; 16],
                        generation: 2,
                    },
                    7,
                )),
                offers: vec![npc_service::NpcOffer {
                    item_definition_ref: 42,
                    side: oteryn_client_ui::npc_shop::NpcTradeSide::Sell,
                    count: 1,
                    unit_price: 12,
                }],
            },
        })]);
        {
            let mut mailbox = lock(&link.mailbox);
            mailbox.market.details.statistics = Some(oteryn_client_ui::market::details::Statistics {
                definition: 43,
                average: Some(77),
                ..Default::default()
            });
            mailbox.publish_market_statistics();
        }
        let panel = link.analyser_panel();
        assert_eq!(panel.loot_prices.get(&42), Some(&12), "merchant quote");
        assert_eq!(panel.loot_prices.get(&43), Some(&77), "market average");

        if last == 2 {
            // A party roster change empties the shown measurements before the next refresh.
            lock(&link.mailbox).analyser.party.clear();
        }
        refresh(number, rows.get(..last).ok_or("rows")?)?;
        let text = link.analyser_text();
        let panel = link.analyser_panel();
        assert_eq!(
            panel
                .party_adjustments
                .iter()
                .map(|(name, edit)| (name.as_str(), edit.extra_cost, edit.excluded))
                .collect::<Vec<_>>(),
            if kept {
                vec![("Bob", 200, false), ("Cara", 0, true)]
            } else {
                vec![]
            },
            "hunt {number}, {last} members"
        );
        assert_eq!(text.contains("Alice pays Bob: 700 gold"), kept, "{text}");
    }
    Ok(())
}

#[cfg(unix)]
#[test]
fn party_import_releases_mailbox_during_io_and_revalidates_session()
-> Result<(), Box<dyn std::error::Error>> {
    stalled_import(false)
}

#[cfg(unix)]
#[test]
fn native_party_import_releases_mailbox_during_io_and_revalidates_session()
-> Result<(), Box<dyn std::error::Error>> {
    stalled_import(true)
}

#[cfg(unix)]
fn stalled_import(native: bool) -> Result<(), Box<dyn std::error::Error>> {
    use std::io::Write;
    use std::sync::mpsc;
    let fixture = tempfile::tempdir()?;
    let path = fixture.path().join("party.fifo");
    assert!(
        std::process::Command::new("mkfifo")
            .arg(&path)
            .status()?
            .success()
    );
    let (link, _commands, outbox) = play_channel();
    outbox.analyser_initialize(true);
    let (opened_tx, opened_rx) = mpsc::channel();
    let (release_tx, release_rx) = mpsc::channel();
    let writer_path = path.clone();
    let writer = std::thread::spawn(move || -> std::io::Result<()> {
        let mut file = std::fs::OpenOptions::new().write(true).open(writer_path)?;
        opened_tx.send(()).map_err(std::io::Error::other)?;
        release_rx.recv().map_err(std::io::Error::other)?;
        file.write_all(
            b"OTERYN-PARTY-SUMMARY\t1\nName\tLoot\tSupplies\nAlice\t1000\t100\nBob\t0\t300\n",
        )
    });
    let shared = outbox.0.clone();
    let importer_path = path.clone();
    let importer = std::thread::spawn(move || {
        if native {
            crate::play::feature_0010_analyser::input::submit_shared(
                &link.mailbox,
                &link.commands,
                oteryn_client_ui::analyser::Tool::ALL.len() + 18,
                vec![
                    String::new(),
                    String::new(),
                    String::new(),
                    importer_path.to_string_lossy().into_owned(),
                ],
            );
            None
        } else {
            Some(link.analyser_import_party(&importer_path))
        }
    });
    opened_rx.recv_timeout(std::time::Duration::from_secs(5))?;
    let unlocked = shared.try_lock().is_ok();
    if unlocked {
        outbox.logged_out();
    }
    release_tx.send(())?;
    writer.join().map_err(|_| "writer panicked")??;
    let result = importer.join().map_err(|_| "importer panicked")?;
    std::fs::remove_file(path)?;
    assert!(unlocked, "file I/O must not hold the session mailbox");
    if let Some(result) = result {
        assert!(
            result.is_err(),
            "an ended session cannot accept the completed import"
        );
    }
    assert!(lock(&shared).analyser.party_import.is_none());
    Ok(())
}
