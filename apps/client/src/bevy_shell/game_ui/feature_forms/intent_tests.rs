//! Each form's buttons and number fields reach the session through the real Bevy form route:
//! the open key goes through the shell router, the fields are typed into the form's widgets
//! and a button is activated, so the submit path the player triggers decides every intent.
use super::*;

#[path = "intent_tests/hotkey_reply.rs"]
mod hotkey_reply;
use oteryn_session::{CommandStatus, GatedCommandResult};

#[path = "batch27_training.rs"]
mod batch27_training;

#[path = "boss_difficulty_tests.rs"]
mod boss_difficulty_tests;

#[path = "podium_tests.rs"]
mod podium_tests;

#[path = "pointer_tests.rs"]
mod pointer_tests;

/// Types `value` into field `index` of the shown form, once the form shows the latest state.
fn set(app: &mut App, index: usize, value: &str) {
    app.update();
    let mut typed = false;
    for (field, mut text) in app
        .world_mut()
        .query::<(&Field, &mut EditableText)>()
        .iter_mut(app.world_mut())
    {
        if field.0 == index {
            *text = EditableText::new(value);
            typed = true;
        }
    }
    if !typed {
        // The window's own body offers this value as a list, a mark or a small button.
        app.world_mut()
            .resource_mut::<native::State>()
            .draft(index, value);
        services::pick(app, index, value);
    }
}

/// Picks a row of list `list` in a window with its own body, as a press on the row does.
fn pick(app: &mut App, list: usize, row: usize) -> TestResult {
    app.update();
    if !native::choose_row(app, list, row) {
        return Err("no such list".into());
    }
    app.update();
    Ok(())
}

/// The shown form's summary text once the last submit has been projected.
fn summary(app: &mut App) -> String {
    app.update();
    app.world_mut()
        .query_filtered::<&Text, Or<(With<Summary>, With<services::Line>)>>()
        .iter(app.world())
        .map(|text| text.0.clone())
        .collect()
}

/// All that a window with its own body tells.
fn shown(app: &mut App) -> String {
    app.update();
    native::shown_lines(app.world()).join("\n")
}

fn with_link<T>(
    app: &App,
    read: impl FnOnce(&crate::play::PlayLink) -> T,
) -> Result<T, Box<dyn std::error::Error>> {
    let owner = app.world().non_send::<HostOwner>();
    Ok(read(&owner.play.as_ref().ok_or("play")?.link))
}

/// One key press through the feature's open-key handler the shell router calls, then one
/// frame; used where the default key bindings claim the chord before the feature handlers.
fn open_key(
    app: &mut App,
    handler: fn(&crate::play::PlayLink, &[NormalizedInputEvent]) -> bool,
    code: u16,
    modifiers: Modifiers,
) -> TestResult {
    let event = NormalizedInputEvent::Key {
        code: oteryn_input_actions::KeyCode::new(code)?,
        state: ButtonState::Pressed,
        modifiers,
        repeat: false,
    };
    assert!(with_link(app, |link| handler(link, &[event]))?);
    app.update();
    Ok(())
}

fn drain(commands: &mut tokio::sync::mpsc::UnboundedReceiver<PlayCommand>) {
    while commands.try_recv().is_ok() {}
}

fn accepted(payload: Vec<u8>) -> GatedCommandResult {
    GatedCommandResult {
        command_id: 1,
        status: CommandStatus::Accepted,
        server_sequence: 1,
        payload,
    }
}

fn ctrl() -> Modifiers {
    Modifiers::one(Modifier::Control)
}

fn ctrl_shift() -> Modifiers {
    ctrl().with(Modifier::Shift)
}

/// The form for the test, its capabilities selected.
fn capable() -> Result<Fixture, Box<dyn std::error::Error>> {
    let (app, commands, outbox) = fixture()?;
    outbox.bevy_feature_form_capabilities();
    Ok((app, commands, outbox))
}

/// A typed channel that is neither the own channel nor an invitation is refused; the earlier
/// pick is never joined, left or written to in its place.
#[test]
fn private_channels_refuse_a_typed_channel_that_is_not_listed() -> TestResult {
    let (mut app, mut commands, outbox) = capable()?;
    with_link(&app, |link| link.chat_private_open())?;
    drain(&mut commands);
    outbox.bevy_private_channels_listed(7, 9);
    app.update();
    assert!(form_open(&app, "Private channels")?);
    set(&mut app, 0, "9");
    click(&mut app, Some(2))?;
    assert!(commands.try_recv().is_ok(), "the invitation is joined");
    assert_eq!(
        with_link(&app, |link| link.chat_private_panel())?.channel,
        Some(9)
    );
    outbox.bevy_private_channels_answered();
    app.update();
    for action in [2, 3, 6] {
        set(&mut app, 0, "5");
        set(&mut app, 2, "hello");
        click(&mut app, Some(action))?;
        assert!(
            commands.try_recv().is_err(),
            "button {action} used the earlier channel"
        );
        app.update();
        assert!(summary(&mut app).contains("Select your channel or an invitation"));
        assert_eq!(
            with_link(&app, |link| link.chat_private_panel())?.channel,
            Some(9)
        );
    }
    Ok(())
}

