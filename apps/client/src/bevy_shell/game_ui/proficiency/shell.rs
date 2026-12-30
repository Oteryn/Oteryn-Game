//! The frame of the window: the two columns, the line with the server's word and the buttons.
use super::{
    art,
    parts::HoverText,
    wording::{ACCEPTED, outcome},
    *,
};
use bevy::{
    input_focus::tab_navigation::{TabGroup, TabIndex},
    ui::Checked,
};
use oteryn_client_ui_bevy as source;

/// OTClient's window and the width and height of its two columns.
const WINDOW: Vec2 = Vec2::new(1000., 572.);
pub(super) const LEFT: f32 = 202.;
pub(super) const RIGHT: f32 = 756.;
const BODY: f32 = 476.;

enum Right {
    Perks(tree::Tree),
    Shaping(Box<shaping::View>),
}
#[derive(PartialEq)]
struct Status {
    text: String,
    /// The captions of the buttons that answer the server's notice.
    dismiss: Option<&'static str>,
    logout: Option<&'static str>,
}

pub(super) struct Window {
    pub root: Entity,
    left: weapons::Left,
    column: Entity,
    right: Option<Right>,
    status: Region<Status>,
    /// The page buttons, on a server that shapes slots.
    pages: Region<Option<Page>>,
    apply: Entity,
    reset: Entity,
    refresh: Entity,
}

pub(super) fn group(commands: &mut Commands, parent: Entity, node: Node) -> Entity {
    commands.spawn((node, ChildOf(parent))).id()
}
pub(super) fn boxed(commands: &mut Commands, skins: &Skins, parent: Entity, node: Node) -> Entity {
    commands
        .spawn((
            node,
            source::frame(skins.inset.clone(), [1.; 4]),
            ChildOf(parent),
        ))
        .id()
}
/// A wrapped text; `color` replaces the usual grey.
pub(super) fn label(
    commands: &mut Commands,
    skins: &Skins,
    parent: Entity,
    value: impl Into<String>,
    color: Option<Color>,
) -> Entity {
    let entity = commands
        .spawn((
            source::text(value, source::font(skins.font.clone(), false)),
            ChildOf(parent),
        ))
        .try_insert(TextLayout::default())
        .id();
    if let Some(color) = color {
        commands.entity(entity).try_insert(TextColor(color));
    }
    entity
}
pub(super) fn button(
    commands: &mut Commands,
    skins: &Skins,
    parent: Entity,
    kind: Kind,
    caption: &str,
    width: f32,
    enabled: bool,
) -> Entity {
    let entity = commands
        .spawn((
            source::button(skins.buttons.clone(), width),
            Control { kind },
            ChildOf(parent),
        ))
        .observe(activate)
        .id();
    // The keyboard stays with the search field and the list.
    commands.entity(entity).try_remove::<TabIndex>();
    commands.spawn((
        source::button_caption(caption, skins.font.clone()),
        ChildOf(entity),
    ));
    enable(commands, entity, enabled);
    entity
}
pub(super) fn enable(commands: &mut Commands, button: Entity, enabled: bool) {
    let mut button = commands.entity(button);
    if enabled {
        button.try_remove::<InteractionDisabled>();
    } else {
        button.try_insert(InteractionDisabled);
    }
}
/// Shows a button as pressed in, for a toggle or the choice of a row of buttons.
pub(super) fn press(commands: &mut Commands, button: Entity, pressed: bool) {
    let mut button = commands.entity(button);
    if pressed {
        button.try_insert(Checked);
    } else {
        button.try_remove::<Checked>();
    }
}

