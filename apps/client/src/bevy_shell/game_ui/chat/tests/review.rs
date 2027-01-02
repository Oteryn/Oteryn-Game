use super::super::commands::{Tab, select};
use super::super::*;
use super::message_menu_fixture;
use crate::combat_input::PlayCommand;
use crate::play::{Outbox, PlayLink, feature_0007_chat::protocol::bevy_chat_fixture, play_channel};
use bevy::{
    ecs::system::RunSystemOnce,
    input::{
        ButtonState,
        keyboard::{Key, KeyboardInput},
    },
    input_focus::{FocusCause, InputFocus},
    text::{EditableText, TextEdit},
    ui::{ComputedNode, UiGlobalTransform},
    ui_widgets::Activate,
};
use oteryn_client_ui::chat::{ChannelTab, ComposerMode};
use oteryn_session::{ChatIntent, ChatLine, ChatRoomSet};
use tokio::sync::mpsc::UnboundedReceiver;

type TestResult<T = ()> = Result<T, Box<dyn std::error::Error>>;

fn fixture() -> TestResult<(App, UnboundedReceiver<PlayCommand>, Outbox)> {
    let mut app = message_menu_fixture()?;
    let (link, commands, outbox) = play_channel();
    bevy_chat_fixture(&outbox, ChatRoomSet::default(), Vec::new());
    app.world_mut()
        .non_send_mut::<HostOwner>()
        .play
        .as_mut()
        .ok_or("play")?
        .link = link;
    self::link(&app)?.open_chat();
    app.update();
    Ok((app, commands, outbox))
}
fn link(app: &App) -> TestResult<&PlayLink> {
    let owner = app.world().non_send::<HostOwner>();
    Ok(&owner.play.as_ref().ok_or("play")?.link)
}
fn field(app: &mut App, wanted: Field) -> TestResult<Entity> {
    Ok(app
        .world_mut()
        .query::<(Entity, &Field)>()
        .iter(app.world())
        .find_map(|(entity, field)| (*field == wanted).then_some(entity))
        .ok_or("field")?)
}
fn single<C: Component>(app: &mut App) -> TestResult<Entity> {
    Ok(app
        .world_mut()
        .query_filtered::<Entity, With<C>>()
        .single(app.world())?)
}
fn control(app: &mut App, wanted: impl Fn(&Action) -> bool) -> TestResult<Entity> {
    Ok(app
        .world_mut()
        .query::<(Entity, &Control)>()
        .iter(app.world())
        .find_map(|(entity, control)| wanted(&control.action).then_some(entity))
        .ok_or("control")?)
}
fn set_value(app: &mut App, entity: Entity, value: &str) -> TestResult {
    app.world_mut()
        .get_mut::<EditableText>(entity)
        .ok_or("editor")?
        .editor_mut()
        .set_text(value);
    Ok(())
}
fn press_enter(app: &mut App) {
    app.world_mut().write_message(KeyboardInput {
        key_code: KeyCode::Enter,
        logical_key: Key::Enter,
        state: ButtonState::Pressed,
        text: None,
        repeat: false,
        window: Entity::PLACEHOLDER,
    });
}
/// A scrollable node whose content is ten times its height.
fn long_content(app: &mut App, entity: Entity, position: f32) {
    app.world_mut().entity_mut(entity).insert((
        ComputedNode {
            size: Vec2::new(100., 100.),
            content_size: Vec2::new(100., 1000.),
            inverse_scale_factor: 1.,
            ..default()
        },
        ScrollPosition(Vec2::new(0., position)),
    ));
}
fn scrolled(app: &App, entity: Entity) -> TestResult<Vec2> {
    Ok(app.world().get::<ScrollPosition>(entity).ok_or("scroll")?.0)
}
fn line(text: &str) -> ChatLine {
    ChatLine::Private {
        speaker_name: "Sender".into(),
        text: text.into(),
    }
}

#[test]
fn open_button_confirms_selected_channel_without_a_private_name() -> TestResult {
    let (mut app, _commands, _outbox) = fixture()?;
    link(&app)?.chat_channel_dialog_open();
    let index = link(&app)?
        .chat_dialog_entries()
        .len()
        .checked_sub(1)
        .ok_or("NPC entry")?;
    link(&app)?.chat_channel_dialog_select(index);
    app.update();
    let name = field(&mut app, Field::Recipient)?;
    assert_eq!(app.world().resource::<InputFocus>().get(), Some(name));
    let button = control(&mut app, |action| matches!(action, Action::Conversation))?;
    app.world_mut().trigger(Activate { entity: button });
    app.update();
    let panel = link(&app)?.chat_panel();
    assert!(!panel.console.dialog.open);
    assert_eq!(panel.console.current, Some(ChannelTab::Npc));
    Ok(())
}

