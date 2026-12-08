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

const MOUNT_KEY: &str = "oteryn:mount.widow_queen";

fn formats(full: bool, flagged: bool) -> Result<Fixture, Box<dyn std::error::Error>> {
    let mut fixture = capable()?;
    fixture.2.bevy_podium_formats(true, full, flagged);
    press(&mut fixture.0, 19, ctrl().with(Modifier::Alt))?;
    assert!(form_open(&fixture.0, "House podium")?);
    drain(&mut fixture.1);
    set(&mut fixture.0, 0, "00000000-0000-7000-8000-000000000001");
    Ok(fixture)
}

fn appearance(lit: bool) -> podium_wire::RenownAppearance {
    podium_wire::RenownAppearance {
        outfit_sex: None,
        addons: 0,
        illuminated: lit,
        mount_key: None,
    }
}

fn switch_flags() -> podium_wire::DisplayFlags {
    podium_wire::DisplayFlags {
        show_platform: false,
        show_outfit: false,
        show_mount: true,
    }
}

fn display(kind: u8, revision: u64) -> podium_wire::Projection {
    podium_wire::Projection {
        podium_kind: 1,
        display_kind: kind,
        direction: 2,
        revision,
        key: if kind == 1 {
            "oteryn:outfit.citizen"
        } else {
            MOUNT_KEY
        }
        .into(),
    }
}

fn load_full(
    fixture: &mut Fixture,
    projection: Option<podium_wire::FullProjection>,
    replay: bool,
) -> TestResult {
    let bytes = podium_wire::FullProjection::encode(projection).ok_or("full projection")?;
    podium_reply(
        fixture,
        usize::from(replay),
        if replay {
            podium_wire::COMMAND_PROJECTION
        } else {
            podium_wire::COMMAND_QUERY
        },
        &PODIUM_ITEM,
        GatedCommandResult {
            status: if replay {
                CommandStatus::DuplicateReplay
            } else {
                CommandStatus::Accepted
            },
            ..accepted(bytes)
        },
    )?;
    fixture.0.update();
    Ok(())
}

fn load_mount(fixture: &mut Fixture, lit: bool) -> TestResult {
    load_full(
        fixture,
        Some(podium_wire::FullProjection {
            display: display(2, 7),
            flags: switch_flags(),
            renown: Some(appearance(lit)),
        }),
        false,
    )
}

fn clear_appearance(app: &mut App, light: &str) {
    for (index, value) in [(4, " "), (5, ""), (6, light), (7, "")] {
        set(app, index, value);
    }
}

fn set_command(
    fixture: &mut Fixture,
) -> Result<oteryn_client_runtime::raw_feature::FeatureCommand, Box<dyn std::error::Error>> {
    click(&mut fixture.0, Some(2))?;
    let PlayCommand::Feature(command) = fixture.1.try_recv()? else {
        return Err("SET".into());
    };
    assert_eq!(
        (command.capability, command.kind),
        (150, podium_wire::COMMAND_SET)
    );
    Ok(command)
}

fn check_short(
    fixture: &mut Fixture,
    flagged: bool,
    revision: u64,
    expected: podium_wire::DisplayFlags,
) -> TestResult {
    let command = set_command(fixture)?;
    assert!(podium_wire::SetRequest::decode_full(&command.payload).is_none());
    let (request, flags) =
        podium_wire::SetRequest::decode_selected(flagged, &command.payload).ok_or("short SET")?;
    assert_eq!(
        (
            request.item,
            request.display_kind,
            request.direction,
            request.expected_revision
        ),
        (PODIUM_ITEM, 2, 2, revision)
    );
    assert_eq!(request.key, MOUNT_KEY);
    assert_eq!(flags, flagged.then_some(expected));
    Ok(())
}

fn accept_set(
    fixture: &mut Fixture,
    command: &oteryn_client_runtime::raw_feature::FeatureCommand,
    revision: u64,
) {
    fixture.2.bevy_properties_result(
        command,
        &accepted(podium_wire::SetResult::Accepted { revision }.encode()),
    );
    fixture.0.update();
}

