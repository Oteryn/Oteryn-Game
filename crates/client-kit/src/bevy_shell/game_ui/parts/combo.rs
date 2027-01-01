//! The combo box of OTClient's corelib/ui/uicombobox.lua: opens on the press, the wheel over it
//! changes the option, Escape or a press outside closes the menu.
use super::*;
use crate::bevy_shell::ui::sheet;
use crate::bevy_shell::{local_art::skin::Dress, ui::window_layout::wheel_zooms};
use bevy::{
    ecs::system::SystemParam,
    input::{ButtonState, keyboard::KeyboardInput},
    input_focus::{FocusCause, InputFocus, tab_navigation::TabIndex},
    picking::{
        events::{PointerPress, PointerScroll},
        hover::Hovered,
        pointer::PointerButton,
    },
    ui::{Checked, InteractionDisabled, Pressed},
    ui_widgets::{Activate, Button, ScrollArea, ScrollIntoView},
    window::PrimaryWindow,
};

/// An entry of 17 px with OTClient's margin of 1 px on both sides.
const ENTRY: f32 = 19.;
/// A longer menu scrolls.
const VISIBLE: usize = 10;

/// The state of a combo box, on the entity `combo` returns.
#[derive(Component, Debug)]
pub struct Combo {
    pub options: Vec<String>,
    pub selected: usize,
    caption: Entity,
}

#[derive(Component)]
pub struct Menu {
    combo: Entity,
    window: Vec2,
}
#[derive(Component)]
pub(super) struct Entry {
    menu: Entity,
    index: usize,
}

/// A combo box; the player's choice arrives as `ValueChange<usize>`.
pub fn combo(
    commands: &mut Commands,
    skins: &Skins,
    parent: Entity,
    options: Vec<String>,
    selected: usize,
    width: f32,
) -> Entity {
    let caption = commands
        .spawn(source::button_caption(
            options.get(selected).cloned().unwrap_or_default(),
            skins.font.clone(),
        ))
        .id();
    let entity = commands
        .spawn((
            source::button(skins.buttons.clone(), width),
            Combo {
                options,
                selected,
                caption,
            },
            ChildOf(parent),
        ))
        .add_child(caption)
        .observe(pressed)
        .observe(activated)
        .observe(wheel)
        .id();
    arrow(commands, entity, false);
    commands.entity(entity).try_insert(Dress::DropDown);
    entity
}

#[derive(SystemParam)]
struct Opener<'w, 's> {
    commands: Commands<'w, 's>,
    skins: Res<'w, Skins>,
    guard: ModalGuard<'w, 's>,
    combos: Query<
        'w,
        's,
        (
            &'static Combo,
            &'static ComputedNode,
            &'static UiGlobalTransform,
        ),
        Without<InteractionDisabled>,
    >,
    windows: Query<'w, 's, &'static Window, With<PrimaryWindow>>,
}

fn pressed(event: On<PointerPress>, mut opener: Opener) {
    if event.button == PointerButton::Primary {
        opener.open(event.entity);
    }
}
/// Enter or Space on the focused box; a click has opened the menu with its press.
fn activated(event: On<Activate>, mut opener: Opener) {
    opener.open(event.entity);
}

