use crate::play::{feature_0049_house::input::submit, play_channel};
use oteryn_client_runtime::raw_feature::{CommandStatus, GatedCommandResult};

#[test]
fn house_production_queue_and_result_cleanup() -> Result<(), Box<dyn std::error::Error>> {
    let (link, mut receiver, outbox) = play_channel();
    link.house_world("01010101-0101-7101-8101-010101010101");
    {
        let mut mailbox = crate::play::mailbox::lock(&link.mailbox);
        mailbox.properties.house.initialize(true);
        assert_eq!(
            mailbox.properties.house.fields[0],
            "01010101-0101-7101-8101-010101010101"
        );
        let fields = &mut mailbox.properties.house.fields;
        fields[0] = "01010101-0101-7101-8101-010101010101".into();
        fields[1] = "oteryn:content.area.city.thais".into();
        submit(&mut mailbox, &link.commands, 0);
    }
    let Some(command) = outbox.fixture_feature_command(receiver.try_recv()?) else {
        return Err("house did not enqueue its protocol command".into());
    };
    assert_eq!((command.capability, command.kind), (49, 57));
    assert!(link.house_panel().model.pending.is_some());
    link.house_request(0);
    assert!(receiver.try_recv().is_err());
    outbox.properties_result(
        &command,
        &GatedCommandResult {
            command_id: 1,
            server_sequence: 1,
            status: CommandStatus::Accepted,
            payload: vec![8, 1],
        },
    );
    assert!(link.house_panel().model.pending.is_none());
    assert_eq!(link.house_panel().model.feedback, "House updated");
    link.house_request(0);
    assert!(receiver.try_recv().is_ok());
    crate::play::mailbox::lock(&link.mailbox).properties.end();
    assert!(!link.house_panel().model.selected);
    assert!(link.house_panel().fields.iter().all(String::is_empty));
    link.house_request(0);
    assert!(receiver.try_recv().is_err());
    Ok(())
}

#[test]
fn house_changes_require_confirmation_and_current_catalogue()
-> Result<(), Box<dyn std::error::Error>> {
    use crate::play::feature_0049_house::{input::prepare, state::Panel};
    use oteryn_client_runtime::house::Row;
    let mut panel = Panel::default();
    panel.model.selected = true;
    panel.fields[0] = "01010101-0101-7101-8101-010101010101".into();
    panel.fields[1] = "oteryn:content.area.city.thais".into();
    prepare(&mut panel, 0)?;
    panel.model.pending = None;
    panel.model.page.rows.push(Row {
        house: "oteryn:house.test".into(),
        ..Default::default()
    });
    panel.fields[2] = "1".into();
    panel.fields[3] = "100".into();
    assert!(prepare(&mut panel, 2).is_err());
    panel.fields[6] = "CONFIRM".into();
    assert_eq!(prepare(&mut panel, 2)?.kind, 56);
    assert!(panel.fields[6].is_empty());
    panel.model.pending = None;
    panel.fields[1] = "oteryn:content.area.city.carlin".into();
    panel.fields[6] = "CONFIRM".into();
    assert!(prepare(&mut panel, 2).is_err());
    assert!(panel.model.page.rows.is_empty());
    Ok(())
}

#[test]
fn door_editor_uses_catalogue_revision_without_manual_revision()
-> Result<(), Box<dyn std::error::Error>> {
    use crate::play::feature_0049_house::{input::prepare, state::Panel};
    use oteryn_client_runtime::house::{Action, Row};
    let mut panel = Panel::default();
    panel.model.selected = true;
    panel.fields[0] = "01010101-0101-7101-8101-010101010101".into();
    panel.fields[1] = "oteryn:content.area.city.thais".into();
    prepare(&mut panel, 0)?;
    panel.model.pending = None;
    panel.model.page.rows.push(Row {
        house: "oteryn:house.test".into(),
        acl_revision: 37,
        ..Row::default()
    });
    panel.fields[2] = "1".into();
    panel.fields[5] = "100 200 7".into();
    panel.fields[6] = "CONFIRM".into();
    let command = prepare(&mut panel, 5)?;
    assert_eq!(
        command,
        oteryn_client_runtime::house::mutation(
            panel.model.world,
            "oteryn:house.test",
            37,
            &Action::Door {
                x: 100,
                y: 200,
                floor: 7,
                revision: 37,
                members: vec![]
            }
        )?
    );
    Ok(())
}

