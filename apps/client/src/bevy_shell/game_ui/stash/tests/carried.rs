use super::*;

#[test]
fn stash_carried_controls_send_quantity_matching_and_contents() -> TestResult {
    let source = std::num::NonZeroU64::MIN;
    for (button, backpack, expected) in [
        (
            "Stow quantity",
            false,
            stash::StashAction::StowQuantity {
                handle: source,
                amount: 4,
            },
        ),
        (
            "Stow all matching",
            false,
            stash::StashAction::StowMatching(source),
        ),
        (
            "Stow contents",
            true,
            stash::StashAction::StowContents(source),
        ),
    ] {
        let (mut app, mut commands, outbox) = fixture()?;
        outbox.bevy_stash_actions_selected();
        outbox.bevy_stash_carried(source, backpack);
        app.update();
        while commands.try_recv().is_ok() {}
        click(&mut app, Kind::Stow(0))?;
        assert!(commands.try_recv().is_err());
        click_label(&mut app, button)?;
        if !backpack && button == "Stow quantity" {
            press(&mut app, KeyCode::ArrowLeft);
            click(&mut app, Kind::Confirm)?;
        }
        if backpack {
            assert!(commands.try_recv().is_err(), "the stow prompt is on");
            click_label(&mut app, "Confirm stow")?;
        }
        let Some(command) = outbox.stash_fixture_request(commands.try_recv()?) else {
            return Err("expected a command 79 stash request".into());
        };
        assert_eq!(command.intent.action, expected);
    }
    Ok(())
}

#[test]
fn stash_previews_whole_container_and_confirms_the_displayed_quote() -> TestResult {
    use oteryn_protocol_oteryn::container_batch::{self, Reply, Request};

    let source = std::num::NonZeroU64::MIN;
    let preview = std::num::NonZeroU64::new(97).ok_or("preview id")?;
    let (mut app, mut commands, outbox) = fixture()?;
    outbox.bevy_stash_container_selected();
    outbox.bevy_stash_carried(source, true);
    app.update();
    while commands.try_recv().is_ok() {}

    click(&mut app, Kind::Stow(0))?;
    click_label(&mut app, "Preview whole container")?;
    let PlayCommand::Feature(command) = commands.try_recv()? else {
        return Err("expected a container preview request".into());
    };
    assert_eq!(
        command.capability,
        container_batch::CAPABILITY_STASH_CONTAINER_V1
    );
    assert_eq!(command.kind, container_batch::COMMAND_TYPE_STASH_CONTAINER);
    assert_eq!(
        Request::decode(&command.payload),
        Some(Request::Preview {
            source,
            recursive: true
        })
    );
    assert!(commands.try_recv().is_err());
    outbox.bevy_stash_container_reply(
        &command,
        &oteryn_session::GatedCommandResult {
            command_id: preview.get(),
            status: CommandStatus::Accepted,
            server_sequence: 1,
            payload: Reply::Preview(23)
                .encode()
                .ok_or("valid preview reply")?
                .to_vec(),
        },
    );
    app.update();
    assert!(
        app.world_mut()
            .query::<&Text>()
            .iter(app.world())
            .any(|text| text.0 == "Stow 23 objects from this container?")
    );
    assert!(commands.try_recv().is_err());
    click_label(&mut app, "Confirm stow")?;
    let PlayCommand::Feature(command) = commands.try_recv()? else {
        return Err("expected a container confirmation request".into());
    };
    assert_eq!(
        Request::decode(&command.payload),
        Some(Request::Confirm { preview })
    );
    outbox.bevy_stash_container_reply(
        &command,
        &oteryn_session::GatedCommandResult {
            command_id: preview.get() + 1,
            status: CommandStatus::Accepted,
            server_sequence: 2,
            payload: Reply::Committed(23)
                .encode()
                .ok_or("valid committed reply")?
                .to_vec(),
        },
    );
    app.update();
    let Some(command) = outbox.stash_fixture_request(commands.try_recv()?) else {
        return Err("expected to refresh the stash after commit".into());
    };
    assert_eq!(command.intent.action, stash::StashAction::Browse);
    assert!(commands.try_recv().is_err());
    Ok(())
}

#[test]
fn a_refused_refresh_after_a_container_stow_is_not_repeated() -> TestResult {
    let (mut app, mut commands, outbox) = fixture()?;
    while commands.try_recv().is_ok() {}
    let mut panel_reply = reply();
    panel_reply.reply.outcome = stash::StashOutcome::NoLocker;
    outbox.bevy_stash_container_stowed(3);
    app.update();
    assert!(outbox.stash_fixture_request(commands.try_recv()?).is_some());
    outbox.bevy_stash_result(&panel_reply);
    app.update();
    app.update();
    assert!(commands.try_recv().is_err());
    Ok(())
}

