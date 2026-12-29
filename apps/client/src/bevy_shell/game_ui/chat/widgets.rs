use super::*;
// OTClient 4.2 console.otui overlays the 28px tab host on the frame.
// Its buttons occupy 18px and the framed buffer starts at y = 20.
pub(super) const BUFFER_GAP: f32 = 2.;
pub(super) const INPUT_BOTTOM: f32 = super::super::otui::CHAT_INPUT_BOTTOM;
const TOOL_SIZE: f32 = super::super::otui::CHAT_TOOL_SIZE;
pub(super) const TAB_HEIGHT: f32 = super::super::otui::CHAT_TAB_HEIGHT;
pub(super) const TAB_WIDTH: f32 = super::super::otui::CHAT_TAB_WIDTH;
pub(super) const TAB_BUTTON: f32 = super::super::otui::CHAT_TAB_BUTTON;
const FLOAT_ROOM: f32 = 16.;
pub(super) const INPUT_HEIGHT: f32 = super::super::otui::CHAT_INPUT_HEIGHT;
pub(super) const INPUT_SPACING: f32 = 5.;
pub(super) const CHAT_MODE_WIDTH: f32 = 64.;
use crate::bevy_shell::gameplay_dialogs::{
    art::{self, ArtSlot},
    popup,
    scale::{Module, Scaled, ScaledFont, ScaledMinWidth},
};
/// The chat module's scale tag for a node of `width` x `height` at 100% (0 = layout's).
pub(super) fn chat_size(width: f32, height: f32) -> Scaled {
    Scaled {
        module: Module::Chat,
        size: Vec2::new(width, height),
    }
}
/// The chat module's scale tag for a text of `size` pixels at 100%.
pub(super) fn chat_font(size: f32) -> ScaledFont {
    ScaledFont {
        module: Module::Chat,
        size,
    }
}
use bevy::input_focus::tab_navigation::{TabGroup, TabIndex};
use bevy::text::TextCursorStyle;
use bevy::ui::UiGlobalTransform;
use bevy::ui_widgets::{ScrollArea, TextInput};

#[derive(Event)]
pub(super) struct CopyText(pub(super) String);

