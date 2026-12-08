use super::*;
use oteryn_session::property_services::house_podium as podium_wire;

fn podium_reply(
    fixture: &mut Fixture,
    action: usize,
    kind: u32,
    payload: &[u8],
    result: GatedCommandResult,
) -> TestResult {
    let (app, commands, outbox) = fixture;
    click(app, Some(action))?;
    let PlayCommand::Feature(command) = commands.try_recv()? else {
        return Err("podium request missing".into());
    };
    assert_eq!(command.capability, 150);
    assert_eq!(command.kind, kind);
    assert_eq!(command.payload, payload);
    outbox.bevy_properties_result(&command, &result);
    Ok(())
}

const PODIUM_ITEM: [u8; 16] = [0, 0, 0, 0, 0, 0, 0x70, 0, 0x80, 0, 0, 0, 0, 0, 0, 1];

fn open_podium() -> Result<Fixture, Box<dyn std::error::Error>> {
    let mut fixture = capable()?;
    press(&mut fixture.0, 19, ctrl().with(Modifier::Alt))?;
    assert!(form_open(&fixture.0, "House podium")?);
    drain(&mut fixture.1);
    set(&mut fixture.0, 0, "00000000-0000-7000-8000-000000000001");
    Ok(fixture)
}

#[test]
fn podium_refresh_shows_named_display_kind_and_direction() -> TestResult {
    let mut fixture = open_podium()?;
    let projection = podium_wire::Projection {
        podium_kind: 1,
        display_kind: 3,
        direction: 1,
        revision: 7,
        key: "oteryn:creature.dragon".into(),
    };
    podium_reply(
        &mut fixture,
        0,
        podium_wire::COMMAND_QUERY,
        &PODIUM_ITEM,
        accepted(podium_wire::Projection::encode(Some(&projection)).ok_or("query reply")?),
    )?;
    let shown = summary(&mut fixture.0);
    assert!(
        shown.lines().any(|line| line
            == "Display: oteryn:creature.dragon | kind creature | facing east | revision 7"),
        "{shown}"
    );
    Ok(())
}

#[test]
fn podium_projection_replay_shows_named_display_kind_and_direction() -> TestResult {
    let mut fixture = open_podium()?;
    let projection = podium_wire::Projection {
        podium_kind: 1,
        display_kind: 2,
        direction: 3,
        revision: 8,
        key: "oteryn:content.mount.widow_queen".into(),
    };
    podium_reply(
        &mut fixture,
        1,
        podium_wire::COMMAND_PROJECTION,
        &PODIUM_ITEM,
        GatedCommandResult {
            status: CommandStatus::DuplicateReplay,
            ..accepted(
                podium_wire::Projection::encode(Some(&projection)).ok_or("projection reply")?,
            )
        },
    )?;
    let shown = summary(&mut fixture.0);
    assert!(
        shown.lines().any(|line| line
            == "Display: oteryn:content.mount.widow_queen | kind mount | facing west | revision 8"),
        "{shown}"
    );
    Ok(())
}

#[test]
fn podium_set_shows_each_typed_refusal_and_an_empty_rejection() -> TestResult {
    use podium_wire::SetRefusal::*;
    let mut fixture = open_podium()?;
    let payload = podium_wire::SetRequest {
        item: PODIUM_ITEM,
        expected_revision: 0,
        display_kind: 1,
        direction: 2,
        key: "oteryn:outfit.citizen".into(),
    }
    .encode()
    .ok_or("set request")?;
    for (reason, message) in [
        (
            Some(StaleSession),
            "The podium session expired. Sign in again",
        ),
        (Some(NoAccess), "You cannot edit this house podium"),
        (Some(NotHouseItem), "This podium is no longer in the house"),
        (Some(WrongItem), "The selected item is not a podium"),
        (
            Some(WrongDisplay),
            "This podium does not support that display",
        ),
        (Some(UnknownContent), "The display content key is unknown"),
        (Some(NotOwned), "You have not unlocked this display"),
        (Some(Changed), "The podium changed. Refresh before retrying"),
        (
            Some(InvalidInput),
            "The server rejected the podium display options",
        ),
        (None, "The server refused the podium edit"),
    ] {
        podium_reply(
            &mut fixture,
            0,
            podium_wire::COMMAND_QUERY,
            &PODIUM_ITEM,
            accepted(podium_wire::Projection::encode(None).ok_or("empty projection")?),
        )?;
        for (index, value) in [(1, "1"), (2, "2"), (3, "oteryn:outfit.citizen")] {
            set(&mut fixture.0, index, value);
        }
        let reply = match reason {
            Some(reason) => accepted(podium_wire::SetResult::Refused(reason).encode()),
            None => GatedCommandResult {
                status: CommandStatus::Rejected,
                ..accepted(Vec::new())
            },
        };
        podium_reply(&mut fixture, 2, podium_wire::COMMAND_SET, &payload, reply)?;
        let shown = summary(&mut fixture.0);
        assert!(shown.lines().any(|line| line == message), "{shown}");
    }
    Ok(())
}