#[test]
fn house_acl_editor_loads_each_server_list_and_saves_its_revision()
-> Result<(), Box<dyn std::error::Error>> {
    use oteryn_client_runtime::house::Row;
    use oteryn_session::property_services::house as wire;
    let (link, mut receiver, outbox) = play_channel();
    let world_text = "01010101-0101-7101-8101-010101010101";
    let world = crate::play::feature_0115_mail::protocol::uuid(world_text)?;
    let member_text = "02020202-0202-7202-8202-020202020202";
    let member = crate::play::feature_0115_mail::protocol::uuid(member_text)?;
    let house = "oteryn:content.house.test";
    {
        let mut m = crate::play::mailbox::lock(&link.mailbox);
        let p = &mut m.properties.house;
        p.initialize(true);
        p.fields[0] = world_text.into();
        p.fields[1] = "oteryn:content.area.city.thais".into();
        p.fields[2] = "1".into();
        p.fields[5] = "6 0 7".into();
        p.model.world = world;
        p.model.town = p.fields[1].clone();
        p.model.page.rows.push(Row {
            house: house.into(),
            acl_revision: 1,
            ..Row::default()
        });
    }
    for (read_button, save_button, selector) in [
        (11, 3, wire::HouseAclSelector::Guest),
        (12, 4, wire::HouseAclSelector::Subowner),
        (
            13,
            5,
            wire::HouseAclSelector::Door {
                x: 6,
                y: 0,
                floor: 7,
            },
        ),
    ] {
        link.house_request(read_button);
        let Some(read) = outbox.fixture_feature_command(receiver.try_recv()?) else {
            return Err("read missing".into());
        };
        let query = wire::decode_house_query(&read.payload).map_err(|e| format!("{e:?}"))?;
        assert_eq!(
            query.acl,
            Some(wire::HouseAclRead {
                house: house.into(),
                selector
            })
        );
        let revision = 100 + read_button as u64;
        outbox.properties_result(
            &read,
            &GatedCommandResult {
                command_id: 1,
                server_sequence: 1,
                status: CommandStatus::Accepted,
                payload: wire::encode_house_acl_snapshot(&wire::HouseAclSnapshot {
                    member_names: vec!["Sir Aldric".into()],
                    revision,
                    members: vec![member],
                    guild_selectors: None,
                })
                .map_err(|e| format!("{e:?}"))?,
            },
        );
        assert!(query.details);
        assert_eq!(link.house_panel().fields[4], "Sir Aldric");
        link.house_edit(4, "Sir Aldric\r\nLady Of Thais".into());
        assert_eq!(link.house_panel().model.page.rows[0].acl_revision, revision);
        link.house_edit(6, "CONFIRM".into());
        link.house_request(save_button);
        let Some(save) = outbox.fixture_feature_command(receiver.try_recv()?) else {
            return Err("save missing".into());
        };
        let intent = wire::decode_house_intent(&save.payload).map_err(|e| format!("{e:?}"))?;
        match intent.action {
            wire::HouseAction::Acl {
                revision: actual,
                members,
                names,
                ..
            }
            | wire::HouseAction::Door {
                ordered: false,
                revision: actual,
                members,
                names,
                ..
            } => {
                assert_eq!(actual, revision);
                assert_eq!(members, vec![member]);
                assert_eq!(names, vec!["Lady Of Thais"]);
            }
            _ => return Err("wrong ACL action".into()),
        }
        outbox.properties_result(
            &save,
            &GatedCommandResult {
                command_id: 2,
                server_sequence: 2,
                status: CommandStatus::Accepted,
                payload: wire::encode_house_result(wire::HouseDisposition::Ok, revision + 1),
            },
        );
        assert_eq!(
            link.house_panel().model.page.rows[0].acl_revision,
            revision + 1
        );
    }
    Ok(())
}