pub(super) mod copy_link;
mod selection;
pub(super) fn setup(
    mut commands: Commands,
    regions: Res<GameRegions>,
    skins: Res<Skins>,
    #[cfg(feature = "live-ui")] preview: Option<Res<crate::bevy_shell::hud_preview::Preview>>,
    #[cfg(feature = "live-ui")] assets: Option<Res<AssetServer>>,
    #[cfg(feature = "live-ui")] catalog: Option<Res<crate::bevy_shell::ui::OptionalArt>>,
) {
    commands.add_observer(
        |request: On<CopyText>, clipboard: Option<Res<crate::bevy_shell::game_ui::clipboard_writer::ClipboardWriter>>| {
            if let Some(clipboard) = clipboard { clipboard.write(request.0.clone()); }
        },
    );
    let root = commands
        .spawn((
            ChatRoot,
            crate::bevy_shell::gameplay_dialogs::scale::ModuleRoot(Module::Chat),
            TabGroup::new(0),
            Node {
                width: percent(100.),
                height: percent(100.),
                min_height: px(0.),
                flex_direction: FlexDirection::Column,
                ..default()
            },
        ))
        .id();
    commands.entity(regions.chat).add_child(root);
    let tab_row = commands
        .spawn((
            TabRow,
            chat_size(0., TAB_HEIGHT),
            Node {
                width: percent(100.),
                min_height: px(TAB_HEIGHT),
                height: px(TAB_HEIGHT),
                flex_shrink: 0.,
                // The chat float button lies over the row's right end.
                padding: UiRect::right(px(FLOAT_ROOM)),
                align_items: AlignItems::Center,
                ..default()
            },
        ))
        .id();
    let tabs = commands
        .spawn((
            Tabs,
            ScrollArea,
            chat_size(0., TAB_HEIGHT),
            Node {
                flex_grow: 1.,
                min_width: px(0.),
                height: px(TAB_HEIGHT),
                overflow: Overflow::scroll_x(),
                // ConsoleTabBar.tab-spacing in OTClient 4.2, distinct from button padding.
                column_gap: px(2.),
                ..default()
            },
        ))
        .id();
    let previous = sized_button(
        &mut commands,
        &skins,
        "<",
        Vec2::splat(TAB_BUTTON),
        Action::PreviousTab,
    );
    let next = sized_button(
        &mut commands,
        &skins,
        ">",
        Vec2::splat(TAB_BUTTON),
        Action::NextTab,
    );
    let channels = sized_button(
        &mut commands,
        &skins,
        "+",
        Vec2::splat(TOOL_SIZE),
        console_clicks::bind("channelsButton", Action::Channels),
    );
    let close = sized_button(
        &mut commands,
        &skins,
        "x",
        Vec2::splat(TOOL_SIZE),
        console_clicks::bind("closeChannelButton", Action::Close),
    );
    let server_messages = link_button(&mut commands, &skins, ChatLink::ServerMessages);
    let ignore_list = link_button(&mut commands, &skins, ChatLink::IgnoreList);
    let split = link_button(&mut commands, &skins, ChatLink::Split);
    let [first, second, third] = super::super::otui::CONSOLE_ORDER
        .map(|ids| {
            ids.map(|id| match id {
                "closeChannelButton" => close,
                "channelsButton" => channels,
                "ignoreButton" => ignore_list,
                _ => unreachable!("validated console anchors"),
            })
        })
        .unwrap_or([close, channels, ignore_list]);
    // Keep the extra Oteryn server-message toggle beside the channel utilities.
    commands.entity(tab_row).add_children(&[
        previous,
        tabs,
        next,
        first,
        second,
        third,
        server_messages,
        split,
    ]);
    for tool in [close, channels, ignore_list, server_messages, split] {
        commands
            .entity(tool)
            .entry::<Node>()
            .and_modify(|mut node| {
                node.margin = UiRect::horizontal(px(1.));
            });
    }
    let history = commands
        .spawn((
            HistoryScroll,
            ScrollArea,
            ScrollPosition::default(),
            BackgroundColor(Color::srgb_u8(26, 26, 26)),
            BorderColor::all(Color::srgb_u8(10, 10, 10)),
            Node {
                width: percent(100.),
                min_height: px(0.),
                flex_grow: 1.,
                border: UiRect::all(px(1.)),
                margin: UiRect::top(px(BUFFER_GAP)),
                overflow: Overflow::scroll_y(),
                padding: UiRect {
                    left: px(4.),
                    right: px(12.),
                    top: px(4.),
                    bottom: px(4.),
                },
                ..default()
            },
        ))
        .id();
    #[cfg(feature = "live-ui")]
    if preview.is_some() {
        // Only seed the offline dock. Never write the player's persisted size.
        commands
            .entity(regions.chat)
            .entry::<Node>()
            .and_modify(|mut node| {
                node.height = px(176.);
            });
        commands
            .entity(history)
            .try_insert(BackgroundColor(Color::srgb_u8(67, 67, 66)));
        if let Some(texture) = assets
            .as_deref()
            .and_then(|assets| super::super::viewport::sidebar_texture(assets, catalog.as_deref()))
        {
            commands.entity(history).try_insert(ImageNode {
                image: texture,
                rect: Some(Rect::new(4., 19., 100., 111.)),
                image_mode: NodeImageMode::Tiled {
                    tile_x: true,
                    tile_y: true,
                    stretch_value: 1.,
                },
                ..default()
            });
        }
    }
    let transcript = commands
        .spawn((
            TranscriptRoot,
            Node {
                min_height: percent(100.),
                flex_shrink: 0.,
                justify_content: JustifyContent::End,
                align_self: AlignSelf::FlexStart,
                width: percent(100.),
                flex_direction: FlexDirection::Column,
                ..default()
            },
        ))
        .id();
    let text = message_row(
        &mut commands,
        &skins,
        0,
        &RenderedRow {
            text: String::new(),
            line: None,
            recipient: None,
            npc: None,
            notice: None,
            font_px: oteryn_client_ui::chat::ConsoleDisplay::default().font_px,
        },
    );
    commands.entity(transcript).add_child(text);
    commands.entity(history).add_child(transcript);
    let compose = commands
        .spawn((
            ComposeRow,
            chat_size(0., INPUT_HEIGHT),
            Node {
                width: percent(100.),
                height: px(INPUT_HEIGHT),
                min_height: px(INPUT_HEIGHT),
                flex_shrink: 0.,
                column_gap: px(INPUT_SPACING),
                padding: UiRect {
                    left: px(5.),
                    right: px(3.),
                    ..default()
                },
                margin: UiRect::bottom(px(INPUT_BOTTOM)),
                align_items: AlignItems::Center,
                ..default()
            },
        ))
        .id();
    // A square Say/Whisper/Yell button as tall as the input; Enter sends, there is no Send.
    let mode = commands
        .spawn((
            source::button(skins.buttons.clone(), INPUT_HEIGHT),
            Control {
                action: console_clicks::bind("sayModeButton", Action::Mode),
                generation: 0,
            },
            ModeButton,
        ))
        .try_insert(fixed(Vec2::splat(INPUT_HEIGHT)))
        .observe(activate)
        .id();
    let icon = art::icon(
        &mut commands,
        ArtSlot::ChatSay,
        skins.font.clone(),
        Vec2::splat(INPUT_HEIGHT - 2.),
    );
    commands
        .entity(icon)
        .try_insert(chat_size(INPUT_HEIGHT - 2., INPUT_HEIGHT - 2.));
    commands.entity(mode).add_child(icon);
    let frame = commands
        .spawn((
            InputArea,
            BackgroundColor(Color::srgb_u8(20, 20, 20)),
            BorderColor::all(Color::srgb_u8(85, 85, 84)),
            chat_size(0., INPUT_HEIGHT),
            Node {
                border: UiRect::all(px(1.)),
                flex_grow: 1.,
                min_width: px(0.),
                height: px(INPUT_HEIGHT),
                ..default()
            },
        ))
        .id();
    let input = text_input(&mut commands, &skins, Field::Message, 255);
    commands.entity(input).observe(tab_cycle);
    let hint = commands
        .spawn((
            Placeholder,
            source::text(PLACEHOLDER, source::font(skins.font.clone(), false)),
            chat_font(11.),
            Node {
                position_type: PositionType::Absolute,
                left: px(3.),
                right: px(3.),
                top: px(2.),
                overflow: Overflow::clip(),
                ..default()
            },
        ))
        .try_insert((
            TextLayout::no_wrap(),
            TextColor(INACTIVE_TAB),
            Pickable::IGNORE,
        ))
        .id();
    commands.entity(frame).add_children(&[input, hint]);
    let chat_mode = sized_button(
        &mut commands,
        &skins,
        "Chat On",
        Vec2::new(CHAT_MODE_WIDTH, INPUT_HEIGHT),
        console_clicks::bind("toggleChat", Action::ComposerMode),
    );
    commands.entity(chat_mode).try_insert(ChatModeButton);
    let typing = commands
        .spawn((
            ComposerTypingStatus,
            source::text("", source::font(skins.font.clone(), false)),
            chat_font(11.),
            Node {
                display: Display::None,
                ..default()
            },
        ))
        .id();
    // The client's answer to a line it could not send lies over the end of the log, above
    // the input: it is no message, so it is not in the log.
    let feedback = commands
        .spawn((
            ComposerFeedback,
            Pickable::IGNORE,
            source::text("", source::font(skins.font.clone(), false)),
            chat_font(11.),
            Node {
                display: Display::None,
                position_type: PositionType::Absolute,
                left: px(0.),
                bottom: percent(100.),
                max_width: percent(100.),
                padding: UiRect::axes(px(4.), px(2.)),
                ..default()
            },
            BackgroundColor(Color::srgb_u8(20, 20, 20)),
        ))
        .id();
    commands
        .entity(compose)
        .add_children(&[mode, frame, typing, chat_mode, feedback]);
    // The read-only copy of a tab takes the right half of the console (`toggleReadOnlyMode`).
    let mirror = commands
        .spawn((
            MirrorPane,
            Name::new("hud.chat_mirror"),
            ScrollArea,
            ScrollPosition::default(),
            source::frame(skins.inset.clone(), [1.; 4]),
            Node {
                display: Display::None,
                position_type: PositionType::Absolute,
                right: px(0.),
                top: px(TAB_HEIGHT + BUFFER_GAP),
                bottom: px(INPUT_HEIGHT + INPUT_BOTTOM),
                width: percent(50.),
                overflow: Overflow::scroll(),
                padding: UiRect {
                    left: px(4.),
                    right: px(12.),
                    top: px(4.),
                    bottom: px(4.),
                },
                ..default()
            },
            BackgroundColor(Color::srgb_u8(20, 20, 20)),
        ))
        .id();
    let mirror_text = commands
        .spawn((
            MirrorText,
            Node {
                width: percent(100.),
                flex_direction: FlexDirection::Column,
                ..default()
            },
        ))
        .id();
    commands.entity(mirror).add_child(mirror_text);
    commands
        .entity(root)
        .add_children(&[tab_row, history, compose, mirror]);
    super::channels::setup(&mut commands, root, &skins);
}