/// An unknown room number is refused with feedback; Open, Close and Send use the typed row.
#[test]
fn public_channels_map_the_room_row_and_refuse_an_unknown_room() -> TestResult {
    use oteryn_client_runtime::chat_public_channels::ChatRoom;
    use oteryn_session::ChatIntent;
    let (mut app, mut commands, outbox) = capable()?;
    press(&mut app, 6, ctrl())?;
    assert!(form_open(&app, "Public Channels")?);
    drain(&mut commands);
    for (action, row, expected) in [
        (0, "2", ChatIntent::OpenRoom(ChatRoom::ALL[1])),
        (1, "3", ChatIntent::CloseRoom(ChatRoom::ALL[2])),
        (
            2,
            "1",
            ChatIntent::Room {
                room: ChatRoom::ALL[0],
                text: "hi".into(),
            },
        ),
    ] {
        set(&mut app, 0, row);
        set(&mut app, 1, "hi");
        click(&mut app, Some(action))?;
        assert_eq!(commands.try_recv()?, PlayCommand::ChatPublic(expected));
        outbox.bevy_feature_forms_answered();
        app.update();
    }
    for row in ["99", "0", ""] {
        set(&mut app, 0, row);
        click(&mut app, Some(0))?;
        assert!(commands.try_recv().is_err(), "room {row:?} was opened");
        app.update();
        assert!(summary(&mut app).contains("Enter a room number from the list"));
        assert_eq!(
            with_link(&app, |link| link.chat_public_panel())?.room,
            ChatRoom::ALL[0]
        );
    }
    Ok(())
}

/// A refused Exiva read leaves Refresh usable; the buttons that need the list are not offered.
#[test]
fn exiva_refresh_stays_enabled_after_a_refused_read() -> TestResult {
    let (mut app, mut commands, outbox) = capable()?;
    open_key(&mut app, crate::play::PlayLink::exiva_input, 8, ctrl())?;
    assert!(form_open(&app, "Exiva permissions")?);
    assert_eq!(commands.try_recv()?, PlayCommand::Exiva(vec![5]));
    let mut refused = accepted(Vec::new());
    refused.status = CommandStatus::Rejected;
    outbox.bevy_exiva_result(&refused);
    app.update();
    let actions: Vec<_> = app
        .world_mut()
        .query::<(&Control, Has<InteractionDisabled>)>()
        .iter(app.world())
        .filter_map(|(control, disabled)| control.action.map(|action| (action, disabled)))
        .collect();
    assert_eq!(
        actions,
        vec![(0, false)],
        "only an enabled Refresh is offered"
    );
    assert!(!has_text(&mut app, "Add name"));
    assert!(!has_text(&mut app, "Remove selected"));
    click(&mut app, Some(0))?;
    assert_eq!(commands.try_recv()?, PlayCommand::Exiva(vec![5]));
    Ok(())
}