#[test]
fn house_acl_handoff_cancels_pending_read_and_ignores_late_snapshot()
-> Result<(), Box<dyn std::error::Error>> {
    use oteryn_client_runtime::house::Row;
    use oteryn_session::property_services::house as wire;
    let (link, mut receiver, outbox) = play_channel();
    let world_text = "01010101-0101-7101-8101-010101010101";
    let world = crate::play::feature_0115_mail::protocol::uuid(world_text)?;
    {
        let mut m = crate::play::mailbox::lock(&link.mailbox);
        let p = &mut m.properties.house;
        p.initialize(true);
        p.fields[0] = world_text.into();
        p.fields[1] = "oteryn:content.area.city.thais".into();
        p.fields[2] = "1".into();
        p.fields[6] = "CONFIRM".into();
        p.model.world = world;
        p.model.town = p.fields[1].clone();
        p.model.page.rows.push(Row {
            house: "oteryn:content.house.test".into(),
            ..Row::default()
        });
    }
    link.house_request(11);
    let Some(read) = outbox.fixture_feature_command(receiver.try_recv()?) else {
        return Err("read missing".into());
    };
    {
        let mut mailbox = crate::play::mailbox::lock(&link.mailbox);
        mailbox.commit_exchange_handoff(None);
        mailbox.cancel_activity_requests();
    }
    assert!(link.house_panel().model.pending.is_none());
    assert!(!link.house_panel().model.pending_acl_read);
    assert!(link.house_panel().fields[6].is_empty());
    outbox.properties_result(
        &read,
        &GatedCommandResult {
            command_id: 1,
            server_sequence: 1,
            status: CommandStatus::Accepted,
            payload: wire::encode_house_acl_snapshot(&wire::HouseAclSnapshot {
                member_names: Vec::new(),
                revision: 77,
                members: vec![world],
                guild_selectors: None,
            })
            .map_err(|e| format!("{e:?}"))?,
        },
    );
    assert!(link.house_panel().model.acl_snapshot.is_none());
    assert!(link.house_panel().fields[4].is_empty());
    Ok(())
}

#[test]
// DEFECT L12-229: expected The stale revision receives a visible conflict/refusal after reconnect, followed by a readback containing the new owner ACL; this test pins the observed behaviour and must be inverted when the defect is fixed.
fn stale_acl_edit_after_owner_handoff_is_refused_and_new_owner_acl_is_read_back_observed_defect_l12_229()
-> Result<(), Box<dyn std::error::Error>> {
    // audit row L12-229
    use oteryn_client_runtime::house::Row;
    use oteryn_session::property_services::house as wire;
    let (link, mut receiver, outbox) = play_channel();
    let world_text = "01010101-0101-7101-8101-010101010101";
    let old_member =
        crate::play::feature_0115_mail::protocol::uuid("02020202-0202-7202-8202-020202020202")?;
    let new_owner =
        crate::play::feature_0115_mail::protocol::uuid("03030303-0303-7303-8303-030303030303")?;
    {
        let mut mailbox = crate::play::mailbox::lock(&link.mailbox);
        let panel = &mut mailbox.properties.house;
        panel.initialize(true);
        panel.fields[0] = world_text.into();
        panel.fields[1] = "oteryn:content.area.city.thais".into();
        panel.fields[2] = "1".into();
        panel.fields[4] = "02020202020272028202020202020202".into();
        panel.fields[6] = "CONFIRM".into();
        panel.model.world = crate::play::feature_0115_mail::protocol::uuid(world_text)?;
        panel.model.town = panel.fields[1].clone();
        panel.model.page.rows.push(Row {
            house: "oteryn:content.house.handoff".into(),
            acl_revision: 7,
            owned: true,
            ..Row::default()
        });
    }
    link.house_request(3);
    let Some(stale_edit) = outbox.fixture_feature_command(receiver.try_recv()?) else {
        return Err("stale ACL edit missing".into());
    };
    assert!(
        matches!(wire::decode_house_intent(&stale_edit.payload).map_err(|e| format!("{e:?}"))?.action,
        wire::HouseAction::Acl { revision: 7, members, .. } if members == vec![old_member])
    );
    crate::play::mailbox::lock(&link.mailbox).cancel_activity_requests();
    outbox.properties_result(
        &stale_edit,
        &GatedCommandResult {
            command_id: 1,
            server_sequence: 8,
            status: CommandStatus::Accepted,
            payload: wire::encode_house_result(wire::HouseDisposition::Conflict, 8),
        },
    );
    assert!(link.house_panel().model.pending.is_none());
    // Reconnect readback is an encoded ACL snapshot owned by the new activity generation.
    {
        let mut mailbox = crate::play::mailbox::lock(&link.mailbox);
        let panel = &mut mailbox.properties.house;
        panel.initialize(true);
        panel.fields[0] = world_text.into();
        panel.fields[1] = "oteryn:content.area.city.thais".into();
        panel.fields[2] = "1".into();
        panel.model.world = crate::play::feature_0115_mail::protocol::uuid(world_text)?;
        panel.model.town = panel.fields[1].clone();
        panel.model.page.rows.push(Row {
            house: "oteryn:content.house.handoff".into(),
            acl_revision: 8,
            owned: true,
            ..Row::default()
        });
    }
    link.house_request(11);
    let Some(readback) = outbox.fixture_feature_command(receiver.try_recv()?) else {
        return Err("ACL readback missing".into());
    };
    outbox.properties_result(
        &readback,
        &GatedCommandResult {
            command_id: 2,
            server_sequence: 9,
            status: CommandStatus::Accepted,
            payload: wire::encode_house_acl_snapshot(&wire::HouseAclSnapshot {
                member_names: Vec::new(),
                revision: 8,
                members: vec![new_owner],
                guild_selectors: None,
            })
            .map_err(|e| format!("{e:?}"))?,
        },
    );
    let panel = link.house_panel();
    assert_eq!(
        panel.model.acl_snapshot.as_ref().map(|s| s.revision),
        Some(8)
    );
    assert_eq!(
        panel
            .model
            .acl_snapshot
            .as_ref()
            .map(|s| s.members.as_slice()),
        Some([new_owner].as_slice())
    );
    assert_eq!(panel.model.page.rows[0].acl_revision, 8);
    Ok(())
}

