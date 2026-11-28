use super::*;
use oteryn_client_runtime::cyclopedia_map::{COMMAND_TYPE_CYCLOPEDIA_QUERY, raid_warnings as wire};
use std::time::Instant;

#[test]
fn raid_warning_query_sent_only_when_626_selected() -> Result<(), Box<dyn std::error::Error>> {
    let (link, mut commands, outbox) = crate::play::play_channel();
    let now = Instant::now();
    let poll = |instant| {
        raid_warnings::poll(&mut lock(&link.mailbox), &link.commands, instant);
    };
    lock(&link.mailbox).properties.cyclopedia_map.selected = true;
    link.cyclopedia_map_open();
    poll(now);
    assert!(
        commands.try_recv().is_err(),
        "57 alone cannot send selector 129"
    );

    link.cyclopedia_atlas_close();
    lock(&link.mailbox)
        .properties
        .cyclopedia_map
        .raid_warnings_selected = true;
    poll(now);
    assert!(commands.try_recv().is_err(), "a closed map does not poll");
    link.cyclopedia_map_open();
    let PlayCommand::Feature(command) = commands.try_recv()? else {
        return Err("expected a raid warning query on open".into());
    };
    assert_eq!(command.capability, 57);
    assert_eq!(command.kind, COMMAND_TYPE_CYCLOPEDIA_QUERY);
    assert_eq!(command.payload, wire::QUERY);

    let refresh = now + std::time::Duration::from_secs(61);
    poll(refresh);
    assert!(
        commands.try_recv().is_err(),
        "an outstanding query is not duplicated"
    );
    let reply = oteryn_client_runtime::raw_feature::GatedCommandResult {
        command_id: 1,
        server_sequence: 1,
        status: oteryn_client_runtime::raw_feature::CommandStatus::Accepted,
        payload: wire::encode(&[]).map_err(|error| format!("{error:?}"))?,
    };
    outbox.properties_result(&command, &reply);
    poll(now + std::time::Duration::from_secs(59));
    assert!(
        commands.try_recv().is_err(),
        "the refresh interval has not elapsed"
    );
    poll(refresh);
    let PlayCommand::Feature(refreshed) = commands.try_recv()? else {
        return Err("expected a periodic raid warning query".into());
    };
    assert_eq!(refreshed.payload, wire::QUERY);
    outbox.properties_result(&refreshed, &reply);

    link.cyclopedia_atlas_close();
    poll(refresh + std::time::Duration::from_secs(120));
    assert!(commands.try_recv().is_err(), "refresh stops on close");
    Ok(())
}

#[test]
fn raid_warning_poll_skips_activity_instances() -> Result<(), Box<dyn std::error::Error>> {
    use oteryn_session::activity_scope::{ActivityScope, ActivityScopeSnapshot};

    let (link, mut commands, _outbox) = crate::play::play_channel();
    {
        let mut mailbox = lock(&link.mailbox);
        mailbox.properties.cyclopedia_map.selected = true;
        mailbox.properties.cyclopedia_map.raid_warnings_selected = true;
        mailbox.activity_scope = Some(ActivityScopeSnapshot {
            handoff: [1; 16],
            source_session: [2; 16],
            session: [3; 16],
            scope: ActivityScope::Instance {
                world: [4; 16],
                instance: [5; 16],
            },
            scope_generation: 1,
            connection_generation: 1,
            lease_generation: 1,
            selection: vec![57, 626],
            requires_ack: false,
        });
    }
    link.cyclopedia_map_open();
    link.cyclopedia_atlas_pump();
    assert!(commands.try_recv().is_err(), "instance scope must not poll");

    lock(&link.mailbox)
        .activity_scope
        .as_mut()
        .ok_or("missing scope")?
        .scope = ActivityScope::Channel {
        world: [4; 16],
        channel: [6; 16],
    };
    link.cyclopedia_atlas_pump();
    let PlayCommand::Feature(command) = commands.try_recv()? else {
        return Err("expected a raid warning query in channel scope".into());
    };
    assert_eq!(command.payload, wire::QUERY);
    Ok(())
}