/// Add, Remove and each permission button send the payload the native window sent.
#[test]
fn exiva_buttons_map_to_their_requests() -> TestResult {
    use oteryn_protocol_oteryn::exiva::PlayerList;
    let (mut app, mut commands, outbox) = capable()?;
    open_key(&mut app, crate::play::PlayLink::exiva_input, 8, ctrl())?;
    drain(&mut commands);
    let list = accepted(
        PlayerList {
            modes: 2,
            players: vec![([3; 16], "Al".into())],
        }
        .encode()
        .ok_or("list")?,
    );
    outbox.bevy_exiva_result(&list);
    app.update();
    set(&mut app, 0, "Bob");
    click(&mut app, Some(1))?;
    assert_eq!(
        commands.try_recv()?,
        PlayCommand::Exiva(b"\x06Bob".to_vec())
    );
    outbox.bevy_exiva_result(&list);
    app.update();
    click(&mut app, Some(2))?;
    assert!(commands.try_recv().is_err(), "nobody was picked");
    assert!(summary(&mut app).contains("Enter a player row from the list"));
    pick(&mut app, 0, 0)?;
    click(&mut app, Some(2))?;
    let mut remove = vec![2];
    remove.extend([3; 16]);
    assert_eq!(commands.try_recv()?, PlayCommand::Exiva(remove));
    outbox.bevy_exiva_result(&list);
    app.update();
    for row in ["5", "0", "x"] {
        with_link(&app, |link| {
            let form = crate::play::FeatureForm::all()
                .iter()
                .find(|form| form.title(link) == "Exiva permissions");
            if let Some(form) = form {
                link.feature_form_submit(*form, 2, vec![String::new(), row.into()]);
            }
        })?;
        assert!(commands.try_recv().is_err(), "row {row:?} was removed");
        assert!(summary(&mut app).contains("Enter a player row from the list"));
    }
    // Apply also sends the typed names.
    set(&mut app, 0, "");
    for bit in 0..5 {
        set(&mut app, 2, &(2 ^ (1 << bit)).to_string());
        click(&mut app, Some(3))?;
        assert_eq!(
            commands.try_recv()?,
            PlayCommand::Exiva(vec![0, 2 ^ (1 << bit)])
        );
        outbox.bevy_exiva_result(&list);
        app.update();
    }
    Ok(())
}

/// Preview artwork resolved by the server is drawn in the Bevy podium window.
#[test]
fn podium_preview_artwork_is_shown_in_the_podium_window() -> TestResult {
    use oteryn_session::property_services::house_podium as wire;
    let (mut app, mut commands, outbox) = capable()?;
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    app.insert_resource(podium::PodiumArtwork {
        loaded: Some(
            crate::play::feature_0150_house_podium::view::preview_assets::Assets::load(&root),
        ),
    });
    press(&mut app, 19, ctrl().with(Modifier::Alt))?;
    assert!(form_open(&app, "House podium")?);
    drain(&mut commands);
    with_link(&app, |link| link.house_podium_edit(3, "citizen".into()))?;
    for (index, value) in [(1, "1"), (2, "1"), (3, "citizen")] {
        set(&mut app, index, value);
    }
    set(&mut app, 3, &"x".repeat(8000));
    click(&mut app, Some(7))?;
    assert!(commands.try_recv().is_err());
    set(&mut app, 3, "citizen");
    click(&mut app, Some(7))?;
    let PlayCommand::Feature(command) = commands.try_recv()? else {
        return Err("preview request missing".into());
    };
    assert_eq!(command.kind, wire::preview::COMMAND_PREVIEW);
    let images = |app: &mut App| {
        app.world_mut()
            .query_filtered::<&ImageNode, With<podium::PodiumImage>>()
            .iter(app.world())
            .count()
    };
    assert_eq!(images(&mut app), 0);
    let artwork = wire::preview::Artwork {
        object: false,
        direction: 1,
        looks: [128, 136],
    };
    outbox.bevy_properties_result(
        &command,
        &accepted(wire::preview::Artwork::encode(Some(artwork)).ok_or("preview reply")?),
    );
    app.update();
    assert_eq!(
        with_link(&app, |link| link.house_podium_panel())?.artwork,
        Some(artwork)
    );
    assert!(has_text(&mut app, "Podium artwork preview"));
    assert_eq!(
        images(&mut app),
        2,
        "the outfit and its addon look are drawn"
    );
    click(&mut app, None)?;
    app.update();
    assert_eq!(images(&mut app), 0, "the preview closes with its window");
    Ok(())
}

/// A key must be typed: an empty or invalid key never clears or overwrites F1, and a bad row
/// or an unassigned key says why nothing happened.
#[test]
fn item_hotkeys_require_an_explicit_key_and_report_refusals() -> TestResult {
    let (mut app, mut commands, _outbox) = capable()?;
    press(&mut app, 8, ctrl_shift())?;
    assert!(form_open(&app, "Item hotkeys — Ctrl+Shift+E")?);
    drain(&mut commands);
    let f1 = |app: &App| -> Result<Option<u32>, Box<dyn std::error::Error>> {
        Ok(with_link(app, |link| link.hotkey_equip_panel())?.bindings[0].map(|item| item.get()))
    };
    set(&mut app, 0, "1");
    set(&mut app, 1, "1");
    click(&mut app, Some(0))?;
    assert_eq!(f1(&app)?, Some(3031));
    for (key, action) in [("", 0), ("", 1), ("13", 0), ("0", 1)] {
        set(&mut app, 0, key);
        set(&mut app, 1, "2");
        click(&mut app, Some(action))?;
        assert_eq!(f1(&app)?, Some(3031), "key {key:?} changed F1");
        assert!(summary(&mut app).contains("Enter a key number from 1 to 12"));
    }
    set(&mut app, 0, "");
    click(&mut app, Some(2))?;
    assert!(commands.try_recv().is_err());
    set(&mut app, 0, "1");
    set(&mut app, 1, "9");
    click(&mut app, Some(0))?;
    assert_eq!(f1(&app)?, Some(3031));
    assert!(summary(&mut app).contains("Enter an item row from the list"));
    set(&mut app, 0, "2");
    click(&mut app, Some(2))?;
    assert!(commands.try_recv().is_err());
    assert!(summary(&mut app).contains("No item is assigned to this key"));
    Ok(())
}

