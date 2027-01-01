use super::*;
use crate::bevy_shell::game_ui::parts::{self, LocalPicture, Symbol};
use crate::bevy_shell::ui::sheet;

pub(super) fn input(
    commands: &mut Commands,
    skins: &Skins,
    parent: Entity,
    field: Field,
    value: String,
    width: f32,
) {
    let mut text = EditableText::new(value);
    text.max_characters = Some(64);
    let input = commands
        .spawn((
            field,
            TextInput,
            text,
            source::font(skins.font.clone(), false),
            TextColor(source::TEXT_COLOR),
            TextLayout::no_wrap(),
            TextCursorStyle::default(),
            TabIndex(0),
            source::frame(skins.inset.clone(), [1.; 4]),
            sheet::styled(
                "team_finder.input",
                Node {
                    width: px(width),
                    flex_shrink: 0.,
                    ..default()
                },
            ),
        ))
        .id();
    commands.entity(parent).add_child(input);
}

pub(super) fn caption(
    commands: &mut Commands,
    skins: &Skins,
    parent: Entity,
    value: fn() -> &'static str,
) {
    let entity = label(commands, skins, parent, value());
    commands.entity(entity).try_insert(Caption(value));
}

pub(super) fn label(commands: &mut Commands, skins: &Skins, parent: Entity, value: &str) -> Entity {
    let child = commands
        .spawn(source::text(value, source::font(skins.font.clone(), false)))
        // A long sentence or translation wraps in its part.
        .try_insert(TextLayout::default())
        .id();
    commands.entity(parent).add_child(child);
    child
}

/// The row of an answer is there before the answer, so that a question does not move the page.
pub(super) fn answer_row(commands: &mut Commands, skins: &Skins, parent: Entity) -> Entity {
    let row = label(commands, skins, parent, "");
    commands.entity(row).entry::<Node>().and_modify(|mut node| {
        node.min_height = px(14.);
        node.flex_shrink = 0.;
    });
    row
}

/// The caption of a field, right-aligned before it.
pub(super) fn right_caption(
    commands: &mut Commands,
    skins: &Skins,
    parent: Entity,
    value: fn() -> &'static str,
    width: f32,
) {
    let entity = label(commands, skins, parent, value());
    commands.entity(entity).try_insert((
        Caption(value),
        TextLayout::justify(Justify::Right),
        sheet::styled(
            "team_finder.caption",
            Node {
                width: px(width),
                align_self: AlignSelf::Center,
                ..default()
            },
        ),
    ));
}

/// The bar with the two pages, 36 pixels high.
pub(super) fn tab_bar(commands: &mut Commands, page: Entity, name: &'static str) -> Entity {
    commands
        .spawn((
            sheet::styled(
                name,
                Node {
                    flex_shrink: 0.,
                    ..default()
                },
            ),
            sheet::background(name),
            ChildOf(page),
        ))
        .id()
}

/// The pictures of the two pages from the player's own folder.
#[derive(Clone, Copy)]
pub(super) enum TabIcon {
    Join,
    Manage,
}
impl TabIcon {
    const fn picture(self) -> LocalPicture {
        LocalPicture::whole(
            match self {
                Self::Join => "images/social/icon-findpartygroup.png",
                Self::Manage => "images/social/icon-createpartygroup.png",
            },
            32,
            32,
        )
    }
}

/// The tab of the other page: a 34 pixel square with its picture, or its caption without one.
pub(super) fn switch_tab(
    commands: &mut Commands,
    skins: &Skins,
    bar: Entity,
    icon: TabIcon,
    caption: &str,
) -> Button {
    let tab = button(commands, skins, bar, 34.);
    let art = icon.picture().art;
    commands.entity(tab.entity).try_insert(Symbol {
        pictures: [art, art],
        size: [34., 34.],
        hover: caption.into(),
    });
    tab
}

