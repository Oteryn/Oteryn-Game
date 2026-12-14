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
                amount: 2,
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
            press(&mut app, KeyCode::ArrowRight);
            click(&mut app, Kind::Confirm)?;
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