/// The empty input's hint, shown until the player focuses it or types.
pub(super) const PLACEHOLDER: &str = "Type here to chat";
/// The hint of Chat Auto, where keys reach the chat only after a click into the input.
pub(super) const AUTO_PLACEHOLDER: &str = "Click here to chat";
pub(super) const ACTIVE_TAB: Color = Color::WHITE;
pub(super) const INACTIVE_TAB: Color = Color::srgb_u8(127, 127, 127);
pub(super) const UNREAD_ARROW: Color = Color::srgb_u8(255, 70, 70);

/// Reveal after selection, tab rebuild, zoom or dock resize. Scrolling alone must
/// not snap back to the selected channel while the user is browsing other tabs.
pub(super) fn reveal_tab(
    mut strips: Query<(&ComputedNode, &UiGlobalTransform, &mut ScrollPosition), With<Tabs>>,
    selected: Query<(Entity, &Control, &ComputedNode, &UiGlobalTransform), With<bevy::ui::Checked>>,
    mut revealed: Local<Option<(Entity, Vec2, f32)>>,
) {
    let Ok((strip, strip_at, mut position)) = strips.single_mut() else {
        return;
    };
    for (entity, control, size, at) in &selected {
        if !matches!(control.action, Action::Tab(_)) {
            continue;
        }
        let widths = Vec2::new(strip.size().x, size.size().x);
        if widths.min_element() <= 0. {
            *revealed = None;
            continue;
        }
        let layout = (entity, widths, strip.inverse_scale_factor);
        if *revealed == Some(layout) {
            continue;
        }
        let left = (at.translation.x - size.size().x / 2.)
            - (strip_at.translation.x - strip.size().x / 2.);
        let right = (at.translation.x + size.size().x / 2.)
            - (strip_at.translation.x + strip.size().x / 2.);
        // For an oversized translated label, show its beginning rather than its suffix.
        let shift = if left < 0. || size.size().x >= strip.size().x {
            left
        } else {
            right.max(0.)
        };
        let offset = (position.x + shift * strip.inverse_scale_factor).max(0.);
        if position.x != offset {
            position.x = offset;
        }
        *revealed = Some(layout);
    }
}