/// The server replaces the list of guild chats that this character may visit.
fn guest_guilds(app: &App, guilds: &[u8]) -> TestResult {
    use oteryn_client_ui::chat_guild_guest::{GuestRoom, replace_rooms};
    let rooms = guilds.iter().map(|guild| GuestRoom {
        guild: [*guild; 16],
        name: format!("Guild {guild}"),
    });
    crate::play::feature_0007_chat::protocol::edit_chat_fixture(link(app)?, |panel| {
        replace_rooms(&mut panel.console, rooms.collect());
    });
    Ok(())
}

#[test]
fn a_refreshed_channel_list_never_opens_another_entry_than_the_chosen_one() -> TestResult {
    let (mut app, _commands, _outbox) = fixture()?;
    let chosen = ChannelEntry::Local(ChannelTab::GuildGuest([1; 16]));
    for (refreshed, opens) in [([2, 3], false), ([2, 1], true)] {
        guest_guilds(&app, &[1])?;
        link(&app)?.chat_channel_dialog_open();
        let index = link(&app)?
            .chat_dialog_entries()
            .iter()
            .position(|entry| *entry == chosen)
            .ok_or("guild row")?;
        link(&app)?.chat_channel_dialog_select(index);
        app.update();
        let button = control(&mut app, |action| matches!(action, Action::Conversation))?;
        // Once before the dialog draws the new list and once after it.
        guest_guilds(&app, &refreshed)?;
        if !opens {
            app.world_mut().trigger(Activate { entity: button });
            assert!(link(&app)?.chat_panel().console.dialog.open);
        }
        app.update();
        app.world_mut().trigger(Activate { entity: button });
        let console = link(&app)?.chat_panel().console;
        assert_eq!(console.dialog.open, !opens);
        let opened = opens.then_some(ChannelTab::GuildGuest([1; 16]));
        assert_eq!(console.current, opened);
        link(&app)?.chat_channel_dialog_cancel();
        app.update();
    }
    Ok(())
}

#[test]
fn a_reopened_channel_dialog_has_an_empty_name() -> TestResult {
    let (mut app, _commands, _outbox) = fixture()?;
    link(&app)?.chat_channel_dialog_open();
    app.update();
    let name = field(&mut app, Field::Recipient)?;
    set_value(&mut app, name, "Old name")?;
    link(&app)?.chat_channel_dialog_cancel();
    app.update();
    link(&app)?.chat_channel_dialog_open();
    app.update();
    let editor = app.world().get::<EditableText>(name).ok_or("editor")?;
    assert_eq!(editor.value(), "");
    Ok(())
}

#[test]
fn auto_mode_enter_with_an_edit_in_the_same_frame_still_sends() -> TestResult {
    let (mut app, mut commands, _outbox) = fixture()?;
    link(&app)?.chat_set_mode(ComposerMode::Auto);
    app.update();
    let editor = field(&mut app, Field::Message)?;
    set_value(&mut app, editor, "pasted")?;
    app.world_mut()
        .resource_mut::<InputFocus>()
        .set(editor, FocusCause::Navigated);
    app.update();
    app.update();
    let mut text = app
        .world_mut()
        .get_mut::<EditableText>(editor)
        .ok_or("editor")?;
    text.queue_edit(TextEdit::TextEnd(false));
    text.queue_edit(TextEdit::Insert("!".into()));
    press_enter(&mut app);
    app.update();
    app.update();
    let sent = std::iter::from_fn(|| commands.try_recv().ok()).find_map(|command| match command {
        PlayCommand::ChatComposer(intent, _) => Some(intent),
        _ => None,
    });
    assert!(matches!(sent, Some(ChatIntent::Say { ref text, .. }) if text == "pasted!"));
    assert_eq!(app.world().resource::<InputFocus>().get(), None);
    Ok(())
}