/// The open page's tab: 150 pixels wide with picture and caption, drawn pressed.
pub(super) fn active_tab(
    commands: &mut Commands,
    skins: &Skins,
    bar: Entity,
    icon: TabIcon,
    value: fn() -> &'static str,
) {
    let id = match icon {
        TabIcon::Join => "team_finder.join.tab",
        TabIcon::Manage => "team_finder.manage.tab",
    };
    let tab = commands
        .spawn((
            source::frame(skins.buttons.down.clone(), [1.; 4]),
            sheet::styled(
                id,
                Node {
                    flex_shrink: 0.,
                    align_items: AlignItems::Center,
                    ..default()
                },
            ),
            ChildOf(bar),
        ))
        .id();
    parts::exact(commands, skins, tab, icon.picture());
    let rest = commands
        .spawn((
            sheet::styled(
                "team_finder.tab.caption",
                Node {
                    flex_grow: 1.,
                    justify_content: JustifyContent::Center,
                    ..default()
                },
            ),
            ChildOf(tab),
        ))
        .id();
    caption(commands, skins, rest, value);
}

/// A framed part with its title in the frame's head.
pub(super) fn pane(
    commands: &mut Commands,
    skins: &Skins,
    parent: Entity,
    title: fn() -> &'static str,
) -> Entity {
    let pane = commands
        .spawn((
            source::frame(skins.inset.clone(), [1.; 4]),
            sheet::styled(
                "team_finder.pane",
                Node {
                    min_height: px(0.),
                    flex_direction: FlexDirection::Column,
                    ..default()
                },
            ),
            ChildOf(parent),
        ))
        .id();
    let header = source::dialog_caption(commands, pane, title(), skins.font.clone());
    // The title follows the language like every other caption.
    commands
        .entity(header)
        .queue(move |header: EntityWorldMut| {
            if let Some(text) = header
                .get::<Children>()
                .and_then(|children| children.first())
                .copied()
            {
                header
                    .into_world_mut()
                    .entity_mut(text)
                    .insert(Caption(title));
            }
        });
    pane
}

/// The groove over the foot of the window: 5 pixels above it, 10 below.
pub(super) fn groove(commands: &mut Commands, parent: Entity) {
    commands.spawn((
        sheet::styled(
            "team_finder.separator",
            Node {
                width: percent(100.),
                flex_shrink: 0.,
                ..default()
            },
        ),
        sheet::background("team_finder.separator"),
        sheet::border_color("team_finder.separator"),
        crate::bevy_shell::local_art::skin::Dress::Groove,
        ChildOf(parent),
    ));
}

pub(super) fn row(commands: &mut Commands, parent: Entity) -> Entity {
    let child = commands
        .spawn(sheet::styled(
            "team_finder.row",
            Node {
                flex_wrap: FlexWrap::Wrap,
                flex_shrink: 0.,
                ..default()
            },
        ))
        .id();
    commands.entity(parent).add_child(child);
    child
}

pub(super) fn buttons<const N: usize>(
    commands: &mut Commands,
    skins: &Skins,
    parent: Entity,
    width: f32,
) -> [Button; N] {
    std::array::from_fn(|_| button(commands, skins, parent, width))
}

/// A check box, drawn as the page's own state, and its mark.
pub(super) fn check(commands: &mut Commands, skins: &Skins, parent: Entity) -> (Button, Entity) {
    let entity = commands
        .spawn((
            bevy::ui_widgets::Button,
            bevy::picking::hover::Hovered::default(),
            TabIndex(0),
            sheet::styled("team_finder.check", source::checkbox_row(false)),
            ChildOf(parent),
        ))
        .observe(activate)
        .id();
    let mark = commands
        .spawn((
            source::checkbox_indicator(skins.unchecked.clone()),
            ChildOf(entity),
        ))
        .id();
    let text = commands
        .spawn((
            source::text("", source::font(skins.font.clone(), false)),
            ChildOf(entity),
        ))
        .id();
    (Button { entity, text }, mark)
}

/// A button at least this wide; a longer translation widens it.
pub(super) fn button(commands: &mut Commands, skins: &Skins, parent: Entity, width: f32) -> Button {
    let mut entity = commands.spawn(source::button(skins.buttons.clone(), 128.));
    entity.try_insert(sheet::layout(
        "team_finder.button",
        Node {
            min_width: px(width),
            flex_shrink: 0.,
            justify_content: JustifyContent::Center,
            align_items: AlignItems::Center,
            ..default()
        },
    ));
    let child = entity.observe(activate).id();
    commands.entity(parent).add_child(child);
    let text = commands
        .spawn(source::button_caption("", skins.font.clone()))
        .id();
    commands.entity(child).add_child(text);
    Button {
        entity: child,
        text,
    }
}