/// A tab row button for a chat function that the message menu or a hotkey also offers.
#[derive(Component, Clone, Copy)]
pub(super) enum ChatLink {
    ServerMessages,
    IgnoreList,
    Split,
}

fn link_button(commands: &mut Commands, skins: &Skins, link: ChatLink) -> Entity {
    let (name, caption) = match link {
        ChatLink::ServerMessages => ("chat.server-messages", "S"),
        ChatLink::IgnoreList => ("chat.ignore-list", "I"),
        ChatLink::Split => ("chat.split", "||"),
    };
    let size = Vec2::splat(TOOL_SIZE);
    let entity = commands
        .spawn((
            Name::new(name),
            source::button(skins.buttons.clone(), size.x),
            link,
            Control {
                action: match link {
                    ChatLink::IgnoreList => {
                        console_clicks::bind("ignoreButton", Action::Link(link))
                    }
                    _ => Action::Link(link),
                },
                generation: 0,
            },
        ))
        .observe(activate)
        .id();
    commands.entity(entity).try_insert(fixed(size));
    let icon = crate::bevy_shell::game_ui::art::spawn(
        commands,
        &skins.font,
        name.replace('.', "-"),
        caption,
        Vec2::splat(14.),
    );
    commands.entity(icon).try_insert(Pickable::IGNORE);
    commands.entity(entity).add_child(icon);
    entity
}