#[test]
fn enter_after_clicking_a_transcript_row_focuses_the_input() -> TestResult {
    let (mut app, _commands, outbox) = fixture()?;
    bevy_chat_fixture(&outbox, ChatRoomSet::default(), vec![line("row")]);
    app.update();
    let row = *app
        .world()
        .resource::<ChatState>()
        .row_entities
        .last()
        .ok_or("row")?;
    app.world_mut()
        .resource_mut::<InputFocus>()
        .set(row, FocusCause::Pressed);
    press_enter(&mut app);
    app.update();
    let editor = field(&mut app, Field::Message)?;
    assert_eq!(app.world().resource::<InputFocus>().get(), Some(editor));
    Ok(())
}

#[test]
fn the_typing_indicator_stays_stopped_while_a_send_waits() -> TestResult {
    let (mut app, mut commands, outbox) = fixture()?;
    crate::play::feature_0233_player_typing::protocol::bevy_typing_fixture(&outbox);
    let editor = field(&mut app, Field::Message)?;
    app.world_mut()
        .resource_mut::<InputFocus>()
        .set(editor, FocusCause::Navigated);
    set_value(&mut app, editor, "hello")?;
    app.update();
    while let Ok(command) = commands.try_recv() {
        if let PlayCommand::PlayerTyping(command) = command {
            crate::play::feature_0233_player_typing::protocol::bevy_typing_result(
                &outbox,
                command,
                oteryn_session::CommandStatus::Accepted,
            );
        }
    }
    app.update();
    // Past the start rate gate, so nothing but the fix holds a restart back.
    std::thread::sleep(std::time::Duration::from_millis(600));
    press_enter(&mut app);
    let mut typing = Vec::new();
    for _ in 0..3 {
        app.update();
        while let Ok(command) = commands.try_recv() {
            if let PlayCommand::PlayerTyping(command) = command {
                typing.push(command.typing);
                crate::play::feature_0233_player_typing::protocol::bevy_typing_result(
                    &outbox,
                    command,
                    oteryn_session::CommandStatus::Accepted,
                );
            }
        }
    }
    assert_eq!(typing, [false]);
    Ok(())
}

#[test]
fn switching_tabs_shows_the_end_of_the_new_tab() -> TestResult {
    let (mut app, _commands, _outbox) = fixture()?;
    let history = single::<HistoryScroll>(&mut app)?;
    long_content(&mut app, history, 0.);
    link(&app)?.chat_open_entry(&ChannelEntry::Local(ChannelTab::ServerLog));
    app.update();
    assert!(scrolled(&app, history)?.y >= 900.);
    Ok(())
}

#[test]
fn the_mirrored_tab_follows_new_messages_and_scales_with_the_chat() -> TestResult {
    let (mut app, _commands, outbox) = fixture()?;
    assert!(link(&app)?.chat_console_mirror());
    app.update();
    let pane = single::<MirrorPane>(&mut app)?;
    long_content(&mut app, pane, 900.);
    bevy_chat_fixture(&outbox, ChatRoomSet::default(), vec![line("newest")]);
    app.update();
    assert!(scrolled(&app, pane)?.y > 900.);

    let mut scale = crate::bevy_shell::gameplay_dialogs::scale::ModuleScale::default();
    scale.set(
        crate::bevy_shell::gameplay_dialogs::scale::Module::Chat,
        1.5,
    );
    app.insert_resource(scale);
    app.update();
    let node = app.world().get::<Node>(pane).ok_or("pane")?;
    assert_eq!(node.top, px(widgets::TAB_HEIGHT * 1.5 + 2.));
    assert_eq!(node.bottom, px(widgets::INPUT_HEIGHT * 1.5 + 6.));

    // Another mirrored tab starts at its end, wherever the last one was left.
    long_content(&mut app, pane, 0.);
    link(&app)?.chat_open_entry(&ChannelEntry::Local(ChannelTab::ServerLog));
    assert!(link(&app)?.chat_console_mirror());
    app.update();
    assert!(scrolled(&app, pane)?.y >= 900.);
    Ok(())
}