impl Opener<'_, '_> {
    fn open(&mut self, entity: Entity) {
        let (Ok((combo, node, transform)), Ok(window)) =
            (self.combos.get(entity), self.windows.single())
        else {
            return;
        };
        if combo.options.is_empty() || !self.guard.allows(entity) {
            return;
        }
        let factor = node.inverse_scale_factor();
        let size = node.size() * factor;
        let at = transform.translation * factor - size / 2.;
        let physical = window.physical_size().as_vec2();
        let view = physical * factor;
        let height = combo.options.len().min(VISIBLE) as f32 * ENTRY + 2.;
        // A menu that does not fit below moves up until it does (`UIPopupMenu`).
        let top = (at.y + size.y).min(view.y - height).max(0.);
        let commands = &mut self.commands;
        commands.entity(entity).try_insert(Checked);
        let menu = commands
            .spawn((
                Menu {
                    combo: entity,
                    window: Vec2::new(window.width(), window.height()),
                },
                GameModal,
                style::MENU_LAYER,
                sheet::styled(
                    "Combo box menu",
                    Node {
                        position_type: PositionType::Absolute,
                        width: percent(100.),
                        height: percent(100.),
                        ..default()
                    },
                ),
            ))
            .observe(outside)
            .id();
        let frame = commands
            .spawn((
                sheet::styled(
                    "part.combo.menu",
                    Node {
                        position_type: PositionType::Absolute,
                        left: px(at.x),
                        top: px(top),
                        width: px(size.x),
                        height: px(height),
                        ..default()
                    },
                ),
                BackgroundColor(style::MENU),
                style::sunken(),
                ChildOf(menu),
            ))
            .id();
        let first = (combo.selected + 1).saturating_sub(VISIBLE);
        let entries = commands
            .spawn((
                ScrollArea,
                ScrollPosition(Vec2::new(0., first as f32 * ENTRY)),
                sheet::styled(
                    "part.combo.entries",
                    Node {
                        flex_grow: 1.,
                        flex_basis: px(0.),
                        height: percent(100.),
                        overflow: Overflow::scroll_y(),
                        flex_direction: FlexDirection::Column,
                        ..default()
                    },
                ),
                ChildOf(frame),
            ))
            .id();
        for (index, option) in combo.options.iter().enumerate() {
            let entry = commands
                .spawn((
                    Entry { menu, index },
                    Button,
                    Hovered::default(),
                    TabIndex(0),
                    sheet::styled(
                        "part.combo.entry",
                        Node {
                            height: px(ENTRY - 2.),
                            flex_shrink: 0.,
                            align_items: AlignItems::Center,
                            overflow: Overflow::clip(),
                            ..default()
                        },
                    ),
                    BackgroundColor(Color::NONE),
                    ChildOf(entries),
                ))
                .observe(pick)
                .id();
            let text = commands
                .spawn(source::text(
                    option.clone(),
                    source::font(self.skins.font.clone(), false),
                ))
                .id();
            commands.entity(entry).add_child(text);
        }
        if combo.options.len() > VISIBLE {
            scrollbar(commands, frame, entries);
        }
    }
}

fn close(
    commands: &mut Commands,
    outcomes: &mut Outcomes,
    entity: Entity,
    menu: &Menu,
    picked: Option<usize>,
) {
    commands.entity(entity).try_despawn();
    outcomes.choices.push((menu.combo, picked));
}

/// Any press beside the menu closes it and reaches nothing else.
fn outside(
    mut event: On<PointerPress>,
    menus: Query<&Menu>,
    mut outcomes: ResMut<Outcomes>,
    mut commands: Commands,
) {
    event.propagate(false);
    if event.entity == event.original_event_target()
        && let Ok(menu) = menus.get(event.entity)
    {
        close(&mut commands, &mut outcomes, event.entity, menu, None);
    }
}

fn pick(
    event: On<Activate>,
    entries: Query<&Entry>,
    menus: Query<&Menu>,
    mut outcomes: ResMut<Outcomes>,
    mut commands: Commands,
) {
    if let Ok(entry) = entries.get(event.entity)
        && let Ok(menu) = menus.get(entry.menu)
    {
        close(
            &mut commands,
            &mut outcomes,
            entry.menu,
            menu,
            Some(entry.index),
        );
    }
}