pub(super) fn build(commands: &mut Commands, skins: &Skins, filters: &filters::Filters) -> Window {
    let root = commands
        .spawn((
            Overlay,
            GameModal,
            crate::bevy_shell::ui::window_layout::WindowLayer("proficiency"),
            GlobalZIndex(160),
            TabGroup {
                order: 3,
                modal: true,
            },
            Node {
                position_type: PositionType::Absolute,
                width: percent(100.),
                height: percent(100.),
                align_items: AlignItems::Center,
                justify_content: JustifyContent::Center,
                ..default()
            },
        ))
        .observe(answered)
        .id();
    let panel = commands
        .spawn((
            crate::bevy_shell::window_drag::DraggableDialog,
            crate::bevy_shell::game_ui::install::dialog_frame(skins.frame.clone()),
            Node {
                width: px(WINDOW.x),
                height: px(WINDOW.y),
                max_width: percent(100.),
                max_height: percent(100.),
                padding: UiRect {
                    left: px(8.),
                    right: px(8.),
                    top: px(24.),
                    bottom: px(9.),
                },
                flex_direction: FlexDirection::Column,
                row_gap: px(4.),
                ..default()
            },
            ChildOf(root),
        ))
        .id();
    source::dialog_caption(
        commands,
        panel,
        tr!("Weapon Proficiency"),
        skins.font.clone(),
    );
    // A window made smaller by the player scrolls its two columns.
    let body = commands
        .spawn((
            bevy::ui_widgets::ScrollArea,
            Node {
                width: percent(100.),
                height: px(BODY),
                min_height: px(0.),
                column_gap: px(11.),
                overflow: Overflow::scroll(),
                ..default()
            },
            ChildOf(panel),
        ))
        .id();
    let column = |commands: &mut Commands, width: f32| {
        group(
            commands,
            body,
            Node {
                width: px(width),
                height: px(BODY),
                flex_shrink: 0.,
                flex_direction: FlexDirection::Column,
                row_gap: px(3.),
                ..default()
            },
        )
    };
    let left = column(commands, LEFT);
    let left = weapons::build(commands, skins, left, filters);
    let right = column(commands, RIGHT);
    let status = commands
        .spawn((
            bevy::ui_widgets::ScrollArea,
            Node {
                width: percent(100.),
                flex_grow: 1.,
                flex_basis: px(0.),
                min_height: px(26.),
                flex_shrink: 0.,
                column_gap: px(5.),
                align_items: AlignItems::Start,
                overflow: Overflow::scroll_y(),
                ..default()
            },
            ChildOf(panel),
        ))
        .id();
    let footer = group(
        commands,
        panel,
        Node {
            width: percent(100.),
            height: px(20.),
            flex_shrink: 0.,
            column_gap: px(5.),
            ..default()
        },
    );
    let pages = group(
        commands,
        footer,
        Node {
            column_gap: px(5.),
            ..default()
        },
    );
    let mut add = |kind, caption: &str| button(commands, skins, footer, kind, caption, 60., true);
    let refresh = add(Kind::Refresh, tr!("Refresh"));
    let ok = add(Kind::Ok, tr!("Ok"));
    let apply = add(Kind::Apply, tr!("Apply"));
    let reset = add(Kind::Reset, tr!("Reset"));
    add(Kind::Close, tr!("Close"));
    // The four buttons of OTClient stand at the right edge.
    commands
        .entity(ok)
        .entry::<Node>()
        .and_modify(|mut node| node.margin.left = Val::Auto);
    Window {
        root,
        left,
        column: right,
        right: None,
        status: Region::new(status),
        pages: Region::new(pages),
        apply,
        reset,
        refresh,
    }
}

impl Window {
    pub fn list(&self) -> Entity {
        self.left.list
    }
    pub fn show(&mut self, commands: &mut Commands, draw: &Draw, lists: &mut Query<&mut List>) {
        let (skins, panel, state) = (draw.skins, draw.panel, draw.state);
        self.left.show(commands, draw, lists);
        let matching = matches!(
            (&self.right, state.page),
            (Some(Right::Perks(_)), Page::Perks) | (Some(Right::Shaping(_)), Page::Shaping)
        );
        if !matching {
            commands.entity(self.column).despawn_children();
            self.right = Some(match state.page {
                Page::Perks => Right::Perks(tree::build(commands, skins, self.column)),
                Page::Shaping => {
                    Right::Shaping(Box::new(shaping::build(commands, skins, self.column)))
                }
            });
        }
        match &mut self.right {
            Some(Right::Perks(tree)) => tree.show(commands, draw),
            Some(Right::Shaping(view)) => view.show(commands, draw),
            None => {}
        }
        let row = self.pages.entity;
        let pages = panel.state_selected.then_some(state.page);
        self.pages.show(commands, pages, |commands, pages| {
            let Some(open) = pages else { return };
            for (page, caption) in [(Page::Perks, tr!("Perks")), (Page::Shaping, tr!("Shaping"))] {
                let tab = button(commands, skins, row, Kind::Page(page), caption, 60., true);
                press(commands, tab, page == *open);
            }
        });
        self.show_status(commands, draw);

        let free = panel.selected && !draft::busy(panel) && !state.draft.applying;
        let saved = draw
            .saved
            .weapon_entry()
            .is_some_and(|entry| entry.levels.iter().any(|level| level.selected.is_some()));
        let changes = free && !panel.mutation_uncertain;
        enable(commands, self.apply, changes && state.draft.unsaved());
        enable(commands, self.reset, changes && saved);
        enable(commands, self.refresh, free);
    }

