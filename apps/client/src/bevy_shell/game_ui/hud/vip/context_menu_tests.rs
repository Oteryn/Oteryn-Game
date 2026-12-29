use super::tests::{CONTACTS, click, control, publish, secondary_click};
use super::*;
use oteryn_session::VipPresenceStatus;

type TestResult = Result<(), Box<dyn std::error::Error>>;

#[test]
fn vip_rows_reserve_primary_for_messaging_and_keyboard_activation_opens_edit() -> TestResult {
    use bevy::picking::{
        backend::HitData,
        events::{Pointer, PointerClick},
        pointer::{Location, PointerButton, PointerId},
    };
    use bevy::{
        input::keyboard::{Key, KeyboardInput},
        input_focus::FocusedInput,
    };
    let (mut app, _, outbox) = super::super::tests::app()?;
    app.init_resource::<bevy::input_focus::InputFocus>()
        .add_plugins(bevy::ui_widgets::ButtonPlugin);
    publish(&outbox, CONTACTS, 4, VipPresenceStatus::Online);
    app.update();
    let entity = control(&mut app, |a| matches!(a, Action::Edit(73)))?;
    app.world_mut().trigger(PointerClick {
        entity,
        pointer: Pointer::new(
            PointerId::Mouse,
            Location {
                target: bevy::camera::NormalizedRenderTarget::None {
                    width: 100,
                    height: 100,
                },
                position: Vec2::ZERO,
            },
        ),
        button: PointerButton::Primary,
        hit: HitData::new(Entity::PLACEHOLDER, 0., None, None),
        duration: std::time::Duration::ZERO,
        count: 1,
    });
    app.update();
    assert!(app.world().resource::<State>().draft.is_none());
    for key_code in [KeyCode::Enter, KeyCode::Space] {
        app.world_mut().trigger(FocusedInput::new(
            entity,
            KeyboardInput {
                key_code,
                logical_key: Key::Enter,
                state: bevy::input::ButtonState::Pressed,
                text: None,
                repeat: false,
                window: Entity::PLACEHOLDER,
            },
            Entity::PLACEHOLDER,
        ));
        app.update();
        assert!(app.world().resource::<State>().draft.is_some());
        click(&mut app, |a| matches!(a, Action::Cancel(_)))?;
    }
    Ok(())
}

#[test]
fn vip_list_actions_open_from_the_right_click_menu_without_a_header() -> TestResult {
    let (mut app, _commands, outbox) = super::super::tests::app()?;
    publish(&outbox, CONTACTS, 4, VipPresenceStatus::Online);
    app.update();
    let region = app
        .world()
        .resource::<crate::bevy_shell::game_ui::GameRegions>()
        .vip;
    let mut texts = Vec::new();
    let mut stack = vec![region];
    while let Some(entity) = stack.pop() {
        if let Some(text) = app.world().get::<Text>(entity) {
            texts.push(text.0.clone());
        }
        stack.extend(app.world().get::<Children>(entity).into_iter().flatten());
    }
    for header in ["VIP", "↻", "Groups"] {
        assert!(!texts.iter().any(|text| text == header), "{header}");
    }
    let menu = app
        .world_mut()
        .query_filtered::<Entity, With<view::ListMenu>>()
        .single(app.world())?;
    let display = |app: &App| app.world().get::<Node>(menu).map(|node| node.display);
    assert_eq!(display(&app), Some(Display::None));
    let list = app
        .world_mut()
        .query_filtered::<Entity, With<List>>()
        .single(app.world())?;
    assert!(
        app.world()
            .get::<crate::bevy_shell::ui::window_layout::ContentMenu>(list)
            .is_some()
    );
    let blank = app.world_mut().spawn((Node::default(), ChildOf(list))).id();
    app.world_mut().trigger(secondary_click(blank));
    app.update();
    assert_eq!(display(&app), Some(Display::Flex));
    let entries: Vec<String> = app
        .world()
        .get::<Children>(menu)
        .ok_or("menu entries")?
        .iter()
        .filter_map(|entry| app.world().get::<Name>(entry))
        .map(|name| name.as_str().to_owned())
        .collect();
    assert_eq!(
        entries,
        [
            "vip.add",
            "vip.groups.add",
            "vip.next",
            "vip.refresh",
            "vip.close",
            "vip.sort",
            "vip.hide_offline",
            "vip.grouped",
        ]
    );
    click(&mut app, |action| matches!(action, Action::Sort))?;
    assert_eq!(display(&app), Some(Display::None));
    Ok(())
}