fn activate_link(play: &crate::play::PlayLink, link: ChatLink) {
    match link {
        ChatLink::ServerMessages => {
            let _ = play.utility_action(crate::play::UtilityAction::ToggleServerMessages);
        }
        ChatLink::IgnoreList => play.chat_lists_open(None),
        ChatLink::Split => {
            if play.chat_panel().console.mirror.is_some() {
                play.chat_console_mirror_close();
            } else {
                let _ = play.chat_console_mirror();
            }
        }
    }
}

/// Marks the scroll arrows that have unread tabs beyond them, and dims the server messages
/// button while those messages are hidden.
pub(super) fn overflow_colors(
    owner: Option<NonSend<HostOwner>>,
    links: Query<(&ChatLink, &Children)>,
    strips: Query<(&ComputedNode, &UiGlobalTransform, &Children), With<Tabs>>,
    unread_tabs: Query<(&ComputedNode, &UiGlobalTransform), With<UnreadTab>>,
    controls: Query<(&Control, &Children)>,
    mut captions: Query<&mut TextColor, With<source::ButtonCaption>>,
) {
    let mut previous = false;
    let mut next = false;
    if let Ok((size, transform, tabs)) = strips.single()
        && size.size().x > 0.
    {
        let left = transform.translation.x - size.size().x / 2.;
        let right = transform.translation.x + size.size().x / 2.;
        for tab in tabs {
            if let Ok((size, transform)) = unread_tabs.get(*tab) {
                let center = transform.translation.x;
                let half_width = size.size().x / 2.;
                previous |= center - half_width < left;
                next |= center + half_width > right;
            }
        }
    }
    for (control, children) in &controls {
        let unread = match control.action {
            Action::PreviousTab => previous,
            Action::NextTab => next,
            _ => continue,
        };
        let color = if unread {
            UNREAD_ARROW
        } else {
            source::TEXT_COLOR
        };
        for child in children {
            if let Ok(mut caption) = captions.get_mut(*child)
                && caption.0 != color
            {
                caption.0 = color;
            }
        }
    }
    let shown = owner
        .as_ref()
        .and_then(|owner| owner.play.as_ref())
        .is_none_or(|play| play.link.chat_panel().console.show_server_messages);
    for (link, children) in &links {
        if !matches!(link, ChatLink::ServerMessages) {
            continue;
        }
        let color = if shown {
            source::TEXT_COLOR
        } else {
            INACTIVE_TAB
        };
        for child in children {
            if let Ok(mut caption) = captions.get_mut(*child)
                && caption.0 != color
            {
                caption.0 = color;
            }
        }
    }
}
#[derive(Component)]
pub(super) struct Placeholder;

#[derive(Component)]
pub(super) struct ComposerTypingStatus;

pub(super) fn typing_status(
    owner: NonSend<HostOwner>,
    mut widgets: Query<(&mut Text, &mut Node), With<ComposerTypingStatus>>,
) {
    let feedback = owner
        .play
        .as_ref()
        .and_then(|play| play.link.composer_typing_feedback());
    let value = feedback.unwrap_or_default();
    for (mut text, mut node) in &mut widgets {
        if text.0 != value {
            value.clone_into(&mut text.0);
            node.display = if value.is_empty() {
                Display::None
            } else {
                Display::Flex
            };
        }
    }
}

#[derive(Component)]
pub(super) struct ComposerFeedback;

mod input_hint;
pub(super) use input_hint::composer_feedback;
pub(super) use input_hint::{auto_release, placeholder, tab_colors, tab_cycle};

/// The input frame of the chat; in Chat Auto a press anywhere else gives the keyboard back
/// to the game.
#[derive(Component)]
#[require(bevy::picking::hover::Hovered)]
pub(super) struct InputArea;