#[test]
fn a_newly_selected_tab_is_scrolled_into_view() -> TestResult {
    let (mut app, _commands, _outbox) = fixture()?;
    link(&app)?.chat_open_entry(&ChannelEntry::Local(ChannelTab::ServerLog));
    app.update();
    select(link(&app)?, &Tab::Fixed(ConsoleTab::All));
    app.update();
    let tab = Tab::Channel(ChannelTab::ServerLog);
    select(link(&app)?, &tab);
    app.update();
    let strip = single::<Tabs>(&mut app)?;
    let button = control(
        &mut app,
        |action| matches!(action, Action::Tab(held) if *held == tab),
    )?;
    for (entity, width, center) in [(strip, 100., 50.), (button, 60., 200.)] {
        app.world_mut().entity_mut(entity).insert((
            ComputedNode {
                size: Vec2::new(width, 18.),
                inverse_scale_factor: 1.,
                ..default()
            },
            UiGlobalTransform::from_translation(Vec2::new(center, 0.)),
        ));
    }
    app.update();
    // The tab's right edge (230) comes to the strip's right edge (100).
    assert_eq!(scrolled(&app, strip)?.x, 130.);

    // Manually scrolling away must not retrigger reveal on the next frame.
    app.world_mut()
        .entity_mut(strip)
        .insert(ScrollPosition::default());
    app.update();
    assert_eq!(scrolled(&app, strip)?.x, 0.);

    // Narrowing the dock reveals the same selected channel again. Its start
    // (170) stays visible when the tab no longer fits in the 40px viewport.
    app.world_mut().entity_mut(strip).insert((
        ComputedNode {
            size: Vec2::new(40., 18.),
            inverse_scale_factor: 1.,
            ..default()
        },
        UiGlobalTransform::from_translation(Vec2::new(20., 0.)),
    ));
    app.update();
    assert_eq!(scrolled(&app, strip)?.x, 170.);
    Ok(())
}

#[test]
fn the_guild_tab_shows_the_message_of_the_day() -> TestResult {
    let (mut app, _commands, _outbox) = fixture()?;
    let mut panel = oteryn_client_ui::chat::ChatPanel {
        selected: true,
        open: true,
        guild_selected: true,
        guild: oteryn_session::GuildRoomState::Member {
            guild_id: [1; 16],
            rank: 1,
            motd: "Hail".into(),
        },
        guild_motd_notice: Some("Hail".into()),
        ..default()
    };
    panel.console.open_channel(ChannelTab::Guild);
    let mut cleared = panel.clone();
    cleared.clear_current_transcript();
    app.world_mut()
        .run_system_once(move |mut commands: Commands, skins: Res<Skins>| {
            for row in widgets::transcript_rows(&cleared) {
                widgets::message_row(&mut commands, &skins, 1, &row);
            }
        })
        .map_err(|error| format!("cleared rows: {error:?}"))?;
    assert!(
        !app.world_mut()
            .query::<&EditableText>()
            .iter(app.world())
            .any(|text| text.value().to_string().contains("Message of the Day"))
    );
    app.world_mut()
        .run_system_once(move |mut commands: Commands, skins: Res<Skins>| {
            for row in widgets::transcript_rows(&panel) {
                widgets::message_row(&mut commands, &skins, 1, &row);
            }
        })
        .map_err(|error| format!("rows: {error:?}"))?;
    assert!(
        app.world_mut()
            .query::<&EditableText>()
            .iter(app.world())
            .any(|text| text
                .value()
                .to_string()
                .contains("Message of the Day: Hail"))
    );
    Ok(())
}

#[test]
fn report_is_offered_only_when_a_report_can_open() -> TestResult {
    use crate::bevy_shell::gameplay_dialogs::popup::PopupScrim;
    use bevy::picking::{
        backend::HitData,
        events::Pointer,
        pointer::{Location, PointerButton, PointerId},
    };
    let (mut app, _commands, outbox) = fixture()?;
    bevy_chat_fixture(&outbox, ChatRoomSet::default(), vec![line("row")]);
    app.update();
    let pointer = || {
        Pointer::new(
            PointerId::Mouse,
            Location {
                target: bevy::camera::NormalizedRenderTarget::None {
                    width: 100,
                    height: 100,
                },
                position: Vec2::ZERO,
            },
        )
    };
    let offered = |app: &mut App| -> TestResult<bool> {
        let row = *app
            .world()
            .resource::<ChatState>()
            .row_entities
            .last()
            .ok_or("row")?;
        app.world_mut().trigger(PointerClick {
            entity: row,
            pointer: pointer(),
            button: PointerButton::Secondary,
            hit: HitData::new(Entity::PLACEHOLDER, 0., None, None),
            duration: std::time::Duration::ZERO,
            count: 1,
        });
        app.update();
        let found = app
            .world_mut()
            .query::<&Text>()
            .iter(app.world())
            .any(|text| text.0 == "Report Sender");
        // The open menu covers the rows: a click outside closes it on the press.
        let scrim = app
            .world_mut()
            .query_filtered::<Entity, With<PopupScrim>>()
            .single(app.world())?;
        app.world_mut().trigger(PointerPress {
            entity: scrim,
            pointer: pointer(),
            button: PointerButton::Primary,
            hit: HitData::new(Entity::PLACEHOLDER, 0., None, None),
            count: 1,
        });
        app.update();
        assert!(app.world().resource::<ChatState>().menu.is_none());
        Ok(found)
    };
    assert!(!offered(&mut app)?);
    outbox.bevy_bug_report_selected();
    assert!(offered(&mut app)?);
    Ok(())
}

