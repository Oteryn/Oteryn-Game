use super::*;
use crate::bevy_shell::ui::sheet;
use bevy::{
    input_focus::tab_navigation::{TabGroup, TabIndex},
    text::TextCursorStyle,
    ui_widgets::{ScrollArea, TextInput},
};
/// The overlay and the window with its caption, which stay while the content is drawn again.
pub(super) fn shell(commands: &mut Commands, skin: &Skins) -> (Entity, Entity) {
    let root = commands
        .spawn((
            GameModal,
            GlobalZIndex(160),
            sheet::styled(
                "coin_market.overlay",
                Node {
                    position_type: PositionType::Absolute,
                    width: percent(100.),
                    height: percent(100.),
                    justify_content: JustifyContent::Center,
                    align_items: AlignItems::Center,
                    ..default()
                },
            ),
            BackgroundColor(Color::srgba(0., 0., 0., 0.45)),
        ))
        .id();
    let frame = commands
        .spawn((
            crate::bevy_shell::game_ui::dialog::dialog_frame(skin.frame.clone()),
            TabGroup {
                order: 6,
                modal: true,
            },
            sheet::styled(
                "coin_market.panel",
                Node {
                    max_width: percent(96.),
                    max_height: percent(94.),
                    flex_direction: FlexDirection::Column,
                    ..default()
                },
            ),
        ))
        .id();
    commands.entity(root).add_child(frame);
    source::dialog_caption(commands, frame, "Coin market", skin.font.clone());
    (root, frame)
}

pub(super) fn build(
    commands: &mut Commands,
    skin: &Skins,
    frame: Entity,
    state: &State,
    panel: &CoinPanel,
) {
    let body = commands
        .spawn((
            ScrollArea,
            crate::bevy_shell::game_ui::dialog::RememberScroll("coin_market", 0),
            sheet::styled(
                "coin_market.body",
                Node {
                    overflow: Overflow::scroll_y(),
                    flex_direction: FlexDirection::Column,
                    ..default()
                },
            ),
        ))
        .id();
    commands.entity(frame).add_child(body);
    let text = commands
        .spawn((
            source::text(
                &oteryn_client_ui::market::coin_text(panel),
                source::font(skin.font.clone(), false),
            ),
            Name::new("coin_market.server"),
        ))
        .try_insert(TextLayout::default())
        .id();
    commands.entity(body).add_child(text);
    for (index, caption) in ["Coin amount", "Gold per coin", "Offer or transaction row"]
        .into_iter()
        .enumerate()
    {
        let label = commands
            .spawn(source::text(
                caption,
                source::font(skin.font.clone(), false),
            ))
            .id();
        commands.entity(body).add_child(label);
        let field = commands
            .spawn((
                Field(index),
                Name::new(format!("coin_market.field.{index}")),
                TextInput,
                EditableText::new(&panel.fields[index]),
                source::font(skin.font.clone(), false),
                TextColor(source::TEXT_COLOR),
                TextLayout::no_wrap(),
                TextCursorStyle::default(),
                TabIndex(index as i32),
                source::frame(skin.inset.clone(), [1.; 4]),
                sheet::styled_as("coin_market.field", Node::default()),
            ))
            .id();
        commands.entity(body).add_child(field);
    }
    let buttons = commands
        .spawn(sheet::styled(
            "coin_market.buttons",
            Node {
                flex_wrap: FlexWrap::Wrap,
                ..default()
            },
        ))
        .id();
    commands.entity(body).add_child(buttons);
    for (action, caption) in [
        "Book",
        "My offers",
        "Review sell",
        "Review buy",
        "Review take",
        "Review cancel",
        "Confirm reviewed terms",
        "Retry confirmation",
        "Coin history",
        "Next history page",
        "Transaction details",
        "Coin balances",
        "Refresh last operation",
        "Dismiss review",
        "Next offers",
    ]
    .into_iter()
    .enumerate()
    {
        button(
            commands,
            skin,
            buttons,
            state,
            Some(action),
            caption,
            panel.pending.is_some(),
        );
    }
    button(commands, skin, body, state, None, "Close", false);
}
fn button(
    commands: &mut Commands,
    skin: &Skins,
    parent: Entity,
    state: &State,
    action: Option<usize>,
    caption: &str,
    disabled: bool,
) {
    let mut button = commands.spawn((
        source::button(skin.buttons.clone(), 180.),
        Control {
            generation: state.generation,
            binding: state.binding,
            revision: state.revision,
            action,
        },
        Name::new(action.map_or_else(
            || "coin_market.close".into(),
            |action| format!("coin_market.action.{action}"),
        )),
    ));
    if disabled {
        button.try_insert(InteractionDisabled);
    }
    let entity = button.observe(activate).id();
    let text = commands
        .spawn(source::button_caption(caption, skin.font.clone()))
        .id();
    commands.entity(entity).add_child(text);
    commands.entity(parent).add_child(entity);
}
