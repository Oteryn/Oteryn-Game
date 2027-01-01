//! A list or a grid that draws only the cells in view, for thousands of rows.
//! A fixed pool of cells moves with the scroll position; `FillCell` asks for their content.
use super::*;
use crate::bevy_shell::ui::sheet;
use bevy::{
    input::{ButtonState, keyboard::KeyboardInput},
    input_focus::{FocusedInput, tab_navigation::TabIndex},
    picking::{events::PointerPress, hover::Hovered, pointer::PointerButton},
    ui_widgets::ScrollArea,
};
use std::time::Duration;

/// OTClient's `UIWidget::onMousePress`: the second press within this time is a double click.
const DOUBLE_CLICK: Duration = Duration::from_millis(200);

/// Full-width rows of this height, or tiles of this size with as many columns as fit.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Cells {
    Rows(f32),
    Tiles(Vec2),
}

#[derive(Clone, Copy, Debug)]
pub struct ListSpec {
    pub cells: Cells,
    pub count: usize,
    pub selected: Option<usize>,
    /// The window and role whose scroll position survives a rebuild (`RememberScroll`).
    pub remember: Option<(&'static str, u32)>,
}

/// The state of a list, on the entity `list` returns.
#[derive(Component, Debug)]
pub struct List {
    cells: Cells,
    count: usize,
    selected: Option<usize>,
    columns: usize,
    revision: u64,
    reveal: bool,
    viewport: Entity,
    content: Entity,
    pressed: Option<(usize, Duration)>,
}
impl List {
    /// New rows, for example after a search; every cell in view is filled again.
    pub fn show(&mut self, count: usize, selected: Option<usize>) {
        self.count = count;
        self.selected = selected.filter(|index| *index < count);
        self.revision += 1;
        self.pressed = None;
    }
    /// Selects without an event and scrolls to the row.
    pub fn select(&mut self, index: Option<usize>) {
        self.selected = index.filter(|index| *index < self.count);
        self.reveal = true;
    }
    pub fn selected(&self) -> Option<usize> {
        self.selected
    }
    /// Whether Left and Right move the selection too, as Up and Down always do.
    pub fn steps_sideways(&self) -> bool {
        matches!(self.cells, Cells::Tiles(_))
    }
}

/// A drawn cell and the row it shows now.
#[derive(Component, Debug)]
pub struct Cell {
    list: Entity,
    order: usize,
    index: Option<usize>,
    revision: u64,
}
impl Cell {
    pub fn list(&self) -> Entity {
        self.list
    }
    pub fn index(&self) -> Option<usize> {
        self.index
    }
}

/// Sent to the list for each cell that now shows another row: spawn its content under `cell`,
/// which is empty. A list whose rows come in pages asks the server for the next one here.
#[derive(EntityEvent, Clone, Copy, Debug)]
pub struct FillCell {
    #[event_target]
    pub list: Entity,
    pub index: usize,
    pub cell: Entity,
}

/// Sent to the list for a double click on a row.
#[derive(EntityEvent, Clone, Copy, Debug)]
pub struct Opened {
    #[event_target]
    pub list: Entity,
    pub index: usize,
}

/// A list that fills its parent. The player's choice arrives as `ValueChange<usize>`.
pub fn list(commands: &mut Commands, parent: Entity, spec: ListSpec) -> Entity {
    let content = commands
        .spawn(sheet::styled(
            "part.list.content",
            Node {
                width: percent(100.),
                height: px(0.),
                flex_shrink: 0.,
                ..default()
            },
        ))
        .id();
    let viewport = commands
        .spawn((
            ScrollArea,
            sheet::styled(
                "part.list.viewport",
                Node {
                    flex_grow: 1.,
                    flex_basis: px(0.),
                    height: percent(100.),
                    overflow: Overflow::scroll_y(),
                    flex_direction: FlexDirection::Column,
                    ..default()
                },
            ),
        ))
        .add_child(content)
        .id();
    if let Some((window, role)) = spec.remember {
        commands
            .entity(viewport)
            .try_insert(super::super::dialog::RememberScroll(window, role));
    }
    let entity = commands
        .spawn((
            List {
                cells: spec.cells,
                count: spec.count,
                selected: spec.selected.filter(|index| *index < spec.count),
                columns: 1,
                revision: 0,
                reveal: spec.remember.is_none(),
                viewport,
                content,
                pressed: None,
            },
            TabIndex(0),
            sheet::styled(
                "part.list",
                Node {
                    width: percent(100.),
                    flex_grow: 1.,
                    flex_basis: px(0.),
                    ..default()
                },
            ),
            BackgroundColor(style::GROUND),
            style::sunken(),
            ChildOf(parent),
        ))
        .add_child(viewport)
        .observe(key)
        .id();
    scrollbar(commands, entity, viewport);
    entity
}

pub fn project(
    mut commands: Commands,
    mut lists: Query<(Entity, &mut List)>,
    mut areas: Query<(&ComputedNode, &mut ScrollPosition)>,
    mut nodes: Query<&mut Node>,
    mut cells: Query<(Entity, &mut Cell)>,
) {
    for (entity, mut list) in &mut lists {
        let Ok((area, mut scroll)) = areas.get_mut(list.viewport) else {
            continue;
        };
        let view = area.size() * area.inverse_scale_factor();
        if view.min_element() <= 0. {
            continue;
        }
        let (width, height, columns) = match list.cells {
            Cells::Rows(height) => (view.x, height.max(1.), 1),
            Cells::Tiles(size) => {
                let size = size.max(Vec2::ONE);
                (size.x, size.y, ((view.x / size.x) as usize).max(1))
            }
        };
        if list.columns != columns {
            list.columns = columns;
        }
        let total = list.count.div_ceil(columns) as f32 * height;
        let mut top = scroll.0.y;
        if list.reveal {
            list.reveal = false;
            if let Some(index) = list.selected {
                let row = (index / columns) as f32 * height;
                top = top.min(row).max(row + height - view.y);
            }
        }
        top = top.clamp(0., (total - view.y).max(0.));
        if scroll.0.y != top {
            scroll.0.y = top;
        }
        if let Ok(mut content) = nodes.get_mut(list.content)
            && content.height != px(total)
        {
            content.height = px(total);
        }

        let needed = ((view.y / height).ceil() as usize + 1) * columns;
        let pool = cells.iter().filter(|(_, cell)| cell.list == entity).count();
        for order in pool..needed {
            commands
                .spawn((
                    Cell {
                        list: entity,
                        order,
                        index: None,
                        revision: list.revision,
                    },
                    Hovered::default(),
                    sheet::styled(
                        "part.list.cell",
                        Node {
                            position_type: PositionType::Absolute,
                            display: Display::None,
                            align_items: AlignItems::Center,
                            overflow: Overflow::clip(),
                            ..default()
                        },
                    ),
                    BackgroundColor(Color::NONE),
                    BorderColor::all(Color::NONE),
                    ChildOf(list.content),
                ))
                .observe(press);
        }
        if pool < needed {
            // The new cells exist from the next frame on; a cell's row depends on the pool.
            continue;
        }
        let first = (top / height) as usize * columns;
        for (id, mut cell) in &mut cells {
            if cell.list != entity {
                continue;
            }
            // Each row keeps its cell while it stays in view, so a scroll refills only new rows.
            let index = first + (cell.order + pool - first % pool) % pool;
            let index = (index < list.count).then_some(index);
            if let Ok(mut node) = nodes.get_mut(id) {
                let row = index.unwrap_or(first);
                let next = Node {
                    display: if index.is_some() {
                        Display::Flex
                    } else {
                        Display::None
                    },
                    left: px((row % columns) as f32 * width),
                    top: px((row / columns) as f32 * height),
                    width: px(width),
                    height: px(height),
                    ..node.clone()
                };
                if *node != next {
                    *node = next;
                }
            }
            if cell.index == index && cell.revision == list.revision {
                continue;
            }
            cell.index = index;
            cell.revision = list.revision;
            // The window can close in this same frame, and its cells go with it.
            commands
                .entity(id)
                .queue_silenced(move |mut cell: EntityWorldMut| {
                    cell.despawn_children();
                    if let Some(index) = index {
                        cell.world_scope(|world| {
                            world.trigger(FillCell {
                                list: entity,
                                index,
                                cell: id,
                            });
                        });
                    }
                });
        }
    }
}

pub(super) fn paint(
    lists: Query<&List>,
    mut cells: Query<(&Cell, &Hovered, &mut BackgroundColor, &mut BorderColor)>,
) {
    for (cell, hovered, mut ground, mut edge) in &mut cells {
        let (Ok(list), Some(index)) = (lists.get(cell.list), cell.index) else {
            continue;
        };
        let selected = list.selected == Some(index);
        let (fill, line) = match list.cells {
            Cells::Rows(_) if selected => (style::ROW_SELECTED, Color::NONE),
            Cells::Rows(_) if hovered.get() => (style::ROW_HOVER, Color::NONE),
            Cells::Rows(_) => (style::ROWS[index % 2], Color::NONE),
            Cells::Tiles(_) if selected => (Color::NONE, style::PICKED),
            Cells::Tiles(_) if hovered.get() => (Color::NONE, style::TILE_HOVER),
            Cells::Tiles(_) => (Color::NONE, Color::NONE),
        };
        if ground.0 != fill {
            ground.0 = fill;
        }
        let line = BorderColor::all(line);
        if *edge != line {
            *edge = line;
        }
    }
}

/// OTClient gives a row the focus on the press, not on the release.
fn press(
    mut event: On<PointerPress>,
    cells: Query<&Cell>,
    mut lists: Query<&mut List>,
    guard: ModalGuard,
    time: Res<Time<Real>>,
    mut commands: Commands,
) {
    event.propagate(false);
    let Ok(cell) = cells.get(event.entity) else {
        return;
    };
    if event.button != PointerButton::Primary || !guard.allows(event.entity) {
        return;
    }
    let (Some(index), Ok(mut list)) = (cell.index, lists.get_mut(cell.list)) else {
        return;
    };
    let now = time.elapsed();
    let double = list
        .pressed
        .is_some_and(|(last, at)| last == index && now.saturating_sub(at) <= DOUBLE_CLICK);
    list.pressed = (!double).then_some((index, now));
    if list.selected != Some(index) {
        list.selected = Some(index);
        commands.trigger(chosen(cell.list, index));
    }
    if double {
        commands.trigger(Opened {
            list: cell.list,
            index,
        });
    }
}

/// The arrow keys move the selection and stop at the ends, as `focusNextChild` does; a held key
/// repeats.
fn key(
    mut event: On<FocusedInput<KeyboardInput>>,
    mut lists: Query<&mut List>,
    guard: ModalGuard,
    keys: Option<Res<ButtonInput<KeyCode>>>,
    mut commands: Commands,
) {
    let entity = event.focused_entity;
    if event.input.state != ButtonState::Pressed
        || !crate::bevy_shell::input::plain_keys(keys.as_deref())
        || !guard.allows(entity)
    {
        return;
    }
    let Ok(mut list) = lists.get_mut(entity) else {
        return;
    };
    let tiles = list.steps_sideways();
    let (step, forward) = match event.input.key_code {
        KeyCode::ArrowUp => (list.columns, false),
        KeyCode::ArrowDown => (list.columns, true),
        KeyCode::ArrowLeft if tiles => (1, false),
        KeyCode::ArrowRight if tiles => (1, true),
        _ => return,
    };
    event.propagate(false);
    let next = match list.selected {
        None => Some(0),
        Some(index) if forward => index.checked_add(step),
        Some(index) => index.checked_sub(step),
    };
    if let Some(index) = next.filter(|index| *index < list.count) {
        list.select(Some(index));
        commands.trigger(chosen(entity, index));
    }
}