#[test]
fn an_unrelated_stash_update_keeps_the_amount_dialog_and_row_menu() -> TestResult {
    let (mut app, mut commands, outbox) = fixture()?;
    while commands.try_recv().is_ok() {}
    click(&mut app, Kind::Row(0))?;
    press(&mut app, KeyCode::PageDown);
    press(&mut app, KeyCode::ArrowUp);
    outbox.bevy_stash_carried(std::num::NonZeroU64::MIN, false);
    app.update();
    assert_eq!(
        app.world()
            .resource::<State>()
            .amount
            .as_ref()
            .map(|a| a.value),
        Some(11)
    );
    click(&mut app, Kind::Confirm)?;
    let Some(command) = outbox.stash_fixture_request(commands.try_recv()?) else {
        return Err("withdraw missing".into());
    };
    assert_eq!(
        command.intent.action,
        stash::StashAction::Withdraw {
            row: [7; 16],
            amount: 11
        }
    );

    let (mut app, _, outbox) = fixture()?;
    {
        let mut state = app.world_mut().resource_mut::<State>();
        state.row_menu = Some([7; 16]);
        state.dirty = true;
    }
    app.update();
    outbox.bevy_stash_carried(std::num::NonZeroU64::MIN, false);
    app.update();
    assert_eq!(app.world().resource::<State>().row_menu, Some([7; 16]));

    let mut changed = reply();
    changed.reply.rows[0].quantity = 31;
    outbox.bevy_stash_result(&changed);
    app.update();
    assert_eq!(app.world().resource::<State>().row_menu, None);
    click(&mut app, Kind::Row(0))?;
    changed.reply.rows[0].quantity = 30;
    outbox.bevy_stash_result(&changed);
    app.update();
    assert!(app.world().resource::<State>().amount.is_none());
    Ok(())
}

/// Previews a whole container with the stow prompt on or off, optionally changing the option
/// before the quote arrives, and returns the confirmation the client sent by itself.
fn quoted_stow(
    from_item_menu: bool,
    ask_at_preview: bool,
    ask_at_reply: bool,
) -> Result<
    (
        App,
        Option<oteryn_protocol_oteryn::container_batch::Request>,
    ),
    Box<dyn std::error::Error>,
> {
    use oteryn_protocol_oteryn::container_batch::{Reply, Request};

    let source = std::num::NonZeroU64::MIN;
    let (mut app, mut commands, outbox) = fixture()?;
    let ask = |app: &mut App, ask: bool| {
        app.world_mut()
            .non_send_mut::<HostOwner>()
            .settings
            .preferences
            .gameplay
            .confirm_stow_container = ask;
    };
    ask(&mut app, ask_at_preview);
    outbox.bevy_stash_container_selected();
    outbox.bevy_stash_carried(source, true);
    app.update();
    while commands.try_recv().is_ok() {}
    if from_item_menu {
        let owner = app.world().non_send::<HostOwner>();
        let link = &owner.play.as_ref().ok_or("play")?.link;
        link.stash_close();
        link.stash_container_preview_item(source, ask_at_preview);
        app.update();
    } else {
        click(&mut app, Kind::Stow(0))?;
        click_label(&mut app, "Preview whole container")?;
    }
    let PlayCommand::Feature(command) = commands.try_recv()? else {
        return Err("expected a container preview request".into());
    };
    ask(&mut app, ask_at_reply);
    app.update();
    outbox.bevy_stash_container_reply(
        &command,
        &oteryn_session::GatedCommandResult {
            command_id: 97,
            status: CommandStatus::Accepted,
            server_sequence: 1,
            payload: Reply::Preview(23)
                .encode()
                .ok_or("valid preview reply")?
                .to_vec(),
        },
    );
    app.update();
    app.update();
    let sent = match commands.try_recv() {
        Ok(PlayCommand::Feature(command)) => Request::decode(&command.payload),
        _ => None,
    };
    assert!(commands.try_recv().is_err());
    Ok((app, sent))
}

fn prompted(app: &mut App) -> bool {
    app.world_mut()
        .query::<&Text>()
        .iter(app.world())
        .any(|text| text.0 == "Stow 23 objects from this container?")
}

#[test]
fn stash_stow_prompt_off_confirms_only_its_own_preview() -> TestResult {
    let preview = std::num::NonZeroU64::new(97).ok_or("preview id")?;
    for from_item_menu in [false, true] {
        let (mut app, sent) = quoted_stow(from_item_menu, false, false)?;
        assert_eq!(
            sent,
            Some(oteryn_protocol_oteryn::container_batch::Request::Confirm { preview })
        );
        assert!(!prompted(&mut app));
    }
    Ok(())
}

#[test]
fn stash_stow_prompt_on_or_changed_mid_preview_waits_for_the_player() -> TestResult {
    for from_item_menu in [false, true] {
        for (at_preview, at_reply) in [(true, true), (true, false), (false, true)] {
            let (mut app, sent) = quoted_stow(from_item_menu, at_preview, at_reply)?;
            assert_eq!(sent, None, "{from_item_menu} {at_preview} {at_reply}");
            assert!(
                prompted(&mut app),
                "{from_item_menu} {at_preview} {at_reply}"
            );
        }
    }
    Ok(())
}

