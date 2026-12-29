use crate::combat_input::PlayCommand;
use crate::play::play_channel;
use oteryn_client_runtime::raw_feature::GatedCommandResult;
use oteryn_client_ui::boss_encounter::{BossCategory, Intent, boss_records, panel_text};
use oteryn_session::CommandStatus;

fn browse(link: &crate::play::PlayLink, search: &str, category: BossCategory) {
    let mut mailbox = crate::play::mailbox::lock(&link.mailbox);
    mailbox.boss_encounter.browser_search = search.into();
    mailbox.boss_encounter.browser_category = category;
}

#[test]
fn bosstiary_browser_actions_select_details_and_enter_confirmed_record()
-> Result<(), Box<dyn std::error::Error>> {
    let (link, mut commands, outbox) = play_channel();
    outbox.boss_encounter_initialize(true);
    link.boss_encounter_request(Intent::Refresh);
    assert!(matches!(commands.try_recv()?, PlayCommand::Feature(c) if c.kind == 133));
    // Two progress records, one cooldown, all from the server's page.
    outbox.boss_encounter_result(&GatedCommandResult {
        command_id: 1,
        server_sequence: 1,
        status: CommandStatus::Accepted,
        payload: vec![
            8, 100, 18, 7, 10, 3, b'a', b':', b'b', 16, 120, 34, 7, 10, 3, b'a', b':', b'b', 16, 7,
            34, 7, 10, 3, b'a', b':', b'c', 16, 2,
        ],
    });
    browse(&link, " A:C ", BossCategory::Progress);
    link.boss_encounter_edit(0, "a:c".into());
    let p = link.boss_encounter_panel();
    assert_eq!(boss_records(&p), ["a:c"]);
    assert!(panel_text(&p).contains("Boss details: a:c\nProgress: 2 kills"));
    browse(&link, "", BossCategory::Cooldown);
    link.boss_encounter_edit(0, "a:b".into());
    let p = link.boss_encounter_panel();
    assert_eq!(boss_records(&p), ["a:b"]);
    assert!(panel_text(&p).contains("Cooldown: 20 ms"));
    link.boss_encounter_request(Intent::Enter);
    assert!(
        matches!(commands.try_recv()?, PlayCommand::Feature(c) if c.kind == 178 && c.payload == b"\x0a\x03a:b")
    );
    link.boss_encounter_edit(0, "a:c".into());
    assert_eq!(
        link.boss_encounter_panel().fields[0],
        "a:b",
        "pending entry freezes the displayed selection"
    );
    Ok(())
}

#[test]
fn choosing_a_pity_boss_requests_server_progress() -> Result<(), Box<dyn std::error::Error>> {
    use oteryn_client_runtime::boss_difficulty as wire;
    let (link, mut commands, outbox) = play_channel();
    outbox.boss_encounter_initialize(true);
    outbox.boss_difficulty_initialize(true, true);
    let key = "oteryn:creature.phosphorus";
    {
        let mut mailbox = crate::play::mailbox::lock(&link.mailbox);
        mailbox.boss_encounter.snapshot = Some(oteryn_client_runtime::boss_encounter::Snapshot {
            progress: vec![(key.to_owned(), 1)],
            ..Default::default()
        });
    }
    link.boss_encounter_edit(0, key.into());
    assert_eq!(link.boss_encounter_panel().fields[0], key);
    let PlayCommand::Feature(command) = commands.try_recv()? else {
        return Err("expected boss difficulty command".into());
    };
    assert_eq!(command.capability, wire::CAPABILITY_BOSS_DIFFICULTY_V1);
    assert_eq!(command.kind, wire::COMMAND_TYPE_BOSS_DIFFICULTY);
    assert_eq!(
        wire::decode_request(&command.payload).map_err(|err| format!("{err:?}"))?,
        wire::Request::OpenWithProgress {
            boss_key: "oteryn:boss.phosphorus".into()
        }
    );
    Ok(())
}

#[cfg(bevy_shell)]
#[test]
fn confirmed_catalogue_selection_requests_pity_on_bosstiary_update()
-> Result<(), Box<dyn std::error::Error>> {
    use oteryn_client_runtime::boss_difficulty as wire;
    let (link, mut commands, outbox) = play_channel();
    outbox.boss_encounter_initialize(true);
    outbox.boss_difficulty_initialize(true, true);
    // The catalogue reducer writes the confirmed selected row to the shared panel.
    crate::play::mailbox::lock(&link.mailbox)
        .boss_encounter
        .fields[0] = "oteryn:creature.maior_domus".into();
    link.tracked_boss_continue();
    let PlayCommand::Feature(command) = commands.try_recv()? else {
        return Err("expected boss difficulty command".into());
    };
    assert_eq!(
        wire::decode_request(&command.payload).map_err(|err| format!("{err:?}"))?,
        wire::Request::OpenWithProgress {
            boss_key: "oteryn:boss.maior_domus".into()
        },
    );
    crate::play::mailbox::lock(&link.mailbox)
        .boss_difficulty
        .pending = false;
    link.tracked_boss_continue();
    assert!(
        commands.try_recv().is_err(),
        "a frame update must not retry the same boss"
    );
    Ok(())
}