/// A button of exactly `size` logical pixels with a caption.
fn sized_button(
    commands: &mut Commands,
    skins: &Skins,
    caption: &str,
    size: Vec2,
    action: Action,
) -> Entity {
    let entity = button(commands, skins, caption, size.x, action, 0);
    commands.entity(entity).try_insert(fixed(size));
    entity
}
/// Keep the imported tab width when there is room. Short labels can shrink
/// before a narrow dock has to scroll; long translated labels keep their width.
pub(super) fn tab_layout(label: &str) -> (Node, Scaled, ScaledMinWidth) {
    let minimum = (label.chars().count() as f32 * 8. + 14.).max(56.);
    let (mut node, scaled) = fixed(Vec2::new(minimum.max(TAB_WIDTH), TAB_HEIGHT));
    node.flex_shrink = 1.;
    node.min_width = px(minimum);
    (node, scaled, ScaledMinWidth(minimum))
}

/// The node of a fixed-size framed button, scaled with the chat module.
pub(super) fn fixed(size: Vec2) -> (Node, Scaled) {
    (
        Node {
            width: px(size.x),
            min_width: px(size.x),
            height: px(size.y),
            min_height: px(size.y),
            border: UiRect::all(px(1.)),
            flex_shrink: 0.,
            align_items: AlignItems::Center,
            justify_content: JustifyContent::Center,
            ..default()
        },
        chat_size(size.x, size.y),
    )
}

pub(super) fn button(
    commands: &mut Commands,
    skins: &Skins,
    caption: &str,
    width: f32,
    action: Action,
    generation: u64,
) -> Entity {
    let tab = matches!(&action, Action::Tab(_));
    let entity = commands
        .spawn((
            source::button(skins.buttons.clone(), width),
            Control { action, generation },
        ))
        .observe(activate)
        .id();
    let caption = commands
        .spawn((
            source::button_caption(caption, skins.font.clone()),
            chat_font(if tab { 11. } else { 8. }),
        ))
        .id();
    if tab {
        let mut node = Node {
            min_width: px(0.),
            max_width: percent(100.),
            overflow: Overflow::clip(),
            ..default()
        };
        if let Some(table) = &crate::bevy_shell::game_ui::otui::TAB_CAPTIONS {
            let (_, [x, y]) = source::caption_state(table, false, false, false, false, false);
            node.left = px(x as f32);
            node.top = px(y as f32);
        }
        commands
            .entity(caption)
            .try_insert((source::CustomCaption, TextLayout::no_wrap(), node));
    }
    commands.entity(entity).add_child(caption);
    entity
}

pub(super) fn text_input(
    commands: &mut Commands,
    skins: &Skins,
    field: Field,
    limit: usize,
) -> Entity {
    let entity = commands
        .spawn((
            field,
            TextInput,
            EditableText {
                max_characters: Some(limit),
                ..default()
            },
            source::font(skins.font.clone(), false),
            chat_font(11.),
            chat_size(0., INPUT_HEIGHT),
            TextColor(source::TEXT_COLOR),
            TextLayout::no_wrap(),
            TextCursorStyle::default(),
            TabIndex(0),
            Node {
                width: percent(100.),
                height: px(INPUT_HEIGHT),
                min_height: px(INPUT_HEIGHT),
                padding: UiRect::axes(px(3.), px(1.)),
                ..default()
            },
        ))
        .id();
    if field == Field::Message {
        commands
            .entity(entity)
            .try_insert(crate::bevy_shell::input::ChatComposer);
    }
    entity
}