#[test]
fn house_catalogue_details_reach_production_panel() -> Result<(), Box<dyn std::error::Error>> {
    let (link, mut receiver, outbox) = play_channel();
    {
        let mut mailbox = crate::play::mailbox::lock(&link.mailbox);
        mailbox.properties.house.initialize(true);
    }
    link.house_edit(0, "01010101-0101-7101-8101-010101010101".into());
    link.house_edit(1, "oteryn:content.area.city.thais".into());
    link.house_request(0);
    let Some(command) = outbox.fixture_feature_command(receiver.try_recv()?) else {
        return Err("missing house query".into());
    };
    assert!(
        command.payload.ends_with(&[32, 1]),
        "request map details explicitly"
    );
    let mut row = vec![10, 1, b'h', 16, 3, 24, 50, 32, 1, 40, 0, 56, 100, 80, 1];
    row.extend([64, 200, 1, 72, 150, 1]);
    // Detail metadata: name, area, beds and entrance x/y/floor from the server.
    row.extend([
        98, 4, b'H', b'o', b'm', b'e', 104, 25, 112, 2, 120, 100, 128, 1, 110, 136, 1, 14,
    ]);
    let mut payload = vec![8, 1, 26, u8::try_from(row.len())?];
    payload.extend(row);
    outbox.properties_result(
        &command,
        &GatedCommandResult {
            command_id: 1,
            server_sequence: 1,
            status: CommandStatus::Accepted,
            payload,
        },
    );
    let panel = link.house_panel();
    assert!(panel.model.feedback.contains("updated"));
    let text = oteryn_client_ui::house::panel_text(&panel.model);
    assert!(text.contains("Auction ends (Unix ms): 200; your maximum bid: 150"));
    assert!(text.contains("Home"));
    assert!(text.contains("25 m²"));
    assert!(text.contains("100,110,7"));
    let map = oteryn_client_ui::house::map_houses(&panel.model);
    assert_eq!(map.len(), 1);
    assert_eq!(map[0].position, (100, 110, 7));
    assert!(map[0].selected);
    assert_eq!(map[0].label, "1: Home");
    Ok(())
}

