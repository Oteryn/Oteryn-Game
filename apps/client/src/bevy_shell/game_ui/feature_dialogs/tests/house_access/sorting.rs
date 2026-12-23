use super::*;

fn sorting_app(link: crate::play::PlayLink) -> Result<App, Box<dyn std::error::Error>> {
    use bevy::input::keyboard::{Key as LogicalKey, KeyboardInput};
    link.use_shared_frontend();
    link.bevy_house_auction_fixture();
    let mut owner = HostOwner::new(None)?;
    let mut view = crate::play::PlayView::new(oteryn_renderer::TileCoord::new(100, 100), 7, &[])?;
    view.use_shared_frontend();
    owner.play = Some(crate::bevy_shell::owner::ActivePlay { view, link });
    let mut app = App::new();
    app.add_plugins((MinimalPlugins, bevy::asset::AssetPlugin::default()))
        .init_asset::<Image>()
        .init_asset::<Font>()
        .init_resource::<InputFocus>()
        .init_resource::<ButtonInput<KeyCode>>()
        .add_message::<KeyboardInput>()
        .insert_non_send(owner)
        .add_systems(Startup, crate::bevy_shell::ui::setup);
    super::super::super::super::modal::install(&mut app);
    super::super::super::houses::install(&mut app);
    app.update();
    {
        let mut keys = app.world_mut().resource_mut::<ButtonInput<KeyCode>>();
        keys.press(KeyCode::ControlLeft);
        keys.press(KeyCode::ShiftLeft);
    }
    app.world_mut().write_message(KeyboardInput {
        key_code: KeyCode::KeyH,
        logical_key: LogicalKey::Character("H".into()),
        state: bevy::input::ButtonState::Pressed,
        text: None,
        repeat: false,
        window: Entity::PLACEHOLDER,
    });
    app.update();
    Ok(app)
}
fn sorting_click(app: &mut App, caption: &str) -> TestResult {
    let entity = app
        .world_mut()
        .query::<(&Text, &ChildOf)>()
        .iter(app.world())
        .find_map(|(text, parent)| (text.0 == caption).then_some(parent.parent()))
        .ok_or_else(|| format!("missing {caption}"))?;
    app.world_mut().trigger(Activate { entity });
    app.update();
    app.update();
    Ok(())
}
fn sorting_edit(app: &mut App, values: &[(usize, &str)]) {
    for (field, mut text) in app
        .world_mut()
        .query::<(&super::super::super::houses::Field, &mut EditableText)>()
        .iter_mut(app.world_mut())
    {
        if let Some((_, value)) = values.iter().find(|(index, _)| *index == field.0) {
            text.editor_mut().set_text(value);
        }
    }
}
fn sorting_field(app: &mut App, index: usize) -> Option<String> {
    app.world_mut()
        .query::<(&super::super::super::houses::Field, &EditableText)>()
        .iter(app.world())
        .find_map(|(field, text)| (field.0 == index).then(|| text.value().to_string()))
}
fn sorting_summary(name: &str) -> oteryn_session::property_services::house::HouseSummary {
    use oteryn_session::property_services::house as wire;
    wire::HouseSummary {
        house: format!("oteryn:house.{name}"),
        kind: wire::HouseKind::PrivateHouse,
        state: 2,
        rent: 10,
        revision: 1,
        acl_revision: 7,
        owned: false,
        move_out_ms: None,
        price: 0,
        ends_ms: None,
        own_maximum: None,
        details: None,
    }
}
const HARBOUR_FIRST: [&str; 3] = ["harbour_home", "test", "cellar_flat"];

/// Reordering the list drops the typed row, so a bid never moves to the house that took its place.
#[test]
fn house_sorting_clears_the_chosen_row_and_bids_on_the_house_chosen_afterwards() -> TestResult {
    use oteryn_client_runtime::raw_feature::{CommandStatus, GatedCommandResult};
    use oteryn_session::property_services::house as wire;
    for (sort, retype) in [
        ("Sort by auction end", false),
        ("Sort by auction end", true),
        ("Sort by name", false),
        ("Sort by area", false),
    ] {
        let context = format!("{sort}, retyped while pending: {retype}");
        let (link, mut receiver, outbox) = crate::play::play_channel();
        let mut app = sorting_app(link)?;
        let chosen: &[(usize, &str)] = &[(2, "1"), (3, "1250"), (6, "CONFIRM")];
        sorting_edit(&mut app, chosen);
        sorting_click(&mut app, sort)?;
        if sort == "Sort by auction end" {
            let query = outbox
                .fixture_feature_command(receiver.try_recv()?)
                .ok_or("auction query")?;
            assert_eq!(query.kind, wire::COMMAND_TYPE_HOUSE_AUCTION_LIST);
            if retype {
                sorting_edit(&mut app, chosen);
            }
            outbox.bevy_properties_result(
                &query,
                &GatedCommandResult {
                    command_id: 1,
                    server_sequence: 1,
                    status: CommandStatus::Accepted,
                    payload: wire::encode_house_page(
                        &HARBOUR_FIRST.map(sorting_summary),
                        None,
                        true,
                    )
                    .map_err(|error| format!("{error:?}"))?,
                },
            );
            app.update();
            app.update();
        }
        assert_eq!(sorting_field(&mut app, 2).as_deref(), Some(""), "{context}");
        assert_eq!(sorting_field(&mut app, 6).as_deref(), Some(""), "{context}");
        sorting_click(&mut app, "Bid")?;
        assert!(
            receiver.try_recv().is_err(),
            "{context}: bid on a stale row"
        );

        let row = if sort == "Sort by auction end" {
            "2"
        } else {
            "1"
        };
        sorting_edit(&mut app, &[(2, row), (3, "1250"), (6, "CONFIRM")]);
        sorting_click(&mut app, "Bid")?;
        let bid = outbox
            .fixture_feature_command(receiver.try_recv()?)
            .ok_or("bid")?;
        let intent =
            wire::decode_house_intent(&bid.payload).map_err(|error| format!("{error:?}"))?;
        assert_eq!(
            (intent.house.as_str(), intent.action),
            ("oteryn:house.test", wire::HouseAction::Bid(1250)),
            "{context}"
        );
    }
    Ok(())
}