pub(super) fn activate(
    event: On<bevy::ui_widgets::Activate>,
    controls: Query<&Control>,
    mut fields: Query<(Entity, &Field, &mut EditableText)>,
    mut focus: ResMut<InputFocus>,
    owner: NonSend<HostOwner>,
    mut state: ResMut<ChatState>,
    guard: ModalGuard,
) {
    if !guard.allows(event.entity) {
        return;
    }
    let Ok(control) = controls.get(event.entity) else {
        return;
    };
    if owner.modal_active() || state.generation != Some(owner.generation()) {
        return;
    }
    let Some(play) = &owner.play else {
        return;
    };
    if !matches!(control.action, Action::Conversation | Action::Link(_)) {
        state.pending = None;
    }
    match &control.action {
        Action::ComposerMode => {
            play.link.chat_console_mode();
            if play.link.chat_panel().console.can_send() {
                for (entity, field, _) in &mut fields {
                    if *field == Field::Message {
                        focus.set(entity, FocusCause::Navigated);
                        break;
                    }
                }
            } else {
                focus.clear();
                for (_, field, mut text) in &mut fields {
                    if *field == Field::Message {
                        set_text(&mut text, "");
                    }
                }
            }
        }
        Action::Tab(tab) if control.generation == owner.generation() => {
            commands::select(&play.link, tab)
        }
        Action::Entry(entry) if control.generation == owner.generation() => {
            play.link.chat_open_entry(entry);
            play.link.chat_channel_dialog_cancel();
        }
        Action::Link(link) => activate_link(&play.link, *link),
        Action::Mode => state.mode = next_mode(state.mode),
        Action::PreviousTab => play.link.chat_channel_cycle(false),
        Action::NextTab => play.link.chat_channel_cycle(true),
        Action::Channels => play.link.chat_channel_dialog_open(),
        Action::Close => play.link.chat_close_current(),
        Action::ChannelCancel => play.link.chat_channel_dialog_cancel(),
        Action::Conversation => {
            let mut opened = false;
            for (entity, field, mut text) in &mut fields {
                if *field == Field::Recipient {
                    opened = request(&owner, &mut state, entity, *field, &mut text, true);
                }
            }
            if opened {
                for (entity, field, _) in &mut fields {
                    if *field == Field::Message {
                        focus.set(entity, FocusCause::Navigated);
                        break;
                    }
                }
            }
        }
        _ => {}
    }
}

// Generated offline by executing OTClient 4.2 console.lua (MIT), without Lua at runtime.
struct SpeechTransitions {
    clicked: Mode,
    local: Mode,
    whisper: Mode,
    say: Mode,
    yell: Mode,
}

include!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/build_support/otclient/console/speech.rs"
));

pub(super) fn next_mode(mode: Mode) -> Mode {
    transitions(mode).map_or(Mode::Say, |row| row.clicked)
}

/// Preserve the selected local voice when addressing a private recipient or channel.
pub(super) fn after_local_send(mode: Mode, text: &str) -> Mode {
    let Some(row) = transitions(mode) else {
        return mode;
    };
    if !oteryn_client_ui::chat::inline_text(text) {
        return row.local;
    }
    match text.as_bytes() {
        [b'#', b'w' | b'W', b' ', ..] => row.whisper,
        [b'#', b's' | b'S', b' ', ..] => row.say,
        [b'#', b'y' | b'Y', b' ', ..] => row.yell,
        _ => mode,
    }
}

/// The mode button's icon.
pub(super) fn mode_art(mode: Mode) -> ArtSlot {
    match mode {
        Mode::Whisper => ArtSlot::ChatWhisper,
        Mode::Yell => ArtSlot::ChatYell,
        _ => ArtSlot::ChatSay,
    }
}

#[derive(Clone, PartialEq)]
pub(super) struct RenderedRow {
    text: String,
    line: Option<oteryn_session::ChatLine>,
    recipient: Option<String>,
    npc: Option<NpcKeywords>,
    /// The kind of a server notice; it gives the row its colour.
    notice: Option<oteryn_client_ui::chat::NoticeClass>,
    /// The console font size in pixels; a change re-renders the transcript.
    font_px: u16,
}
#[derive(Clone, PartialEq)]
struct NpcKeywords {
    source: String,
    /// The player's own line.
    own: bool,
    spans: Vec<std::ops::Range<usize>>,
}

pub(super) mod messages;
mod transcript;
pub(super) use messages::{message_row, mirror_row};
pub(super) use transcript::transcript_rows;

#[cfg(test)]
pub(in crate::bevy_shell) fn fixture_transcript_text(
    panel: &oteryn_client_ui::chat::ChatPanel,
) -> String {
    transcript_rows(panel)
        .into_iter()
        .map(|row| row.text)
        .collect()
}