/// Assign, Use, Smart equip, Equip definition and Clear act on the typed key and rows.
#[test]
fn item_hotkey_buttons_map_to_their_actions() -> TestResult {
    let (mut app, mut commands, _outbox) = capable()?;
    press(&mut app, 8, ctrl_shift())?;
    drain(&mut commands);
    set(&mut app, 0, "3");
    set(&mut app, 1, "2");
    click(&mut app, Some(0))?;
    let panel = with_link(&app, |link| link.hotkey_equip_panel())?;
    assert_eq!(panel.bindings[2].map(|item| item.get()), Some(3035));
    let smart = panel.smart;
    click(&mut app, Some(3))?;
    assert_eq!(
        with_link(&app, |link| link.hotkey_equip_panel())?.smart,
        !smart
    );
    set(&mut app, 0, "3");
    click(&mut app, Some(2))?;
    let PlayCommand::ServerMechanic(_) = commands.try_recv()? else {
        return Err("use key request missing".into());
    };
    assert_eq!(
        with_link(&app, |link| link.hotkey_equip_panel())?.item_definition,
        3035
    );
    Ok(())
}

/// Clear removes only the typed key.
#[test]
fn item_hotkey_clear_removes_the_typed_key() -> TestResult {
    let (mut app, mut commands, _outbox) = capable()?;
    press(&mut app, 8, ctrl_shift())?;
    drain(&mut commands);
    for key in ["1", "2"] {
        set(&mut app, 0, key);
        set(&mut app, 1, "1");
        click(&mut app, Some(0))?;
    }
    set(&mut app, 0, "2");
    click(&mut app, Some(1))?;
    let bindings = with_link(&app, |link| link.hotkey_equip_panel())?.bindings;
    assert_eq!(bindings[0].map(|item| item.get()), Some(3031));
    assert_eq!(bindings[1], None);
    Ok(())
}

/// The Drome buttons send controls 200-204, Buy sends the chosen reward and the reward
/// buttons send the chosen rank; a missing choice is refused with feedback, never a panic.
#[test]
fn arena_buttons_map_to_drome_and_reward_actions() -> TestResult {
    use oteryn_protocol_oteryn::arena::{ArenaAction, DromeAction, encode_match_request};
    let (mut app, mut commands, outbox) = capable()?;
    press(&mut app, 29, ctrl_shift())?;
    assert!(form_open(&app, "Arenas — Ctrl+Shift+Z")?);
    drain(&mut commands);
    outbox.bevy_arena_answered();
    app.update();
    let mut expect = |app: &mut App, action: usize, wanted: ArenaAction| -> TestResult {
        click(app, Some(action))?;
        let PlayCommand::Feature(command) = commands.try_recv()? else {
            return Err(format!("button {action} sent nothing").into());
        };
        assert_eq!(
            command.payload,
            encode_match_request(wanted).map_err(|error| format!("{error:?}"))?,
            "button {action}"
        );
        outbox.bevy_arena_answered();
        app.update();
        Ok(())
    };
    for (action, drome) in (11..).zip([
        DromeAction::Status,
        DromeAction::Enter,
        DromeAction::Leave,
        DromeAction::LowerStart,
        DromeAction::ClaimPotion,
    ]) {
        expect(&mut app, action, ArenaAction::Drome(drome))?;
    }
    set(&mut app, 1, "18");
    expect(&mut app, 16, ArenaAction::Drome(DromeAction::Buy(18)))?;
    set(&mut app, 0, "2");
    expect(
        &mut app,
        8,
        ArenaAction::ClaimReward {
            rank: 2,
            category: 3,
            choice: 2,
        },
    )?;
    for reward in ["0", "19", "", "-9223372036854775808"] {
        set(&mut app, 1, reward);
        click(&mut app, Some(16))?;
        assert!(commands.try_recv().is_err(), "reward {reward:?} was bought");
        assert!(summary(&mut app).contains("Choose a Drome reward"));
    }
    for rank in ["", "4", "0"] {
        set(&mut app, 0, rank);
        click(&mut app, Some(5))?;
        assert!(commands.try_recv().is_err(), "rank {rank:?} was claimed");
        assert!(summary(&mut app).contains("Choose the rank of the reward"));
    }
    Ok(())
}