fn raid_warning_reply(
    status: oteryn_client_runtime::raw_feature::CommandStatus,
) -> Result<oteryn_client_runtime::raw_feature::GatedCommandResult, String> {
    Ok(oteryn_client_runtime::raw_feature::GatedCommandResult {
        command_id: 1,
        server_sequence: 1,
        status,
        payload: wire::encode(&[wire::Warning {
            area: 23,
            subarea: None,
        }])
        .map_err(|error| format!("{error:?}"))?,
    })
}

#[test]
fn raid_warning_rejected_refresh_clears_snapshot() -> Result<(), Box<dyn std::error::Error>> {
    use oteryn_client_runtime::raw_feature::CommandStatus;

    let (link, mut commands, outbox) = crate::play::play_channel();
    {
        let mut mailbox = lock(&link.mailbox);
        mailbox.properties.cyclopedia_map.selected = true;
        mailbox.properties.cyclopedia_map.raid_warnings_selected = true;
    }
    link.cyclopedia_map_open();
    let PlayCommand::Feature(command) = commands.try_recv()? else {
        return Err("expected an initial raid warning query".into());
    };
    outbox.properties_result(&command, &raid_warning_reply(CommandStatus::Accepted)?);
    assert!(link.cyclopedia_map_panel().raid_warnings.area_warned(23));

    raid_warnings::poll(
        &mut lock(&link.mailbox),
        &link.commands,
        Instant::now() + std::time::Duration::from_secs(61),
    );
    let PlayCommand::Feature(refresh) = commands.try_recv()? else {
        return Err("expected a raid warning refresh".into());
    };
    let mut rejected = raid_warning_reply(CommandStatus::Rejected)?;
    rejected.payload.clear();
    outbox.properties_result(&refresh, &rejected);
    assert!(!link.cyclopedia_map_panel().raid_warnings.area_warned(23));
    Ok(())
}

#[test]
fn raid_warning_atlas_close_clears_snapshot_and_discards_pending_reply()
-> Result<(), Box<dyn std::error::Error>> {
    use oteryn_client_runtime::raw_feature::CommandStatus;

    let (link, mut commands, outbox) = crate::play::play_channel();
    {
        let mut mailbox = lock(&link.mailbox);
        mailbox.properties.cyclopedia_map.selected = true;
        mailbox.properties.cyclopedia_map.raid_warnings_selected = true;
    }
    link.cyclopedia_map_open();
    let PlayCommand::Feature(command) = commands.try_recv()? else {
        return Err("expected an initial raid warning query".into());
    };
    let accepted = raid_warning_reply(CommandStatus::Accepted)?;
    outbox.properties_result(&command, &accepted);
    assert!(link.cyclopedia_map_panel().raid_warnings.area_warned(23));

    raid_warnings::poll(
        &mut lock(&link.mailbox),
        &link.commands,
        Instant::now() + std::time::Duration::from_secs(61),
    );
    let PlayCommand::Feature(refresh) = commands.try_recv()? else {
        return Err("expected a raid warning refresh".into());
    };
    link.cyclopedia_atlas_close();
    assert!(!link.cyclopedia_map_panel().raid_warnings.area_warned(23));
    link.cyclopedia_map_open();
    outbox.properties_result(&refresh, &accepted);
    assert!(!link.cyclopedia_map_panel().raid_warnings.area_warned(23));

    link.cyclopedia_atlas_pump();
    let PlayCommand::Feature(reopened) = commands.try_recv()? else {
        return Err("expected a fresh raid warning query after reopening".into());
    };
    outbox.properties_result(&reopened, &accepted);
    assert!(link.cyclopedia_map_panel().raid_warnings.area_warned(23));
    Ok(())
}