#[test]
fn podium_set_requires_available_loaded_revision() -> TestResult {
    let mut fixture = formats(true, true)?;
    click(&mut fixture.0, Some(2))?;
    assert!(fixture.1.is_empty());
    set(&mut fixture.0, 0, "invalid");
    click(&mut fixture.0, Some(2))?;
    assert!(fixture.1.is_empty());
    set(&mut fixture.0, 0, "00000000-0000-7000-8000-000000000001");
    load_mount(&mut fixture, true)?;
    set(&mut fixture.0, 0, "00000000-0000-7000-8000-000000000002");
    click(&mut fixture.0, Some(2))?;
    assert!(fixture.1.is_empty());
    with_link(&fixture.0, |link| {
        link.house_podium_request(oteryn_client_ui::house_podium::Intent::Refresh)
    })?;
    assert!(
        matches!(fixture.1.try_recv()?, PlayCommand::Feature(command) if command.kind == podium_wire::COMMAND_QUERY)
    );
    with_link(&fixture.0, |link| {
        link.house_podium_request(oteryn_client_ui::house_podium::Intent::Set)
    })?;
    assert!(fixture.1.is_empty());
    fixture.2.bevy_podium_formats(false, true, true);
    with_link(&fixture.0, |link| {
        link.house_podium_request(oteryn_client_ui::house_podium::Intent::Set)
    })?;
    assert!(fixture.1.is_empty());
    Ok(())
}

#[test]
fn podium_legacy_set_uses_v1() -> TestResult {
    let mut fixture = formats(false, false)?;
    let payload = podium_wire::Projection::encode(Some(&display(2, 7))).ok_or("projection")?;
    podium_reply(
        &mut fixture,
        0,
        podium_wire::COMMAND_QUERY,
        &PODIUM_ITEM,
        accepted(payload),
    )?;
    fixture.0.update();
    check_short(&mut fixture, false, 7, switch_flags())
}

#[test]
fn podium_flagged_set_uses_current_switches() -> TestResult {
    let mut fixture = formats(false, true)?;
    let flags = switch_flags();
    let payload = podium_wire::Projection::encode_flagged(Some((&display(2, 7), flags)))
        .ok_or("projection")?;
    podium_reply(
        &mut fixture,
        0,
        podium_wire::COMMAND_QUERY,
        &PODIUM_ITEM,
        accepted(payload),
    )?;
    fixture.0.update();
    click(&mut fixture.0, Some(8))?;
    check_short(
        &mut fixture,
        true,
        7,
        podium_wire::DisplayFlags {
            show_platform: true,
            ..flags
        },
    )
}

#[test]
fn podium_nonblank_appearance_and_explicit_zero_use_full_set() -> TestResult {
    for value in ["0", "1"] {
        let mut fixture = formats(true, true)?;
        load_full(
            &mut fixture,
            Some(podium_wire::FullProjection {
                display: display(2, 7),
                flags: switch_flags(),
                renown: None,
            }),
            false,
        )?;
        clear_appearance(&mut fixture.0, value);
        let command = set_command(&mut fixture)?;
        let (request, flags, renown) =
            podium_wire::SetRequest::decode_full(&command.payload).ok_or("full SET")?;
        assert_eq!(request.expected_revision, 7);
        assert_eq!(flags, switch_flags());
        assert_eq!(renown, appearance(value == "1"));
    }
    Ok(())
}

#[test]
fn podium_blank_lit_mount_set_matches_explicit_zero() -> TestResult {
    let mut blank = formats(true, true)?;
    let mut zero = formats(true, true)?;
    load_mount(&mut blank, true)?;
    load_mount(&mut zero, true)?;
    clear_appearance(&mut blank.0, "");
    clear_appearance(&mut zero.0, "0");
    let command = set_command(&mut blank)?;
    assert_eq!(
        command.payload,
        set_command(&mut zero)?.payload,
        "blank and explicit zero must send identical full SET"
    );
    let (request, flags, renown) =
        podium_wire::SetRequest::decode_full(&command.payload).ok_or("full SET")?;
    assert_eq!(
        (
            request.item,
            request.expected_revision,
            request.display_kind,
            request.direction
        ),
        (PODIUM_ITEM, 7, 2, 2)
    );
    assert_eq!(request.key, MOUNT_KEY);
    assert_eq!(flags, switch_flags());
    assert_eq!(renown, appearance(false));
    accept_set(&mut blank, &command, 8);
    assert!(summary(&mut blank.0).contains("Display saved"));
    load_full(
        &mut blank,
        Some(podium_wire::FullProjection {
            display: display(2, 8),
            flags,
            renown: Some(renown),
        }),
        false,
    )?;
    assert!(summary(&mut blank.0).contains("Illumination off"));
    Ok(())
}