/// Rows count members first, then invitations; an invalid row says so and sends nothing.
#[test]
fn guild_rows_map_to_members_and_invitations() -> TestResult {
    use oteryn_client_runtime::guild::{GuildCommand, guild::GuildIntent};
    let (mut app, mut commands, outbox) = capable()?;
    with_link(&app, |link| link.open_guild())?;
    app.update();
    assert!(form_open(&app, "Guild")?);
    drain(&mut commands);
    outbox.bevy_guild_listed();
    app.update();
    let own = [1; 16];
    for (action, row, level, wanted) in [
        (4, "3", "", GuildIntent::Join { guild: [4; 16] }),
        (
            6,
            "1",
            "",
            GuildIntent::Kick {
                guild: own,
                character: [2; 16],
            },
        ),
        (
            10,
            "2",
            "1",
            GuildIntent::SetRank {
                guild: own,
                character: [3; 16],
                level: 1,
                expected_revision: 3,
            },
        ),
    ] {
        set(&mut app, 1, level);
        set(&mut app, 2, row);
        click(&mut app, Some(action))?;
        assert_eq!(
            commands.try_recv()?,
            PlayCommand::Guild(GuildCommand::Intent(wanted))
        );
        outbox.bevy_guild_answered();
        app.update();
    }
    for (action, row, level, message) in [
        (4, "1", "", "Choose a row in the list"),
        (4, "9", "", "Choose a row in the list"),
        (6, "3", "", "Choose a row in the list"),
        (10, "1", "", "Choose a member and a rank"),
        (10, "9", "1", "Choose a member and a rank"),
    ] {
        set(&mut app, 1, level);
        set(&mut app, 2, row);
        click(&mut app, Some(action))?;
        assert!(commands.try_recv().is_err(), "button {action} row {row:?}");
        assert!(summary(&mut app).contains(message), "button {action}");
    }
    // An invitation and a chat guest are named; an empty name says so and sends nothing.
    let guest = |invite| GuildCommand::GuestEdit {
        name: "Bryn".into(),
        invite,
    };
    for (action, wanted) in [
        (
            7,
            GuildCommand::Intent(GuildIntent::RevokeInviteByName {
                guild: own,
                name: "Bryn".into(),
            }),
        ),
        (14, guest(true)),
        (15, guest(false)),
    ] {
        set(&mut app, 0, "");
        click(&mut app, Some(action))?;
        assert!(
            commands.try_recv().is_err(),
            "button {action} without a name"
        );
        assert!(summary(&mut app).contains("Enter a valid character name"));
        set(&mut app, 0, " Bryn ");
        click(&mut app, Some(action))?;
        assert_eq!(commands.try_recv()?, PlayCommand::Guild(wanted));
        outbox.bevy_guild_answered();
        app.update();
    }
    Ok(())
}

/// The Tibia Global guild window's Guild chat button opens the guild room in the chat window.
#[test]
fn guild_chat_button_opens_the_guild_room() -> TestResult {
    use oteryn_client_runtime::guild::GuildCommand;
    let (mut app, mut commands, outbox) = capable()?;
    with_link(&app, |link| link.open_guild())?;
    app.update();
    drain(&mut commands);
    outbox.bevy_guild_listed();
    app.update();
    assert!(has_text(&mut app, "Guild chat"));
    click(&mut app, Some(11))?;
    assert!(!with_link(&app, |link| link.chat_panel())?.guild_open);
    assert!(summary(&mut app).contains("Guild chat unavailable or waiting for the server"));
    outbox.bevy_chat_guild_member();
    click(&mut app, Some(11))?;
    let chat = with_link(&app, |link| link.chat_panel())?;
    assert!(chat.guild_open && chat.open);
    // Opening the room from the selected guild window asks for the current Message of the Day.
    assert_eq!(
        commands.try_recv()?,
        PlayCommand::Guild(GuildCommand::ChatOwn)
    );
    assert!(commands.try_recv().is_err());
    Ok(())
}