#[test]
fn stash_stow_contents_asks_first_only_while_the_prompt_is_on() -> TestResult {
    use oteryn_protocol_oteryn::container_batch::Request;

    let source = std::num::NonZeroU64::MIN;
    for ask in [true, false] {
        let (mut app, mut commands, outbox) = fixture()?;
        app.world_mut()
            .non_send_mut::<HostOwner>()
            .settings
            .preferences
            .gameplay
            .confirm_stow_container = ask;
        outbox.bevy_stash_actions_selected();
        outbox.bevy_stash_container_selected();
        outbox.bevy_stash_carried(source, true);
        app.update();
        while commands.try_recv().is_ok() {}
        click(&mut app, Kind::Stow(0))?;
        click_label(&mut app, "Stow contents")?;
        let command = commands.try_recv()?;
        if ask {
            let PlayCommand::Feature(command) = command else {
                return Err("expected a container preview request".into());
            };
            assert_eq!(
                Request::decode(&command.payload),
                Some(Request::Preview {
                    source,
                    recursive: true
                })
            );
        } else {
            let command = outbox
                .stash_fixture_request(command)
                .ok_or("expected a stash request")?;
            assert_eq!(
                command.intent.action,
                stash::StashAction::StowContents(source)
            );
        }
        assert!(commands.try_recv().is_err());
    }
    Ok(())
}

#[test]
fn stash_stow_contents_without_previews_asks_in_the_window() -> TestResult {
    let source = std::num::NonZeroU64::MIN;
    let question = "Stow everything in this container?";
    for ask in [true, false] {
        let (mut app, mut commands, outbox) = fixture()?;
        app.world_mut()
            .non_send_mut::<HostOwner>()
            .settings
            .preferences
            .gameplay
            .confirm_stow_container = ask;
        outbox.bevy_stash_actions_selected();
        outbox.bevy_stash_carried(source, true);
        app.update();
        while commands.try_recv().is_ok() {}
        let asked = |app: &mut App| {
            app.world_mut()
                .query::<&Text>()
                .iter(app.world())
                .any(|text| text.0 == question)
        };
        if ask {
            for by_key in [true, false] {
                click(&mut app, Kind::Stow(0))?;
                click_label(&mut app, "Stow contents")?;
                assert!(asked(&mut app));
                if by_key {
                    press(&mut app, KeyCode::Escape);
                } else {
                    click_label(&mut app, "Cancel (Esc)")?;
                }
                assert!(!asked(&mut app));
                assert!(commands.try_recv().is_err());
            }
        }
        click(&mut app, Kind::Stow(0))?;
        click_label(&mut app, "Stow contents")?;
        assert_eq!(asked(&mut app), ask);
        if ask {
            assert!(commands.try_recv().is_err());
            let entity = app
                .world_mut()
                .query::<(Entity, &Control)>()
                .iter(app.world())
                .find_map(|(e, c)| (c.kind == Kind::ConfirmContainer).then_some(e))
                .ok_or("confirm button")?;
            // Two activations in one frame stow once.
            app.world_mut().trigger(Activate { entity });
            app.world_mut().trigger(Activate { entity });
            app.update();
        }
        let command = outbox
            .stash_fixture_request(commands.try_recv()?)
            .ok_or("expected a stash request")?;
        assert_eq!(
            command.intent.action,
            stash::StashAction::StowContents(source)
        );
        assert!(!asked(&mut app));
        assert!(commands.try_recv().is_err());
    }
    Ok(())
}

#[test]
fn stash_stow_prompt_holds_when_the_quote_arrives_before_the_next_frame() -> TestResult {
    use oteryn_protocol_oteryn::container_batch::{Reply, Request};

    let source = std::num::NonZeroU64::MIN;
    let preview = std::num::NonZeroU64::new(97).ok_or("preview id")?;
    for ask in [true, false] {
        let (mut app, mut commands, outbox) = fixture()?;
        app.world_mut()
            .non_send_mut::<HostOwner>()
            .settings
            .preferences
            .gameplay
            .confirm_stow_container = ask;
        outbox.bevy_stash_container_selected();
        outbox.bevy_stash_carried(source, true);
        app.update();
        while commands.try_recv().is_ok() {}
        app.world()
            .non_send::<HostOwner>()
            .play
            .as_ref()
            .ok_or("play")?
            .link
            .stash_container_preview_item(source, ask);
        let PlayCommand::Feature(command) = commands.try_recv()? else {
            return Err("expected a container preview request".into());
        };
        outbox.bevy_stash_container_reply(
            &command,
            &oteryn_session::GatedCommandResult {
                command_id: preview.get(),
                status: CommandStatus::Accepted,
                server_sequence: 1,
                payload: Reply::Preview(23)
                    .encode()
                    .ok_or("valid preview reply")?
                    .to_vec(),
            },
        );
        app.update();
        app.update();
        assert_eq!(prompted(&mut app), ask);
        if !ask {
            let PlayCommand::Feature(command) = commands.try_recv()? else {
                return Err("expected a container confirmation request".into());
            };
            assert_eq!(
                Request::decode(&command.payload),
                Some(Request::Confirm { preview })
            );
        }
        assert!(commands.try_recv().is_err());
    }
    Ok(())
}