#[cfg(bevy_shell)]
#[test]
fn catalogue_retries_pity_after_refused_standalone_boss_open()
-> Result<(), Box<dyn std::error::Error>> {
    use crate::play::FeatureForm;
    use oteryn_client_runtime::boss_difficulty as wire;
    use oteryn_client_runtime::boss_encounter::catalogue::{Entry, Page};
    use oteryn_client_runtime::boss_encounter::encode_cooldown_list;

    let (link, mut commands, outbox) = play_channel();
    outbox.boss_encounter_initialize(true);
    outbox.boss_difficulty_initialize(true, true);
    let boss = "oteryn:boss.maior_domus";
    let creature = "oteryn:creature.maior_domus";
    let form = FeatureForm::all()
        .iter()
        .copied()
        .find(|form| form.title(&link) == "Boss difficulty")
        .ok_or("missing boss difficulty form")?;
    crate::play::mailbox::lock(&link.mailbox)
        .boss_difficulty
        .open = true;
    link.feature_form_submit(form, 0, vec![boss.into()]);
    link.feature_form_close(form);
    let expect_open = |command| {
        assert!(matches!(
            command,
            PlayCommand::Feature(c) if c.kind == wire::COMMAND_TYPE_BOSS_DIFFICULTY
                && wire::decode_request(&c.payload)
                    == Ok(wire::Request::OpenWithProgress { boss_key: boss.into() })
        ));
    };
    expect_open(commands.try_recv()?);
    let refused = GatedCommandResult {
        command_id: 1,
        server_sequence: 1,
        status: CommandStatus::Rejected,
        payload: Vec::new(),
    };
    outbox.boss_difficulty_result(&refused);
    let page = Page {
        entries: vec![Entry {
            key: creature.into(),
            name: "Maior Domus".into(),
            category: 1,
            kills: 1,
            thresholds: [5, 10, 20],
            points: [10, 30, 60],
            look: 1,
            object: false,
        }],
        points: 0,
        next: None,
    };
    link.boss_encounter_request(Intent::Catalogue);
    assert!(matches!(commands.try_recv()?, PlayCommand::Feature(c) if c.kind == 133));
    outbox.boss_encounter_result(&GatedCommandResult {
        command_id: 2,
        server_sequence: 2,
        status: CommandStatus::Accepted,
        payload: page.encode().ok_or("encode catalogue page")?,
    });
    assert_eq!(link.boss_encounter_panel().fields[0], creature);
    link.tracked_boss_continue();
    expect_open(
        commands
            .try_recv()
            .map_err(|_| "catalogue selection must retry the refused Open")?,
    );
    link.tracked_boss_continue();
    assert!(
        commands.try_recv().is_err(),
        "a pending Open must suppress duplicates"
    );

    outbox.boss_difficulty_result(&GatedCommandResult {
        command_id: 3,
        server_sequence: 3,
        ..refused
    });
    link.tracked_boss_continue();
    assert!(
        commands.try_recv().is_err(),
        "a refused automatic Open must not retry every frame"
    );

    link.boss_encounter_request(Intent::Refresh);
    assert!(matches!(commands.try_recv()?, PlayCommand::Feature(c) if c.kind == 133));
    outbox.boss_encounter_result(&GatedCommandResult {
        command_id: 4,
        server_sequence: 4,
        status: CommandStatus::Accepted,
        payload: encode_cooldown_list(100, &[], false).map_err(|err| format!("{err:?}"))?,
    });
    link.tracked_boss_continue();
    expect_open(
        commands
            .try_recv()
            .map_err(|_| "explicit refresh must retry the refused Open")?,
    );

    let tracker = wire::PityTracker {
        kills_without_drop: 40,
        bonus_permille: 200,
        tracker_active: true,
    };
    let window = wire::Reply::Window {
        context: [7; 16],
        boss_key: boss.into(),
        boss_creature_key: creature.into(),
        content_revision: "r1".into(),
        selected_difficulty: 0,
        personal_highest: 0,
        unlocked_max: 1,
        maximum_difficulty: 15,
    };
    outbox.boss_difficulty_result(&GatedCommandResult {
        command_id: 5,
        server_sequence: 5,
        status: CommandStatus::Accepted,
        payload: wire::encode_reply_with_pity(&window, Some(&tracker))
            .map_err(|err| format!("{err:?}"))?,
    });
    assert_eq!(
        link.boss_encounter_panel().pity_windows.get(creature),
        Some(&tracker)
    );
    link.tracked_boss_continue();
    assert!(
        commands.try_recv().is_err(),
        "confirmed progress must suppress duplicates"
    );
    Ok(())
}