/// Load all, Previous and Next ask for the server pages the native window asked for.
#[test]
fn account_achievements_buttons_page_through_the_server_list() -> TestResult {
    use oteryn_client_runtime::account_achievements::{
        AccountAchievementRow, AccountAchievementsResult, Response,
    };
    let (mut app, mut commands, outbox) = capable()?;
    open_key(
        &mut app,
        crate::play::PlayLink::achievements_input,
        4,
        ctrl_shift(),
    )?;
    assert!(form_open(&app, "Account achievements — Ctrl+Shift+A")?);
    let page = |page: u32, has_more: bool| {
        Response::Page(AccountAchievementsResult {
            total_points: 0,
            fact_count: 0,
            page,
            has_more,
            rows: if has_more {
                (0..64)
                    .map(|i| AccountAchievementRow {
                        key: format!("oteryn:achievement/a{i}"),
                        name: format!("Award {i}"),
                        description: "Earned in play".into(),
                        grade: 1,
                        points: 1,
                        earned_at: 1,
                        secret: false,
                    })
                    .collect()
            } else {
                Vec::new()
            },
        })
    };
    outbox.bevy_achievements_result(&mut commands, &page(0, true));
    app.update();
    click(&mut app, Some(1))?;
    assert!(
        commands.try_recv().is_err() && !outbox.test_account_read_pending(),
        "no page before the first"
    );
    click(&mut app, Some(2))?;
    outbox.bevy_achievements_result(&mut commands, &page(1, false));
    app.update();
    click(&mut app, Some(2))?;
    assert!(
        commands.try_recv().is_err() && !outbox.test_account_read_pending(),
        "no page after the last"
    );
    click(&mut app, Some(1))?;
    outbox.bevy_achievements_result(&mut commands, &page(0, true));
    app.update();
    click(&mut app, Some(0))?;
    outbox
        .take_test_account_read(&mut commands, 0)
        .map_err(|error| error.to_string())?;
    Ok(())
}