/// Moves the keyboard into a new menu and answers Escape and the arrows there.
pub(super) fn keys(
    mut commands: Commands,
    mut keys: MessageReader<KeyboardInput>,
    menus: Query<(Entity, Ref<Menu>)>,
    entries: Query<(Entity, &Entry)>,
    combos: Query<&Combo>,
    windows: Query<&Window, With<PrimaryWindow>>,
    mut state: (ResMut<InputFocus>, ResMut<Outcomes>),
) {
    let Ok((entity, menu)) = menus.single() else {
        keys.clear();
        return;
    };
    let (focus, outcomes) = (&mut state.0, &mut state.1);
    // OTClient closes its menus when the window is resized.
    let moved = windows
        .single()
        .is_ok_and(|window| Vec2::new(window.width(), window.height()) != menu.window);
    let Some(combo) = combos.get(menu.combo).ok().filter(|_| !moved) else {
        keys.clear();
        close(&mut commands, outcomes, entity, &menu, None);
        return;
    };
    let mut target = menu.is_added().then_some(combo.selected);
    if menu.is_added() {
        // The key that opened the menu.
        keys.clear();
    }
    let at = focus
        .get()
        .and_then(|focused| entries.get(focused).ok())
        .map_or(combo.selected, |(_, entry)| entry.index);
    for key in keys.read() {
        if key.state != ButtonState::Pressed {
            continue;
        }
        match key.key_code {
            KeyCode::Escape => {
                close(&mut commands, outcomes, entity, &menu, None);
                return;
            }
            KeyCode::ArrowUp => target = Some(target.unwrap_or(at).saturating_sub(1)),
            KeyCode::ArrowDown => {
                target =
                    Some((target.unwrap_or(at) + 1).min(combo.options.len().saturating_sub(1)));
            }
            _ => {}
        }
    }
    if let Some(index) = target
        && let Some((entry, _)) = entries.iter().find(|(_, entry)| entry.index == index)
    {
        focus.set(entry, FocusCause::Navigated);
        if !menu.is_added() {
            commands.trigger(ScrollIntoView { entity: entry });
        }
    }
}

pub(super) fn paint(
    focus: Res<InputFocus>,
    mut entries: Query<(Entity, &Hovered, &Children, &mut BackgroundColor), With<Entry>>,
    mut texts: Query<&mut TextColor>,
) {
    for (entity, hovered, children, mut ground) in &mut entries {
        let (fill, ink) = if hovered.get() || focus.get() == Some(entity) {
            (style::MENU_HOVER, style::MENU_HOVER_TEXT)
        } else {
            (Color::NONE, source::TEXT_COLOR)
        };
        if ground.0 != fill {
            ground.0 = fill;
            for child in children {
                if let Ok(mut color) = texts.get_mut(*child) {
                    color.0 = ink;
                }
            }
        }
    }
}

pub fn project(combos: Query<&Combo, Changed<Combo>>, mut texts: Query<&mut Text>) {
    for combo in &combos {
        let caption = combo.options.get(combo.selected).map_or("", String::as_str);
        if let Ok(mut text) = texts.get_mut(combo.caption)
            && text.0 != caption
        {
            text.0 = caption.to_owned();
        }
    }
}

/// Runs in `Last`; see `Outcomes`.
pub(super) fn deliver(
    mut commands: Commands,
    mut outcomes: ResMut<Outcomes>,
    mut combos: Query<&mut Combo>,
    mut focus: ResMut<InputFocus>,
) {
    if outcomes.choices.is_empty() {
        return;
    }
    for (entity, picked) in std::mem::take(&mut outcomes.choices) {
        let Ok(mut combo) = combos.get_mut(entity) else {
            continue;
        };
        commands.entity(entity).try_remove::<(Checked, Pressed)>();
        focus.set(entity, FocusCause::Navigated);
        // OTClient stays silent for the option that is already chosen.
        if let Some(index) = picked.filter(|index| *index != combo.selected) {
            combo.selected = index;
            commands.trigger(chosen(entity, index));
        }
    }
}

fn wheel(
    mut event: On<PointerScroll>,
    mut combos: Query<&mut Combo, Without<InteractionDisabled>>,
    guard: ModalGuard,
    keys: Option<Res<ButtonInput<KeyCode>>>,
    mut commands: Commands,
) {
    let entity = event.entity;
    let y = event.y;
    let Ok(mut combo) = combos.get_mut(entity) else {
        return;
    };
    event.propagate(false);
    if y == 0. || wheel_zooms(keys.as_deref()) || !guard.allows(entity) {
        return;
    }
    let next = if y > 0. {
        combo.selected.checked_sub(1)
    } else {
        Some(combo.selected + 1).filter(|index| *index < combo.options.len())
    };
    if let Some(index) = next {
        combo.selected = index;
        commands.trigger(chosen(entity, index));
    }
}