/// A paste was still on its way when the conversation ended: the line is for that NPC only.
#[test]
fn a_line_for_an_npc_that_left_is_neither_said_aloud_nor_told_to_another() -> TestResult {
    use bevy::clipboard::ClipboardRead;
    use oteryn_session::{AppliedDelta, EntityRef, SessionEvent, npc_service};
    use std::sync::{Arc, Mutex};
    let npc = |identity| EntityRef {
        identity: [identity; 16],
        generation: 2,
    };
    for next in [None, Some(npc(8)), Some(npc(9))] {
        let (mut app, mut commands, outbox) = fixture()?;
        outbox.bevy_npc_dialogue_supported();
        let talk = |sequence, open: Option<EntityRef>| {
            outbox.push(vec![SessionEvent::NpcConversation(AppliedDelta {
                server_sequence: sequence,
                base_revision: sequence - 1,
                new_revision: sequence,
                value: npc_service::NpcConversation {
                    open: open.map(|npc| (npc, npc_service::NpcConversationState::Open)),
                    lines: vec!["Welcome!".into()],
                },
            })]);
        };
        talk(1, Some(npc(9)));
        link(&app)?.chat_open_entry(&ChannelEntry::Local(ChannelTab::Npc));
        app.update();
        let editor = field(&mut app, Field::Message)?;
        set_value(&mut app, editor, "deposit all")?;
        app.world_mut()
            .resource_mut::<InputFocus>()
            .set(editor, FocusCause::Navigated);
        app.update();
        let paste = Arc::new(Mutex::new(None));
        app.world_mut()
            .get_mut::<EditableText>(editor)
            .ok_or("editor")?
            .pending_paste = Some(ClipboardRead::Pending(Arc::clone(&paste)));
        press_enter(&mut app);
        app.update();
        talk(2, next);
        *paste.lock().map_err(|_| "clipboard lock")? = Some(Ok(" now".to_owned()));
        for _ in 0..3 {
            app.update();
        }
        let mut told = Vec::new();
        while let Ok(command) = commands.try_recv() {
            match command {
                PlayCommand::NpcTalk(intent) => told.push(intent.npc_actor),
                PlayCommand::ChatComposer(..) | PlayCommand::ChatPublic(_) => {
                    return Err("the line was said aloud".into());
                }
                _ => {}
            }
        }
        let expected: Vec<_> = next.filter(|next| *next == npc(9)).into_iter().collect();
        assert_eq!(told, expected);
    }
    Ok(())
}

/// Ctrl+O works beside the options, and its window with it: the name, Enter and Cancel.
#[test]
fn the_channel_picker_works_above_the_open_options() -> TestResult {
    let (mut app, _commands, _outbox) = fixture()?;
    app.world_mut().non_send_mut::<HostOwner>().open_graphics();
    assert!(app.world().non_send::<HostOwner>().modal_active());
    link(&app)?.chat_channel_dialog_open();
    app.update();
    app.update();
    let name = field(&mut app, Field::Recipient)?;
    assert!(
        app.world()
            .get::<bevy::ui::InteractionDisabled>(name)
            .is_none()
    );
    assert_eq!(app.world().resource::<InputFocus>().get(), Some(name));
    set_value(&mut app, name, "Alice")?;
    press_enter(&mut app);
    app.update();
    let console = link(&app)?.chat_panel().console;
    assert!(!console.dialog.open);
    assert_eq!(
        console.current,
        Some(ChannelTab::Conversation("Alice".into()))
    );

    link(&app)?.chat_channel_dialog_open();
    app.update();
    let cancel = control(&mut app, |action| matches!(action, Action::ChannelCancel))?;
    app.world_mut().trigger(Activate { entity: cancel });
    assert!(!link(&app)?.chat_panel().console.dialog.open);
    Ok(())
}