#[test]
fn gap_0612_achievement_completion_filter_restarts_server_paging() -> TestResult {
    use oteryn_session::{Admission, Session, read_frame, test_support::wire, write_frame};
    use std::time::Duration;
    use wire::account_achievements::{
        AccountAchievementRow, AccountAchievementsResult, encode_account_achievements_result,
    };
    use wire::world_object as overlay;
    use wire::world_spatial as spatial;

    type WireError = Box<dyn std::error::Error + Send + Sync>;

    async fn wait_for(app: &App, page_name: Option<&str>) -> Result<(), WireError> {
        tokio::time::timeout(Duration::from_secs(3), async {
            loop {
                let panel =
                    with_link(app, |link| link.achievements_panel()).map_err(|e| e.to_string())?;
                let ready = match page_name {
                    None => panel.selected,
                    Some(name) => {
                        panel.pending.is_none()
                            && panel
                                .page
                                .as_ref()
                                .is_some_and(|page| page.rows.iter().any(|row| row.name == name))
                    }
                };
                if ready {
                    return Ok::<(), WireError>(());
                }
                tokio::task::yield_now().await;
            }
        })
        .await?
    }

    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| -> Result<(), WireError> {
            let runtime = oteryn_client_runtime::ClientRuntime::new()?;
            runtime.block_on(async {
                let (client, mut server) = tokio::io::duplex(65_536);
                let id = |n| {
                    [
                        1, 0x93, 0x4f, 0x10, 0x7c, 0, 0x70, n, 0x80, 0, 0, 0, 0, 0, 0, n,
                    ]
                };
                let caps =
                    &[wire::account_achievements::CAPABILITY_ACHIEVEMENT_COMPLETION_FILTER_V1];
                let (observed, mut commands) = tokio::sync::mpsc::unbounded_channel();
                let peer = tokio::spawn(async move {
                    read_frame(&mut server).await?;
                    write_frame(
                        &mut server,
                        &wire::encode_server_accepted(&wire::ServerAcceptedValue {
                            game_session_id: wire::GameSessionId::decode(&id(1))?,
                            world_id: wire::WorldId::decode(&id(2))?,
                            channel_id: wire::ChannelId::decode(&id(3))?,
                            connection_generation: 1,
                            current_server_sequence: 0,
                            next_command_id: 1,
                            schema_revision: 1,
                            selected_capabilities: caps,
                        })?,
                    )
                    .await?;
                    let spatial_payload =
                        spatial::encode_world_spatial(&spatial::WorldSpatialObservation {
                            content_generation: [7; 32],
                            actor_position: spatial::ActorPosition {
                                x: 100,
                                y: 100,
                                floor: 7,
                            },
                        });
                    let overlay_payload = overlay::encode_world_object_overlay_snapshot(&[])
                        .map_err(|e| format!("{e:?}"))?;
                    for frame in wire::encode_single_chunk_snapshot(
                        1,
                        1,
                        1,
                        &[
                            wire::DomainSnapshot {
                                domain_id: spatial::STATE_DOMAIN_WORLD_SPATIAL_VISIBILITY,
                                revision: 1,
                                snapshot_type: spatial::SNAPSHOT_TYPE_WORLD_SPATIAL_V1,
                                payload: &spatial_payload,
                            },
                            wire::DomainSnapshot {
                                domain_id: overlay::STATE_DOMAIN_WORLD_OBJECT_OVERLAY,
                                revision: 1,
                                snapshot_type: overlay::SNAPSHOT_TYPE_WORLD_OBJECT_OVERLAY_V1,
                                payload: &overlay_payload,
                            },
                        ],
                    )? {
                        write_frame(&mut server, &frame).await?;
                    }
                    for (i, page, count, name, secret) in [
                        (1, 0, 64, "Earned", true),
                        (2, 1, 1, "Earned secret", true),
                        (3, 0, 64, "Public goal", false),
                        (4, 1, 1, "Another public goal", false),
                        (5, 0, 64, "Earned again", true),
                    ] {
                        let frame = read_frame(&mut server).await?;
                        let command = wire::decode_wire_envelope(&frame)?.client_command(1)?;
                        assert_eq!(command.command_id, i);
                        observed.send((command.command_type, command.payload.to_vec()))?;
                        let result = AccountAchievementsResult {
                            page,
                            total_points: 42,
                            fact_count: 65,
                            has_more: count == 64,
                            rows: (0..count)
                                .map(|row| AccountAchievementRow {
                                    key: format!("oteryn:achievement/a{i}_{row}"),
                                    name: name.into(),
                                    description: "Achievement description".into(),
                                    grade: 1,
                                    points: 1,
                                    earned_at: if secret { 123 } else { 0 },
                                    secret,
                                })
                                .collect(),
                        };
                        let payload = encode_account_achievements_result(&result)
                            .map_err(|e| format!("{e:?}"))?;
                        write_frame(
                            &mut server,
                            &wire::encode_command_result(
                                1,
                                i + 1,
                                i,
                                CommandStatus::Accepted,
                                &payload,
                            )?,
                        )
                        .await?;
                    }
                    // Keep the admitted transport alive through the last UI assertion.
                    assert!(read_frame(&mut server).await.is_err());
                    Ok::<(), WireError>(())
                });
                let session = Session::admit(
                    client,
                    Admission {
                        appearance_items: None,
                        schema_revision: 1,
                        character_id: wire::CharacterId::decode(&id(4))?,
                        admission_material: b"achievements-filter",
                        client_build_id: "achievement-completion-filter-test",
                        supported_capabilities: caps,
                        deadline: Duration::from_secs(3),
                    },
                )
                .await?;
                let (mut app, _, _) = fixture().map_err(|e| e.to_string())?;
                let (link, incoming, outbox) = play_channel();
                link.use_shared_frontend();
                app.world_mut()
                    .non_send_mut::<HostOwner>()
                    .play
                    .as_mut()
                    .ok_or("play")?
                    .link = link;
                let task = tokio::spawn(crate::play::run_session(session, incoming, outbox));
                let actions = async {
                    wait_for(&app, None).await?;
                    open_key(
                        &mut app,
                        crate::play::PlayLink::achievements_input,
                        4,
                        ctrl_shift(),
                    )
                    .map_err(|e| e.to_string())?;
                    wait_for(&app, Some("Earned")).await?;
                    app.update();
                    click(&mut app, Some(2)).map_err(|e| e.to_string())?;
                    wait_for(&app, Some("Earned secret")).await?;
                    assert!(shown(&mut app).contains("Page 2"));
                    click(&mut app, Some(5)).map_err(|e| e.to_string())?;
                    wait_for(&app, Some("Public goal")).await?;
                    let text = shown(&mut app);
                    assert!(text.contains("42 points · 65 earned"));
                    assert!(text.contains("Page 1"));
                    assert!(text.contains("Public goal"));
                    assert!(!text.contains("Earned secret"));
                    click(&mut app, Some(2)).map_err(|e| e.to_string())?;
                    wait_for(&app, Some("Another public goal")).await?;
                    app.update();
                    click(&mut app, Some(4)).map_err(|e| e.to_string())?;
                    wait_for(&app, Some("Earned again")).await?;
                    assert!(shown(&mut app).contains("Page 1"));
                    for payload in [&[0][..], &[0, 8, 1], &[1], &[1, 8, 1], &[0]] {
                        assert_eq!(commands.try_recv()?, (6387, payload.to_vec()));
                    }
                    Ok::<(), WireError>(())
                }
                .await;
                drop(app);
                tokio::time::timeout(Duration::from_secs(3), task).await??;
                actions?;
                tokio::time::timeout(Duration::from_secs(3), peer).await???;
                Ok::<(), WireError>(())
            })?
        })?
        .join()
        .map_err(|_| "achievement completion filter scenario panicked")?
        .map_err(|e| e.to_string().into())
}