#[test]
fn swapped_contact_and_list_context_clicks() -> TestResult {
    use bevy::picking::pointer::PointerButton;
    let (mut app, _, outbox) = super::super::tests::app()?;
    publish(&outbox, CONTACTS, 4, VipPresenceStatus::Online);
    app.world_mut()
        .non_send_mut::<HostOwner>()
        .settings
        .preferences
        .swap_mouse_buttons = true;
    app.update();
    app.update();
    let row = control(&mut app, |action| matches!(action, Action::Edit(73)))?;
    let mut click = secondary_click(row);
    click.count = 2;
    app.world_mut().trigger(click);
    assert_eq!(
        app.world()
            .non_send::<HostOwner>()
            .play
            .as_ref()
            .ok_or("play")?
            .link
            .chat_panel()
            .console
            .current,
        Some(oteryn_client_ui::chat::ChannelTab::Conversation(
            "Alice".into()
        ))
    );
    assert!(
        app.world()
            .resource::<presentation::Preferences>()
            .context
            .is_none()
    );
    let mut click = secondary_click(row);
    click.button = PointerButton::Primary;
    app.world_mut().trigger(click);
    assert!(
        app.world()
            .resource::<presentation::Preferences>()
            .context
            .is_some()
    );
    let list = app
        .world_mut()
        .query_filtered::<Entity, With<List>>()
        .single(app.world())?;
    let mut click = secondary_click(list);
    click.button = PointerButton::Primary;
    app.world_mut().trigger(click);
    app.update();
    assert_eq!(
        app.world_mut()
            .query_filtered::<&Node, With<view::ListMenu>>()
            .single(app.world())?
            .display,
        Display::Flex
    );
    Ok(())
}

#[test]
fn vip_private_channel_shortcuts_send_selected_name() -> TestResult {
    use oteryn_client_runtime::chat_private_channel::{ChatIntent, PrivateChannelIntent};
    for (label, expected) in [
        (
            "vip.channel.invite",
            PrivateChannelIntent::Invite {
                name: "Alice".into(),
            },
        ),
        (
            "vip.channel.exclude",
            PrivateChannelIntent::Exclude {
                name: "Alice".into(),
            },
        ),
    ] {
        let (mut app, mut commands, outbox) = super::super::tests::app()?;
        outbox.bevy_vip_owned_channel();
        let draft = "Someone else";
        app.world()
            .non_send::<HostOwner>()
            .play
            .as_ref()
            .ok_or("play")?
            .link
            .chat_private_name(draft.into());
        publish(&outbox, CONTACTS, 4, VipPresenceStatus::Online);
        app.update();
        let row = control(&mut app, |action| matches!(action, Action::Edit(73)))?;
        app.world_mut().trigger(secondary_click(row));
        app.update();
        let button = app
            .world_mut()
            .query::<(Entity, &Name)>()
            .iter(app.world())
            .find_map(|(id, name)| (name.as_str() == label).then_some(id))
            .ok_or("channel shortcut")?;
        app.world_mut().trigger(Activate { entity: button });
        assert!(std::iter::from_fn(|| commands.try_recv().ok()).any(|command| matches!(command,
            crate::combat_input::PlayCommand::ChatPublic(ChatIntent::PrivateChannel(intent)) if intent == expected)));
        assert_eq!(
            app.world()
                .non_send::<HostOwner>()
                .play
                .as_ref()
                .ok_or("play")?
                .link
                .chat_private_panel()
                .name,
            draft
        );
    }
    Ok(())
}

#[test]
fn vip_copy_places_contact_name_on_clipboard() -> TestResult {
    let (mut app, _, outbox) = super::super::tests::app()?;
    app.init_resource::<bevy::clipboard::Clipboard>();
    publish(&outbox, CONTACTS, 4, VipPresenceStatus::Online);
    app.update();
    let row = control(&mut app, |action| matches!(action, Action::Edit(73)))?;
    app.world_mut().trigger(secondary_click(row));
    app.update();
    let button = app
        .world_mut()
        .query::<(Entity, &Name)>()
        .iter(app.world())
        .find_map(|(id, name)| (name.as_str() == "vip.copy").then_some(id))
        .ok_or("copy name")?;
    app.world_mut().trigger(Activate { entity: button });
    assert!(
        app.world().resource::<State>().clipboard_feedback.is_none(),
        "native write ran inline with button activation"
    );
    app.update();
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    while app.world().resource::<State>().clipboard_feedback.is_none() {
        assert!(
            std::time::Instant::now() < deadline,
            "clipboard worker did not finish"
        );
        app.update();
        std::thread::yield_now();
    }
    let value = app
        .world_mut()
        .resource_mut::<bevy::clipboard::Clipboard>()
        .fetch_text()
        .poll_result()
        .ok_or("clipboard read")?;
    let feedback = match value {
        Ok(value) => {
            assert_eq!(value, "Alice");
            "Copied Alice"
        }
        Err(bevy::clipboard::ClipboardError::ClipboardNotSupported) => {
            "Could not copy Alice to the clipboard"
        }
        Err(error) => return Err(error.into()),
    };
    assert!(
        app.world_mut()
            .query_filtered::<&Text, With<Message>>()
            .iter(app.world())
            .any(|text| text.0 == feedback)
    );
    Ok(())
}