/// A page that keeps every house in place keeps the choice, and the access list goes to that house.
#[test]
fn house_reload_keeps_the_choice_only_while_it_names_the_same_house() -> TestResult {
    use oteryn_client_runtime::raw_feature::{CommandStatus, GatedCommandResult};
    use oteryn_session::property_services::house as wire;
    for (order, saved) in [
        (["cellar_flat", "harbour_home", "test"], None),
        (["test", "test_b", "test_c"], Some("oteryn:house.test")),
    ] {
        let (link, mut receiver, outbox) = crate::play::play_channel();
        let mut app = sorting_app(link)?;
        sorting_click(&mut app, "Query")?;
        let query = outbox
            .fixture_feature_command(receiver.try_recv()?)
            .ok_or("query")?;
        let member = "02020202-0202-7202-8202-020202020202";
        sorting_edit(&mut app, &[(2, "1"), (4, member), (6, "CONFIRM")]);
        outbox.bevy_properties_result(
            &query,
            &GatedCommandResult {
                command_id: 1,
                server_sequence: 1,
                status: CommandStatus::Accepted,
                payload: wire::encode_house_page(&order.map(sorting_summary), None, true)
                    .map_err(|error| format!("{error:?}"))?,
            },
        );
        app.update();
        app.update();
        sorting_click(&mut app, "Save guests")?;
        let sent = receiver
            .try_recv()
            .ok()
            .and_then(|command| outbox.fixture_feature_command(command));
        let house = match &sent {
            Some(command) => Some(
                wire::decode_house_intent(&command.payload)
                    .map_err(|error| format!("{error:?}"))?
                    .house,
            ),
            None => None,
        };
        assert_eq!(house.as_deref(), saved);
    }
    Ok(())
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Leave {
    ServerSort,
    LocalSort,
    TypedRow,
    /// The row, CONFIRM and the click arrive before the window sees the new row.
    TypedRowAtOnce,
    Stay,
}

/// Names loaded for one house are never saved to another, whichever way the choice moves.
#[test]
fn house_access_list_loaded_for_one_house_is_never_saved_to_another() -> TestResult {
    use oteryn_client_runtime::raw_feature::{CommandStatus, GatedCommandResult};
    use oteryn_session::property_services::house as wire;
    const MEMBER: &str = "02020202-0202-7202-8202-020202020202";
    const ADDED: &str = "03030303-0303-7303-8303-030303030303";
    let accepted = |payload| GatedCommandResult {
        command_id: 1,
        server_sequence: 1,
        status: CommandStatus::Accepted,
        payload,
    };
    for save in ["Save guests", "Save subowners", "Save door members"] {
        for leave in [
            Leave::ServerSort,
            Leave::LocalSort,
            Leave::TypedRow,
            Leave::TypedRowAtOnce,
            Leave::Stay,
        ] {
            let context = format!("{save}, {leave:?}");
            let (link, mut receiver, outbox) = crate::play::play_channel();
            let mut app = sorting_app(link)?;
            sorting_edit(&mut app, &[(2, "1"), (5, "100 110 7")]);
            sorting_click(&mut app, "Load guests")?;
            let read = outbox
                .fixture_feature_command(receiver.try_recv()?)
                .ok_or("access list read")?;
            outbox.bevy_properties_result(
                &read,
                &accepted(
                    wire::encode_house_acl_snapshot(&wire::HouseAclSnapshot {
                        revision: 8,
                        members: vec![[2, 2, 2, 2, 2, 2, 0x72, 2, 0x82, 2, 2, 2, 2, 2, 2, 2]],
                        guild_selectors: None,
                    })
                    .map_err(|error| format!("{error:?}"))?,
                ),
            );
            app.update();
            app.update();
            assert_eq!(sorting_field(&mut app, 4).as_deref(), Some(MEMBER));

            let mut row = "1";
            match leave {
                Leave::ServerSort => {
                    sorting_click(&mut app, "Sort by auction end")?;
                    let query = outbox
                        .fixture_feature_command(receiver.try_recv()?)
                        .ok_or("auction query")?;
                    outbox.bevy_properties_result(
                        &query,
                        &accepted(
                            wire::encode_house_page(
                                &HARBOUR_FIRST.map(sorting_summary),
                                None,
                                true,
                            )
                            .map_err(|error| format!("{error:?}"))?,
                        ),
                    );
                    app.update();
                    app.update();
                }
                // Row numbers keep naming the same house, so the player picks the next one.
                Leave::LocalSort => {
                    sorting_click(&mut app, "Sort by name")?;
                    row = "2";
                }
                Leave::TypedRow => {
                    row = "2";
                    sorting_edit(&mut app, &[(2, row)]);
                    app.update();
                    app.update();
                }
                Leave::TypedRowAtOnce => row = "2",
                Leave::Stay => {
                    let edited = format!("{MEMBER} {ADDED}");
                    sorting_edit(&mut app, &[(4, &edited)]);
                    app.update();
                    app.update();
                    assert_eq!(sorting_field(&mut app, 4), Some(edited), "{context}");
                }
            }
            if !matches!(leave, Leave::Stay | Leave::TypedRowAtOnce) {
                assert_eq!(sorting_field(&mut app, 4).as_deref(), Some(""), "{context}");
                assert_eq!(sorting_field(&mut app, 6).as_deref(), Some(""), "{context}");
            }
            if leave == Leave::TypedRowAtOnce {
                let link = &app
                    .world()
                    .non_send::<HostOwner>()
                    .play
                    .as_ref()
                    .ok_or("play")?
                    .link;
                let panel = link.house_panel();
                let mut fields = panel.fields.clone();
                fields[2] = row.into();
                fields[6] = "CONFIRM".into();
                let selection = ["Save guests", "Save subowners", "Save door members"]
                    .iter()
                    .position(|name| *name == save)
                    .ok_or("selection")?
                    + 3;
                link.house_submit(
                    panel.activity_revision,
                    &panel.model,
                    &panel.fields,
                    fields,
                    selection,
                );
            } else {
                sorting_edit(&mut app, &[(2, row), (6, "CONFIRM")]);
                sorting_click(&mut app, save)?;
            }
            let sent = receiver
                .try_recv()
                .ok()
                .and_then(|command| outbox.fixture_feature_command(command));
            let Some(sent) = sent else {
                assert_eq!(leave, Leave::TypedRowAtOnce, "{context}");
                continue;
            };
            let intent =
                wire::decode_house_intent(&sent.payload).map_err(|error| format!("{error:?}"))?;
            let (wire::HouseAction::Acl { members, .. } | wire::HouseAction::Door { members, .. }) =
                intent.action
            else {
                return Err(format!("{context}: not an access list").into());
            };
            assert_ne!(leave, Leave::TypedRowAtOnce, "{context}");
            assert_eq!(
                (intent.house == "oteryn:house.test", members.len()),
                if leave == Leave::Stay {
                    (true, 2)
                } else {
                    (false, 0)
                },
                "{context}"
            );
        }
    }
    Ok(())
}

/// A refused list load must not leave a typed confirmation next to an empty member list.
#[test]
fn crv10_confirmation_typed_during_a_guest_list_load_is_dropped() -> TestResult {
    use oteryn_client_runtime::raw_feature::{CommandStatus, GatedCommandResult};
    use oteryn_session::property_services::house as wire;
    let loaded = wire::encode_house_acl_snapshot(&wire::HouseAclSnapshot {
        revision: 8,
        members: vec![],
        guild_selectors: None,
    })
    .map_err(|error| format!("{error:?}"))?;
    let refused = wire::encode_house_result(wire::HouseDisposition::Rejected, 0);
    for (status, payload) in [
        (CommandStatus::Rejected, Vec::new()),
        (CommandStatus::Accepted, refused),
        (CommandStatus::Accepted, loaded),
    ] {
        let (link, mut receiver, outbox) = crate::play::play_channel();
        let mut app = sorting_app(link)?;
        sorting_edit(&mut app, &[(2, "1")]);
        sorting_click(&mut app, "Load guests")?;
        let read = outbox
            .fixture_feature_command(receiver.try_recv()?)
            .ok_or("access list read")?;
        sorting_edit(&mut app, &[(6, "CONFIRM")]);
        app.update();
        assert_eq!(sorting_field(&mut app, 6).as_deref(), Some("CONFIRM"));
        outbox.bevy_properties_result(
            &read,
            &GatedCommandResult {
                command_id: 1,
                server_sequence: 1,
                status,
                payload,
            },
        );
        app.update();
        app.update();
        assert_eq!(
            sorting_field(&mut app, 6).as_deref(),
            Some(""),
            "{status:?}"
        );
        sorting_click(&mut app, "Save guests")?;
        assert!(receiver.try_recv().is_err(), "{status:?}");
    }
    Ok(())
}