/// Select refuses an unknown hireling; the configuration buttons review store actions
/// 131-136 and Confirm buys the reviewed one.
#[test]
fn hireling_management_buttons_map_to_configuration_purchases() -> TestResult {
    use oteryn_client_runtime::cui3::store;
    let (mut app, mut commands, outbox) = capable()?;
    press(&mut app, 11, ctrl_shift())?;
    assert!(form_open(&app, "Hireling management")?);
    drain(&mut commands);
    outbox.bevy_hireling_configuration_priced();
    app.update();
    for row in ["9", "0", ""] {
        set(&mut app, 0, row);
        click(&mut app, Some(0))?;
        assert!(summary(&mut app).contains("Choose a hireling in the list"));
        assert_eq!(
            with_link(&app, |link| link.hireling_management_panel())?.identity,
            None
        );
    }
    set(&mut app, 0, "1");
    click(&mut app, Some(0))?;
    assert_eq!(
        with_link(&app, |link| link.hireling_management_panel())?.identity,
        Some(crate::play::Outbox::BEVY_HIRELING)
    );
    for (action, offer) in (5..).zip(["25438", "25437", "1001", "1002", "1003", "1004"]) {
        set(&mut app, 6, "Bella");
        click(&mut app, Some(action))?;
        assert!(
            commands.try_recv().is_err(),
            "button {action} bought unreviewed"
        );
        click(&mut app, Some(11))?;
        let PlayCommand::ServerMechanic(command) = commands.try_recv()? else {
            return Err(format!("button {action} purchase missing").into());
        };
        let (quote, _) = store::decode_purchase_request_with_hireling(&command.payload)
            .map_err(|error| format!("{error:?}"))?;
        assert_eq!(quote.offer_key, format!("store:hireling:{offer}"));
        outbox.bevy_feature_forms_answered();
        app.update();
    }
    Ok(())
}

#[path = "guild_bank_feedback_tests.rs"]
mod guild_bank_feedback_tests;

#[test]
fn oversized_replacements_reject_the_entire_form_action() -> TestResult {
    use crate::play::PlayLink;
    for (title, open, length, actions) in [
        (
            "Guild bank",
            PlayLink::guild_bank_open as fn(&PlayLink),
            8000,
            &[1, 2][..],
        ),
        ("Timed items", PlayLink::timed_item_open, 65, &[0]),
        ("House move-out", PlayLink::house_move_out_open, 513, &[1]),
        ("Training", PlayLink::training_open, 8000, &[1]),
        (
            "Character information",
            PlayLink::character_info_open,
            8000,
            &[0],
        ),
        ("Guild wars", PlayLink::guild_war_open, 8000, &[0]),
        ("Staff authorized actions", PlayLink::staff_open, 8193, &[0]),
    ] {
        let (mut app, mut commands, _) = capable()?;
        with_link(&app, |link| {
            if title == "Guild bank" {
                link.guild_bank_edit(1, "100".into());
            }
            open(link);
        })?;
        app.update();
        let form = with_link(&app, |link| {
            FeatureForm::all()
                .iter()
                .copied()
                .find(|form| form.title(link) == title)
        })?
        .ok_or("missing form")?;
        let before = with_link(&app, |link| link.feature_form_view(form))?;
        assert!(before.open && !before.pending, "{title}");
        drain(&mut commands);
        // A valid sibling draft makes partial application observable even when
        // the feature would refuse the command for a separate reason.
        set(&mut app, 0, "01010101010171018101010101010101");
        // The move-out date is chosen, so its one typed text is the house.
        let field = usize::from(title != "House move-out");
        set(&mut app, field, &"9".repeat(length));
        for &action in actions {
            click(&mut app, Some(action))?;
            assert!(commands.try_recv().is_err(), "{title} action {action}");
            let told = with_link(&app, |link| link.take_window_notices())?.pop_back();
            assert_eq!(told.ok_or(title)?.text, "The text is too long.");
            let after = with_link(&app, |link| link.feature_form_view(form))?;
            assert_eq!(after.fields, before.fields, "{title} action {action}");
            assert_eq!(after.text, before.text, "{title} action {action}");
        }
    }
    Ok(())
}

#[path = "account_achievement_tests.rs"]
mod account_achievements;