#[test]
fn vip_group_switch_shows_each_membership_and_restores_flat_rows() -> TestResult {
    let (mut app, _, outbox) = super::super::tests::app()?;
    let contacts = CONTACTS.replace("[1]", "[1,2]").replace(
        r#""name":"Friends"}"#,
        r#""name":"Guild"},{"group":2,"name":"Friends"}"#,
    );
    publish(&outbox, &contacts, 4, VipPresenceStatus::Online);
    app.update();
    let toggle = app
        .world_mut()
        .query::<(Entity, &Name)>()
        .iter(app.world())
        .find_map(|(entity, name)| (name.as_str() == "vip.grouped").then_some(entity))
        .ok_or("group toggle")?;
    let list = app
        .world_mut()
        .query_filtered::<Entity, With<List>>()
        .single(app.world())?;
    for grouped in [true, false] {
        app.world_mut().trigger(secondary_click(list));
        app.update();
        app.world_mut().trigger(Activate { entity: toggle });
        app.update();
        app.update();
        let names: Vec<_> = app
            .world_mut()
            .query_filtered::<&Text, With<VipNameLabel>>()
            .iter(app.world())
            .map(|t| t.0.clone())
            .collect();
        if grouped {
            let world = app.world();
            let order: Vec<_> = world
                .get::<Children>(list)
                .ok_or("list children")?
                .iter()
                .filter_map(|row| {
                    if world.get::<presentation::GroupHeading>(row).is_some() {
                        return Some(row);
                    }
                    let children = world.get::<Children>(row)?;
                    children
                        .iter()
                        .find(|child| world.get::<VipNameLabel>(*child).is_some())
                })
                .filter_map(|id| world.get::<Text>(id).map(|text| text.0.as_str()))
                .collect();
            assert_eq!(
                order,
                ["Friends", "Alice", "Guild", "Alice", "No Group", "Bob"]
            );
        } else {
            assert_eq!(names.len(), 2);
            let world = app.world_mut();
            let mut headings = world.query::<&presentation::GroupHeading>();
            assert_eq!(headings.iter(world).count(), 0);
            assert!(names.iter().any(|n| n == "Alice"));
        }
    }
    Ok(())
}

#[test]
fn vip_grouped_edit_updates_icon_and_membership_together() -> TestResult {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| -> Result<(), String> {
            let (mut app, _, outbox) = super::super::tests::app().map_err(|err| err.to_string())?;
            app.world_mut()
                .non_send_mut::<HostOwner>()
                .settings
                .preferences
                .vip_list
                .grouped = true;
            publish(&outbox, CONTACTS, 4, VipPresenceStatus::Online);
            app.update();

            let updated = CONTACTS.replace(
                r#""icon":2,"notify":true,"groups":[1]"#,
                r#""icon":3,"notify":true,"groups":[]"#,
            );
            publish(&outbox, &updated, 5, VipPresenceStatus::Online);
            assert!(
                std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| app.update())).is_ok(),
                "projecting the grouped VIP edit must not panic"
            );

            let world = app.world_mut();
            let groups: Vec<_> = world
                .query::<&Row>()
                .iter(world)
                .filter(|row| row.entry == 73)
                .map(|row| row.group)
                .collect();
            assert_eq!(groups, [None]);
            let icons: Vec<_> = world
                .query::<(&VipMetadata, &Text)>()
                .iter(world)
                .filter(|(role, _)| role.entry == 73 && !role.description)
                .map(|(_, text)| text.0.as_str())
                .collect();
            assert_eq!(icons, ["ϟ"]);
            Ok(())
        })?
        .join()
        .unwrap_or_else(|panic| std::panic::resume_unwind(panic))?;
    Ok(())
}

#[test]
fn vip_copy_result_shows_over_an_earlier_refusal() -> TestResult {
    let (mut app, _, outbox) = super::super::tests::app()?;
    app.init_resource::<bevy::clipboard::Clipboard>();
    publish(&outbox, CONTACTS, 4, VipPresenceStatus::Online);
    app.update();
    outbox.bevy_vip_refusal_fixture(2);
    app.update();
    let row = control(&mut app, |action| matches!(action, Action::Edit(73)))?;
    app.world_mut().trigger(secondary_click(row));
    app.update();
    let button = app
        .world_mut()
        .query::<(Entity, &Name)>()
        .iter(app.world())
        .find_map(|(id, name)| (name.as_str() == "vip.copy").then_some(id))
        .ok_or("copy name")?;
    app.world_mut().trigger(Activate { entity: button });
    app.update();
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    while app.world().resource::<State>().clipboard_feedback.is_none() {
        assert!(
            std::time::Instant::now() < deadline,
            "clipboard worker did not finish"
        );
        app.update();
        std::thread::yield_now();
    }
    app.update();
    assert!(
        app.world_mut()
            .query_filtered::<&Text, With<Message>>()
            .iter(app.world())
            .any(|text| text.0.contains("Alice")),
        "the copy result is shown"
    );
    Ok(())
}