#[test]
fn podium_blank_loaded_outfit_still_requires_sex() -> TestResult {
    let mut fixture = formats(true, true)?;
    load_full(
        &mut fixture,
        Some(podium_wire::FullProjection {
            display: display(1, 7),
            flags: switch_flags(),
            renown: Some(podium_wire::RenownAppearance {
                outfit_sex: Some(podium_wire::OutfitSex::Female),
                ..appearance(false)
            }),
        }),
        false,
    )?;
    clear_appearance(&mut fixture.0, "");
    click(&mut fixture.0, Some(2))?;
    assert!(
        fixture.1.is_empty(),
        "an outfit without sex must not send a short SET"
    );
    assert!(summary(&mut fixture.0).contains("does not support those appearance options"));
    Ok(())
}

#[test]
fn podium_blank_absent_appearance_uses_short_set() -> TestResult {
    for flagged in [false, true] {
        let mut fixture = formats(true, flagged)?;
        load_full(
            &mut fixture,
            Some(podium_wire::FullProjection {
                display: display(2, 7),
                flags: switch_flags(),
                renown: None,
            }),
            false,
        )?;
        check_short(&mut fixture, flagged, 7, switch_flags())?;
    }
    Ok(())
}

#[test]
fn podium_empty_projection_uses_short_set_for_new_display() -> TestResult {
    let mut fixture = formats(true, true)?;
    load_mount(&mut fixture, true)?;
    load_full(&mut fixture, None, true)?;
    for (index, value) in [(1, "2"), (2, "2"), (3, MOUNT_KEY)] {
        set(&mut fixture.0, index, value);
    }
    check_short(&mut fixture, true, 0, podium_wire::DisplayFlags::default())
}

#[test]
fn podium_full_write_requires_flags_capability() -> TestResult {
    let mut fixture = formats(true, false)?;
    load_mount(&mut fixture, true)?;
    click(&mut fixture.0, Some(2))?;
    assert!(
        fixture.1.is_empty(),
        "full SET requires the flags capability"
    );
    assert!(summary(&mut fixture.0).contains("Renown appearance editing is unavailable"));
    Ok(())
}

#[test]
fn podium_invalid_full_or_short_draft_emits_no_set() -> TestResult {
    for (full, index, value) in [
        (true, 4, "bad sex"),
        (true, 5, "4"),
        (true, 6, "2"),
        (true, 7, "other mount"),
        (true, 1, "3"),
        (true, 2, "4"),
        (false, 1, "4"),
        (false, 2, "4"),
        (false, 3, ""),
        (true, 3, ""),
    ] {
        let mut fixture = formats(full, full)?;
        if full {
            load_mount(&mut fixture, true)?;
        } else {
            let payload =
                podium_wire::Projection::encode(Some(&display(2, 7))).ok_or("projection")?;
            podium_reply(
                &mut fixture,
                0,
                podium_wire::COMMAND_QUERY,
                &PODIUM_ITEM,
                accepted(payload),
            )?;
            fixture.0.update();
        }
        set(&mut fixture.0, index, value);
        click(&mut fixture.0, Some(2))?;
        assert!(fixture.1.is_empty(), "invalid draft field {index}, {value}");
    }
    Ok(())
}