#[test]
fn podium_conflict_clears_full_projection_until_refresh() -> TestResult {
    let mut fixture = capable()?;
    fixture.2.bevy_enable_full_podium();
    press(&mut fixture.0, 19, ctrl().with(Modifier::Alt))?;
    assert!(form_open(&fixture.0, "House podium")?);
    drain(&mut fixture.1);
    set(&mut fixture.0, 0, "00000000-0000-7000-8000-000000000001");
    let flags = podium_wire::DisplayFlags::default();
    let appearance = podium_wire::RenownAppearance {
        outfit_sex: Some(podium_wire::OutfitSex::Female),
        addons: 2,
        illuminated: true,
        mount_key: Some("oteryn:mount.widow_queen".into()),
    };
    let projection = |revision, key: &str, renown| {
        podium_wire::FullProjection::encode(Some(podium_wire::FullProjection {
            display: podium_wire::Projection {
                podium_kind: 1,
                display_kind: 1,
                direction: 1,
                revision,
                key: key.into(),
            },
            flags,
            renown: Some(renown),
        }))
        .ok_or("full projection")
    };
    let old_key = "oteryn:outfit.citizen";
    podium_reply(
        &mut fixture,
        0,
        podium_wire::COMMAND_QUERY,
        &PODIUM_ITEM,
        accepted(projection(7, old_key, appearance.clone())?),
    )?;
    let shown = summary(&mut fixture.0);
    assert!(
        shown.contains("revision 7") && shown.contains("Addons 2"),
        "{shown}"
    );

    let request = podium_wire::SetRequest {
        item: PODIUM_ITEM,
        expected_revision: 7,
        display_kind: 1,
        direction: 1,
        key: old_key.into(),
    }
    .encode_full(flags, &appearance)
    .ok_or("full set")?;
    podium_reply(
        &mut fixture,
        2,
        podium_wire::COMMAND_SET,
        &request,
        accepted(podium_wire::SetResult::Refused(podium_wire::SetRefusal::Changed).encode()),
    )?;
    let shown = summary(&mut fixture.0);
    assert!(
        shown.contains("The podium changed. Refresh before retrying"),
        "{shown}"
    );
    assert!(!shown.contains("revision 7"), "{shown}");
    assert!(
        with_link(&fixture.0, |link| link.house_podium_panel().appearance)?
            .iter()
            .all(String::is_empty)
    );
    click(&mut fixture.0, Some(2))?;
    assert!(fixture.1.try_recv().is_err());
    assert!(summary(&mut fixture.0).contains("Refresh this podium before editing"));

    podium_reply(
        &mut fixture,
        0,
        podium_wire::COMMAND_QUERY,
        &PODIUM_ITEM,
        accepted(projection(
            8,
            "oteryn:outfit.knight",
            podium_wire::RenownAppearance {
                addons: 1,
                ..appearance
            },
        )?),
    )?;
    let shown = summary(&mut fixture.0);
    assert!(
        shown.contains("revision 8") && shown.contains("Addons 1"),
        "{shown}"
    );
    assert!(!shown.contains(old_key), "{shown}");
    Ok(())
}
