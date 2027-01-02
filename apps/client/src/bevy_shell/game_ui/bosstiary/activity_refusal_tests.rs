use super::*;

#[test]
fn boss_lever_shows_typed_entry_refusals() -> Result<(), Box<dyn std::error::Error>> {
    use oteryn_client_runtime::boss_encounter::BossActivityRefusal::*;
    activity_refusals(
        "Enter boss room",
        178,
        &[
            (
                Cooldown,
                "A party member is still on cooldown for this boss.",
            ),
            (
                ContentChanged,
                "The boss room has changed. Refresh the Bosstiary and try again.",
            ),
            (NoCapacity, "There is no space available in the boss room."),
            (
                AuthorityRejected,
                "Your character cannot enter this boss room from here.",
            ),
            (
                InvalidInput,
                "The boss request contains an invalid selection.",
            ),
            (
                ReplayConflict,
                "This request conflicts with an earlier boss request.",
            ),
            (
                PartyCount,
                "The party does not meet this encounter's size requirement.",
            ),
            (Position, "A party member is not on a required entry tile."),
            (Level, "A party member does not meet the level requirement."),
            (
                ContentUnavailable,
                "This boss room is currently unavailable.",
            ),
        ],
    )
}

#[test]
fn boss_defeated_shows_unrecorded_defeat() -> Result<(), Box<dyn std::error::Error>> {
    use oteryn_client_runtime::boss_encounter::BossActivityRefusal::*;
    activity_refusals(
        "Leave: defeated",
        179,
        &[
            (
                AuthorityRejected,
                "The server could not confirm this boss's defeat.",
            ),
            (
                NotDue,
                "The boss defeat has not been recorded or the exit is still locked.",
            ),
        ],
    )
}

#[test]
fn boss_timeout_shows_unelapsed_deadline() -> Result<(), Box<dyn std::error::Error>> {
    use oteryn_client_runtime::boss_encounter::BossActivityRefusal::*;
    activity_refusals(
        "Leave: time out",
        180,
        &[
            (
                NotDue,
                "The boss encounter deadline has not elapsed yet or the encounter has already ended.",
            ),
            (
                AuthorityRejected,
                "The server could not authorize a return from this timed boss encounter.",
            ),
            (
                AlreadyReturned,
                "You have already returned from this boss encounter.",
            ),
            (OwnerStillCurrent, "The encounter is still active."),
        ],
    )
}

fn activity_refusals(
    caption: &str,
    kind: u32,
    refusals: &[(
        oteryn_client_runtime::boss_encounter::BossActivityRefusal,
        &str,
    )],
) -> Result<(), Box<dyn std::error::Error>> {
    use crate::combat_input::PlayCommand;
    use oteryn_client_runtime::{boss_encounter as wire, raw_feature::GatedCommandResult};
    let mut owner = HostOwner::new(None)?;
    let (link, mut commands, outbox) = crate::play::play_channel();
    link.use_shared_frontend();
    outbox.bevy_bosstiary_initialize();
    owner.play = Some(crate::bevy_shell::owner::ActivePlay {
        link,
        view: crate::play::PlayView::new(oteryn_renderer::TileCoord::new(100, 100), 7, &[])?,
    });
    owner.phase = Phase::Playing;
    crate::bevy_shell::ui::toolbar::open_toolbar(
        &mut owner,
        crate::bevy_shell::ui::Control::Panel("bosstiary"),
    );
    assert!(matches!(commands.try_recv()?, PlayCommand::Feature(c) if c.kind == 133));
    let key = "oteryn:boss.test";
    let page = wire::catalogue::Page {
        next: None,
        points: 0,
        entries: vec![wire::catalogue::Entry {
            key: key.into(),
            name: "Test Boss".into(),
            category: 1,
            kills: 0,
            thresholds: [5, 10, 20],
            points: [10, 30, 60],
            look: 1,
            object: false,
        }],
    };
    let mut result = GatedCommandResult {
        command_id: 1,
        server_sequence: 1,
        status: oteryn_session::CommandStatus::Accepted,
        payload: page.encode().ok_or("catalogue")?,
    };
    outbox.bevy_bosstiary_result(&result);
    owner
        .play
        .as_ref()
        .ok_or("play")?
        .link
        .boss_encounter_edit(0, key.into());
    let mut app = App::new();
    app.add_plugins((
        MinimalPlugins,
        bevy::asset::AssetPlugin::default(),
        oteryn_client_ui_bevy::GlobalUiPlugin,
    ))
    .init_asset::<Image>()
    .init_asset::<Font>()
    .insert_non_send(owner)
    .add_systems(Startup, crate::bevy_shell::ui::setup);
    install(&mut app);
    app.update();
    tab(&mut app, BossTab::Encounter)?;
    result.status = oteryn_session::CommandStatus::Rejected;
    for (reason, expected) in refusals {
        let world = app.world_mut();
        let entity = world
            .query::<(&Text, &ChildOf)>()
            .iter(world)
            .find_map(|(text, parent)| (text.0 == caption).then_some(parent.parent()))
            .ok_or("boss activity button")?;
        world.trigger(Activate { entity });
        let PlayCommand::Feature(command) = commands.try_recv()? else {
            return Err("expected boss activity command".into());
        };
        assert_eq!(command.kind, kind);
        assert_eq!(
            command.payload,
            wire::encode_boss_key(key).map_err(|error| format!("{error:?}"))?
        );
        result.command_id += 1;
        result.server_sequence += 1;
        result.payload =
            wire::encode_boss_activity_reply(&wire::BossActivityReply::Refused(*reason))
                .map_err(|error| format!("{error:?}"))?;
        outbox.bevy_bosstiary_result(&result);
        app.update();
        let world = app.world_mut();
        assert!(
            world
                .query::<&Text>()
                .iter(world)
                .any(|text| text.0.contains(expected)),
            "{expected}"
        );
    }
    Ok(())
}