#[test]
fn podium_query_and_projection_replace_appearance_baseline() -> TestResult {
    let mut fixture = formats(true, true)?;
    load_mount(&mut fixture, true)?;
    load_full(
        &mut fixture,
        Some(podium_wire::FullProjection {
            display: display(2, 8),
            flags: switch_flags(),
            renown: Some(appearance(false)),
        }),
        true,
    )?;
    clear_appearance(&mut fixture.0, "");
    let command = set_command(&mut fixture)?;
    let (request, _, renown) = podium_wire::SetRequest::decode_full(&command.payload)
        .ok_or("explicit zero projection must remain full")?;
    assert_eq!(request.expected_revision, 8);
    assert_eq!(renown, appearance(false));
    accept_set(&mut fixture, &command, 9);
    load_full(
        &mut fixture,
        Some(podium_wire::FullProjection {
            display: display(2, 10),
            flags: switch_flags(),
            renown: None,
        }),
        false,
    )?;
    check_short(&mut fixture, true, 10, switch_flags())
}

#[test]
fn podium_accepted_full_set_updates_baseline_before_refresh() -> TestResult {
    let mut fixture = formats(true, true)?;
    load_full(
        &mut fixture,
        Some(podium_wire::FullProjection {
            display: display(2, 7),
            flags: switch_flags(),
            renown: None,
        }),
        false,
    )?;
    clear_appearance(&mut fixture.0, "0");
    let first = set_command(&mut fixture)?;
    assert!(podium_wire::SetRequest::decode_full(&first.payload).is_some());
    fixture.2.bevy_properties_result(
        &first,
        &GatedCommandResult {
            status: CommandStatus::DuplicateReplay,
            ..accepted(podium_wire::SetResult::Accepted { revision: 8 }.encode())
        },
    );
    fixture.0.update();
    clear_appearance(&mut fixture.0, "");
    let second = set_command(&mut fixture)?;
    let (request, _, appearance) = podium_wire::SetRequest::decode_full(&second.payload)
        .ok_or("an accepted full SET owns the next revision baseline")?;
    assert_eq!(request.expected_revision, 8);
    assert!(!appearance.illuminated);
    Ok(())
}

#[test]
fn podium_invalidated_revision_requires_reload() -> TestResult {
    for (status, payload) in [
        (
            CommandStatus::Accepted,
            podium_wire::SetResult::Refused(podium_wire::SetRefusal::Changed).encode(),
        ),
        (CommandStatus::DuplicateOutcomeExpired, vec![]),
        (CommandStatus::Accepted, vec![255]),
        (CommandStatus::Rejected, vec![]),
    ] {
        let mut fixture = formats(true, true)?;
        load_mount(&mut fixture, true)?;
        let command = set_command(&mut fixture)?;
        fixture.2.bevy_properties_result(
            &command,
            &GatedCommandResult {
                status,
                ..accepted(payload)
            },
        );
        fixture.0.update();
        assert_eq!(
            with_link(&fixture.0, |link| link.house_podium_panel().revision)?,
            None
        );
        click(&mut fixture.0, Some(2))?;
        assert!(fixture.1.is_empty());
    }
    Ok(())
}

#[test]
fn podium_preview_and_draft_controls_keep_loaded_baseline() -> TestResult {
    let mut fixture = formats(true, true)?;
    load_mount(&mut fixture, true)?;
    for control in [4, 6] {
        click(&mut fixture.0, Some(control))?;
    }
    assert!(with_link(&fixture.0, |link| link.house_podium_toggle(
        oteryn_client_ui::house_podium_flags::Part::Platform
    ))?);
    fixture.0.update();
    click(&mut fixture.0, Some(7))?;
    let PlayCommand::Feature(preview) = fixture.1.try_recv()? else {
        return Err("preview".into());
    };
    assert_eq!(preview.kind, podium_wire::preview::COMMAND_PREVIEW);
    fixture.2.bevy_properties_result(
        &preview,
        &GatedCommandResult {
            status: CommandStatus::Rejected,
            ..accepted(vec![])
        },
    );
    fixture.0.update();
    clear_appearance(&mut fixture.0, "");
    let command = set_command(&mut fixture)?;
    let (request, flags, renown) = podium_wire::SetRequest::decode_full(&command.payload)
        .ok_or("preview must preserve the loaded appearance baseline")?;
    assert_eq!((request.expected_revision, request.direction), (7, 3));
    assert!(flags.show_platform);
    assert_eq!(renown, appearance(false));
    Ok(())
}