    fn show_status(&mut self, commands: &mut Commands, draw: &Draw) {
        let (skins, state, line) = (draw.skins, draw.state, self.status.entity);
        let next = Status {
            text: status(draw),
            dismiss: state.recovery_notice.is_some().then(|| tr!("Dismiss")),
            logout: draw
                .panel
                .recovery_guidance
                .is_some()
                .then(|| tr!("Logout")),
        };
        self.status.show(commands, next, |commands, status| {
            let text = label(commands, skins, line, status.text.clone(), None);
            commands
                .entity(text)
                .entry::<Node>()
                .and_modify(|mut node| {
                    node.flex_grow = 1.;
                    node.flex_basis = px(0.);
                    node.min_width = px(0.);
                });
            for (kind, caption) in [
                (Kind::AcknowledgeNotice, status.dismiss),
                (Kind::LogoutToReconnect, status.logout),
            ] {
                if let Some(caption) = caption {
                    button(commands, skins, line, kind, caption, 70., true);
                }
            }
        });
    }
}

/// Everything the player has to know now, one message to a line.
fn status(draw: &Draw) -> String {
    let (panel, state) = (draw.panel, draw.state);
    let mut lines: Vec<String> = Vec::new();
    if !panel.selected {
        lines.push(tr!("Weapon proficiency is unavailable in this session").into());
    }
    if draft::busy(panel) || (panel.pending && panel.catalogue.is_none()) {
        lines.push(tr!("Waiting for the server…").into());
    }
    let notice = state.recovery_notice.as_ref().map(|notice| &*notice.text);
    lines.extend(panel.feedback.map(str::to_owned));
    lines.extend(panel.recovery_guidance.map(str::to_owned));
    lines.extend(
        notice
            .filter(|notice| panel.feedback != Some(*notice))
            .map(str::to_owned),
    );
    let feedback = &state.draft.feedback;
    lines.extend(
        panel
            .result
            .as_deref()
            .map(outcome)
            .filter(|result| {
                *result != oteryn_client_ui::localization::tr(ACCEPTED) || feedback.is_empty()
            })
            .map(str::to_owned),
    );
    if !feedback.is_empty() {
        lines.push(feedback.clone());
    }
    if state.filters.unknown > 0 {
        lines.push(lfmt!(
            "The server has yet to describe {} of the weapons for this filter.",
            state.filters.unknown
        ));
    }
    lines.join("\n")
}

/// A small star: silver while the player levels the weapon, gold once it is mastered.
pub(super) fn star(commands: &mut Commands, parent: Entity, size: f32, color: Color) {
    let holder = commands
        .spawn((
            Node {
                width: px(size),
                height: px(size),
                flex_shrink: 0.,
                align_items: AlignItems::Center,
                justify_content: JustifyContent::Center,
                ..default()
            },
            bevy::picking::Pickable::IGNORE,
            ChildOf(parent),
        ))
        .id();
    let drawn = commands
        .spawn((
            Node {
                width: px(size),
                height: px(size),
                flex_shrink: 0.,
                ..default()
            },
            bevy::picking::Pickable::IGNORE,
            ChildOf(holder),
        ))
        .id();
    // Two squares, one of them turned, make eight points.
    let side = size * 0.7;
    for turn in [0., 45.] {
        commands.spawn((
            Node {
                position_type: PositionType::Absolute,
                left: px((size - side) / 2.),
                top: px((size - side) / 2.),
                width: px(side),
                height: px(side),
                ..default()
            },
            UiTransform::from_rotation(Rot2::degrees(turn)),
            BackgroundColor(color),
            bevy::picking::Pickable::IGNORE,
            ChildOf(drawn),
        ));
    }
    let gold = color == GOLD;
    let (picture, size) = if size < 10. {
        (art::TINY_STARS[usize::from(gold)], 5.)
    } else {
        let silver = color == SILVER;
        (art::STARS[if gold { 2 } else { usize::from(silver) }], 10.)
    };
    parts::local_over(commands, holder, drawn, picture, size, Color::WHITE);
}
pub(super) const DARK: Color = Color::srgb_u8(48, 48, 48);
const SILVER: Color = Color::srgb_u8(192, 192, 192);
const GOLD: Color = Color::srgb_u8(224, 172, 48);
pub(super) fn metal(mastered: bool) -> Color {
    if mastered { GOLD } else { SILVER }
}
pub(super) fn hover(commands: &mut Commands, entity: Entity, text: impl Into<String>) {
    commands.entity(entity).try_insert(HoverText(text.into()));
}