#[test]
fn house_acl_editor_loads_guild_selectors_and_saves_its_revision()
-> Result<(), Box<dyn std::error::Error>> {
    use oteryn_client_runtime::house::Row;
    use oteryn_session::property_services::house as wire;

    let (link, mut receiver, outbox) = play_channel();
    let world_text = "01010101-0101-7101-8101-010101010101";
    let world = crate::play::feature_0115_mail::protocol::uuid(world_text)?;
    {
        let mut mailbox = crate::play::mailbox::lock(&link.mailbox);
        let panel = &mut mailbox.properties.house;
        panel.initialize(true);
        panel.model.guild_acl_selected = true;
        panel.model.guild_acl_snapshot_selected = true;
        panel.fields[0] = world_text.into();
        panel.fields[1] = "oteryn:content.area.city.thais".into();
        panel.fields[2] = "1".into();
        panel.fields[5] = "6 0 7".into();
        panel.fields[7] = "@Other Guild".into();
        panel.model.world = world;
        panel.model.town = panel.fields[1].clone();
        panel.model.page.rows.push(Row {
            house: "oteryn:content.house.test".into(),
            acl_revision: 1,
            ..Row::default()
        });
    }
    link.house_request(13);
    let Some(read) = outbox.fixture_feature_command(receiver.try_recv()?) else {
        return Err("read missing".into());
    };
    let selector = b"Officer@Explorers";
    let len = u8::try_from(selector.len())?;
    let mut payload = wire::encode_house_result(wire::HouseDisposition::Ok, 8);
    payload.extend([42, len + 4, 18, len + 2, 10, len]);
    payload.extend(selector);
    outbox.properties_result(
        &read,
        &GatedCommandResult {
            command_id: 1,
            server_sequence: 1,
            status: CommandStatus::Accepted,
            payload,
        },
    );
    assert_eq!(link.house_panel().fields[7], "Officer@Explorers");
    link.house_edit(6, "CONFIRM".into());
    link.house_request(19);
    let Some(save) = outbox.fixture_feature_command(receiver.try_recv()?) else {
        return Err("save missing".into());
    };
    let intent = wire::decode_house_intent_selected(&save.payload, true)
        .map_err(|error| format!("{error:?}"))?;
    assert_eq!(
        intent.action,
        wire::HouseAction::Door {
            ordered: false,
            x: 6,
            y: 0,
            floor: 7,
            revision: 8,
            members: Vec::new(),
            names: Vec::new(),
            guild_selectors: Some(vec!["Officer@Explorers".into()]),
        }
    );
    Ok(())
}

#[test]
fn door_editor_saves_guild_and_rank_selectors() -> Result<(), Box<dyn std::error::Error>> {
    use crate::play::feature_0049_house::{input::prepare, state::Panel};
    use oteryn_client_runtime::house::Row;
    use oteryn_session::property_services::house as wire;

    let mut panel = Panel::default();
    panel.model.selected = true;
    panel.fields[0] = "01010101-0101-7101-8101-010101010101".into();
    panel.fields[1] = "oteryn:content.area.city.thais".into();
    prepare(&mut panel, 0)?;
    panel.model.pending = None;
    panel.model.page.rows.push(Row {
        house: "oteryn:house.test".into(),
        acl_revision: 37,
        ..Row::default()
    });
    panel.fields[2] = "1".into();
    panel.fields[4] = "02020202-0202-7202-8202-020202020202".into();
    panel.fields[5] = "100 200 7".into();
    panel.fields[6] = "CONFIRM".into();
    panel.fields[7] = "@Explorers\nOfficer@Rangers".into();
    assert!(prepare(&mut panel, 19).is_err());
    panel.model.guild_acl_selected = true;
    let command = prepare(&mut panel, 19)?;
    assert_eq!((command.capability, command.kind), (49, 56));
    let intent = wire::decode_house_intent_selected(&command.payload, true)
        .map_err(|error| format!("{error:?}"))?;
    let wire::HouseAction::Door {
        ordered: false,
        x,
        y,
        floor,
        revision,
        members,
        names: _,
        guild_selectors,
    } = intent.action
    else {
        return Err("expected a door access update".into());
    };
    assert_eq!((x, y, floor, revision), (100, 200, 7, 37));
    assert_eq!(members.len(), 1);
    assert_eq!(
        guild_selectors,
        Some(vec!["@Explorers".into(), "Officer@Rangers".into()])
    );
    Ok(())
}

#[path = "ownership.rs"]
mod ownership;
