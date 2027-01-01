//! Source-sized action rows; assignment and activation stay with the existing owner.
use super::super::{owner::HostOwner, ui::Skins};
use crate::bevy_shell::game_ui::modal::ModalGuard;
use crate::bevy_shell::gameplay_dialogs::{
    art::{self, ArtSlot},
    popup,
    scale::{Module, ModuleScale, Scaled, ScaledFont},
};
/// The action-bar module's scale tag for a node of `size` at 100%.
fn bar_size(size: Vec2) -> Scaled {
    Scaled {
        module: Module::ActionBars,
        size,
    }
}
/// The action-bar module's scale tag for a text of `size` pixels at 100%.
fn bar_font(size: f32) -> ScaledFont {
    ScaledFont {
        module: Module::ActionBars,
        size,
    }
}
use crate::bevy_shell::hints::Hint;
use crate::bevy_shell::ui::sheet;
use crate::play::BarGesture;
use bevy::{
    picking::{
        events::{PointerCancel, PointerDragEnd, PointerRelease},
        pointer::PointerButton,
    },
    prelude::*,
    ui::{InteractionDisabled, Pressed},
    ui_widgets::{Activate, Button as WidgetButton},
};
use oteryn_client_ui_bevy as source;

pub mod arrows;
pub mod cooldown;
pub mod docks;
pub mod drag_picture;
mod dragdrop;
pub mod editor;
pub mod menu;
mod skin;

use menu::{close_menu, edit_click};
pub mod projection;

use super::otui::action_style::{self, ICON_SIZE, SCROLL_SIZE, SLOT_GAP, SLOT_SIZE};
use super::shared::ROW_SLOTS;

#[derive(Component, Clone, Copy, PartialEq, Eq)]
pub enum ActionControl {
    Slot(usize),
    /// One lock for all bars of a side.
    Lock(crate::play::BarDock),
    Scroll(usize, i8),
    Jump(usize, i8),
}
/// A row of the slot popup menu.
#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
pub enum MenuChoice {
    AssignSpell,
    AssignObject,
    SetText,
    AssignPassive,
    AssignAction,
    EditHotkey,
    AssignMulti,
    Clear,
    Lock,
    Hide,
    ResetZoom,
}
/// The hotkey of a slot, drawn small in its top-right corner.
#[derive(Component)]
pub struct SlotHotkey(pub usize);
#[derive(Component)]
pub struct MenuEntry {
    pub slot: usize,
    pub generation: u64,
    pub choice: MenuChoice,
}
/// The open slot popup menu.
#[derive(Resource, Default)]
pub struct SlotMenu(pub Option<Entity>);
#[derive(Component)]
pub struct Generation(pub u64);
#[derive(Component)]
pub struct BarRow(pub usize);
#[derive(Resource, Default)]
pub struct BarCapacities(pub [usize; 9]);
#[derive(Component)]
pub struct DockAnchor(pub crate::play::BarDock);
#[derive(Component)]
pub struct SlotCaption(pub usize);
#[derive(Component)]
pub struct SlotIcon(pub usize, pub Option<projection::SlotArtwork>);
#[derive(Component)]
struct SlotCooldown(usize);
/// The time left in the middle of a slot.
#[derive(Component)]
pub struct SlotSeconds(pub usize);
/// The shade over a slot whose spell or item cannot be used now.
#[derive(Component)]
pub struct SlotGrey(pub usize);
#[derive(Component)]
pub struct ActionHint;
#[derive(Component)]
pub struct CooldownLine;

pub fn install(app: &mut App) {
    editor::install(app);
    skin::install(app);
    app.init_resource::<editor::EditorState>()
        .init_resource::<SlotMenu>()
        .init_resource::<BarCapacities>()
        .init_resource::<drag_picture::SlotDrag>()
        .add_systems(Startup, (setup, editor::setup).after(super::setup))
        .add_systems(
            Update,
            (
                close_menu,
                projection::project
                    .before(super::projection::prepare_item_appearances)
                    .run_if(crate::bevy_shell::frame_pacing::InterfacePace::turn),
                editor::project,
                cooldown::project,
                projection::parameter_feedback,
                projection::slot_timers,
                projection::slot_states,
                docks::mark_multi,
                drag_picture::project,
            )
                .chain(),
        );
}

pub fn setup(
    mut commands: Commands,
    skins: Res<Skins>,
    regions: Res<super::GameRegions>,
    mut images: ResMut<Assets<Image>>,
    local: Option<ResMut<crate::bevy_shell::local_art::LocalArt>>,
    parents: Query<&ChildOf>,
    children: Query<&Children>,
) {
    let pictures = docks::slot_art(&mut images, local);
    // The bottom node holds every bar until its dock is known.
    let [bars, _, _] = docks::spawn(&mut commands, &skins, &regions, &parents, &children);
    for bar in 0..9 {
        let row = commands
            .spawn((
                BarRow(bar),
                crate::bevy_shell::gameplay_dialogs::scale::ModuleRoot(Module::ActionBars),
                sheet::styled(
                    "action_bar.row",
                    Node {
                        width: percent(100.),
                        min_height: px(SLOT_SIZE),
                        height: px(SLOT_SIZE),
                        flex_shrink: 0.,
                        column_gap: px(SLOT_GAP),
                        row_gap: px(SLOT_GAP),
                        overflow: Overflow::clip(),
                        ..default()
                    },
                ),
            ))
            .id();
        let previous = arrows(&mut commands, &skins, bar, -1);
        commands.entity(row).add_child(previous);
        for local in 0..ROW_SLOTS {
            let slot = bar * ROW_SLOTS + local;
            let entity =
                control_button(&mut commands, &skins, ActionControl::Slot(slot), SLOT_SIZE);
            commands
                .entity(entity)
                .try_insert((
                    bar_size(Vec2::splat(SLOT_SIZE)),
                    bevy::picking::hover::Hovered::default(),
                ))
                .try_insert(sheet::styled(
                    "action_bar.slot",
                    Node {
                        width: px(SLOT_SIZE),
                        min_width: px(SLOT_SIZE),
                        height: px(SLOT_SIZE),
                        min_height: px(SLOT_SIZE),
                        justify_content: JustifyContent::Center,
                        align_items: AlignItems::Center,
                        flex_shrink: 0.,
                        overflow: Overflow::clip(),
                        ..default()
                    },
                ))
                .observe(edit_click)
                .observe(dragdrop::drop_slot)
                .observe(drag_picture::start)
                .observe(drag_picture::end)
                .observe(drag_picture::cancel);
            let blank = commands
                .spawn((
                    docks::SlotBlank(slot),
                    ImageNode::new(pictures.empty.clone()),
                    sheet::styled(
                        "action_bar.slot.blank",
                        Node {
                            position_type: PositionType::Absolute,
                            left: px(0.),
                            top: px(0.),
                            width: px(SLOT_SIZE),
                            height: px(SLOT_SIZE),
                            ..default()
                        },
                    ),
                    bar_size(Vec2::splat(SLOT_SIZE)),
                    Visibility::Hidden,
                    Pickable::IGNORE,
                ))
                .id();
            let icon = commands
                .spawn((
                    SlotIcon(slot, None),
                    ImageNode {
                        color: Color::NONE,
                        ..default()
                    },
                    sheet::styled(
                        "action_bar.slot.icon",
                        Node {
                            position_type: PositionType::Absolute,
                            width: px(ICON_SIZE),
                            height: px(ICON_SIZE),
                            ..default()
                        },
                    ),
                    bar_size(Vec2::splat(ICON_SIZE)),
                    Pickable::IGNORE,
                ))
                .id();
            let caption = commands
                .spawn((
                    SlotCaption(slot),
                    bevy::ui::widget::TextShadow {
                        offset: Vec2::new(1., 1.),
                        color: Color::BLACK,
                    },
                    source::text("", source::font(skins.font.clone(), true)),
                    bar_font(8.),
                ))
                .try_insert((
                    TextLayout {
                        justify: Justify::Center,
                        ..TextLayout::no_wrap()
                    },
                    sheet::styled(
                        "action_bar.slot.caption",
                        Node {
                            position_type: PositionType::Absolute,
                            bottom: px(action_style::PARAM_BOTTOM),
                            left: px(action_style::PARAM_LEFT),
                            right: px(action_style::PARAM_RIGHT),
                            max_width: percent(100.),
                            max_height: percent(66.),
                            ..default()
                        },
                    ),
                ))
                .id();
            let hotkey = commands
                .spawn((
                    SlotHotkey(slot),
                    bevy::ui::widget::TextShadow {
                        offset: Vec2::new(1., 1.),
                        color: Color::BLACK,
                    },
                    source::text("", source::font(skins.font.clone(), true)),
                    bar_font(8.),
                    sheet::styled(
                        "action_bar.slot.hotkey",
                        Node {
                            position_type: PositionType::Absolute,
                            top: px(action_style::HOTKEY_TOP),
                            right: px(action_style::HOTKEY_RIGHT),
                            ..default()
                        },
                    ),
                ))
                .id();
            let overlay = commands
                .spawn((
                    SlotCooldown(slot),
                    Name::new(format!("Action slot {} cooldown", slot + 1)),
                    Pickable::IGNORE,
                    sheet::styled_as(
                        "action_bar.slot.cooldown",
                        Node {
                            position_type: PositionType::Absolute,
                            width: percent(100.),
                            height: percent(100.),
                            display: Display::None,
                            ..default()
                        },
                    ),
                    cooldown::sweep(0, action_style::PROGRESS),
                ))
                .id();
            let seconds = commands
                .spawn((
                    Pickable::IGNORE,
                    sheet::styled(
                        "action_bar.slot.seconds",
                        Node {
                            position_type: PositionType::Absolute,
                            width: percent(100.),
                            height: percent(100.),
                            align_items: AlignItems::Center,
                            justify_content: JustifyContent::Center,
                            ..default()
                        },
                    ),
                    children![(
                        SlotSeconds(slot),
                        bevy::ui::widget::TextShadow {
                            offset: Vec2::new(1., 1.),
                            color: Color::BLACK,
                        },
                        source::text("", source::font(skins.font.clone(), true)),
                        bar_font(11.),
                    )],
                ))
                .id();
            // The original veil lies between the picture and the texts, inside the slot's edge.
            let grey = commands
                .spawn((
                    SlotGrey(slot),
                    Name::new(format!("Action slot {} unusable", slot + 1)),
                    Pickable::IGNORE,
                    sheet::styled_as(
                        "action_bar.unusable",
                        Node {
                            position_type: PositionType::Absolute,
                            display: Display::None,
                            ..default()
                        },
                    ),
                    BackgroundColor(Color::srgba(0., 0., 0., 0.5)),
                ))
                .id();
            docks::veil(&mut commands, grey, pictures.veil.as_ref());
            commands
                .entity(entity)
                .add_children(&[blank, icon, grey, overlay, seconds, caption, hotkey]);
            docks::multi_mark(&mut commands, slot, entity, pictures.multi.as_ref());
            commands.entity(row).add_child(entity);
        }
        let next = arrows(&mut commands, &skins, bar, 1);
        commands.entity(row).add_child(next);
        commands.entity(bars).add_child(row);
    }
    let cooldown = commands
        .spawn((
            CooldownLine,
            sheet::styled(
                "action_bar.cooldowns",
                Node {
                    width: percent(100.),
                    overflow: Overflow::clip(),
                    ..default()
                },
            ),
        ))
        .id();
    let hint = commands
        .spawn((
            ActionHint,
            source::text("", source::font(skins.font.clone(), true)),
            sheet::styled(
                "action_bar.hint",
                Node {
                    max_height: px(13.),
                    overflow: Overflow::clip(),
                    ..default()
                },
            ),
        ))
        .id();
    commands
        .entity(regions.bars)
        .add_children(&[cooldown, hint]);
}

#[derive(Component)]
struct ArrowGroup(usize);

pub fn arrows(commands: &mut Commands, skins: &Skins, bar: usize, step: i8) -> Entity {
    let first = step < 0;
    let single = button(
        commands,
        skins,
        ActionControl::Scroll(bar, step),
        SCROLL_SIZE,
        if first { "<" } else { ">" },
    );
    let jump = button(
        commands,
        skins,
        ActionControl::Jump(bar, step),
        SCROLL_SIZE,
        if first { "«" } else { "»" },
    );
    let caption = if first { "First" } else { "Last" };
    commands
        .entity(jump)
        .try_insert(Name::new(format!("{caption} action button {}", bar + 1)));
    // The arrows after the slots stand at the far end; the free room is before them.
    let margin = if first {
        UiRect::default()
    } else {
        UiRect {
            left: Val::Auto,
            top: Val::Auto,
            ..UiRect::default()
        }
    };
    commands
        .spawn((
            ArrowGroup(bar),
            sheet::styled(
                "action_bar.arrows",
                Node {
                    margin,
                    ..default()
                },
            ),
        ))
        .add_children(&[single, jump])
        .id()
}

pub fn button(
    commands: &mut Commands,
    skins: &Skins,
    control: ActionControl,
    width: f32,
    caption: &str,
) -> Entity {
    let button = control_button(commands, skins, control, width);
    commands.entity(button).try_insert(arrows::Arrow);
    let label = commands
        .spawn((
            arrows::Glyph,
            source::button_caption(caption, skins.font.clone()),
        ))
        .id();
    commands.entity(button).add_child(label);
    button
}

fn control_button(
    commands: &mut Commands,
    skins: &Skins,
    control: ActionControl,
    width: f32,
) -> Entity {
    commands
        .spawn((
            source::button(skins.buttons.clone(), width),
            control,
            Generation(u64::MAX),
            Hint::default(),
            crate::bevy_shell::primary_button::KeyActivated,
        ))
        // Bevy's ButtonPlugin shares Pressed across all pointer buttons. Use Bevy's
        // per-button PointerClick for activation and keep Pressed for the skin only.
        .remove::<WidgetButton>()
        .observe(primary_press)
        .observe(primary_click)
        .observe(primary_release)
        .observe(primary_drag_end)
        .observe(cancel_press)
        .observe(activate)
        .id()
}

fn primary_press(
    mut event: On<PointerPress>,
    disabled: Query<(), With<InteractionDisabled>>,
    mut commands: Commands,
) {
    event.propagate(false);
    if event.button == PointerButton::Primary && !disabled.contains(event.entity) {
        commands.entity(event.entity).try_insert(Pressed);
    }
}

fn primary_click(
    mut event: On<PointerClick>,
    disabled: Query<(), With<InteractionDisabled>>,
    mut commands: Commands,
) {
    event.propagate(false);
    if event.button == PointerButton::Primary && !disabled.contains(event.entity) {
        commands.trigger(Activate {
            entity: event.entity,
        });
    }
}

/// A pointer press focuses the button. Without this, the next Space or Enter meant for
/// something else would activate it again (a second cast, potion or rune).
fn drop_pointer_focus(button: Entity, focus: Option<ResMut<bevy::input_focus::InputFocus>>) {
    if let Some(mut focus) = focus
        && focus.get() == Some(button)
    {
        focus.clear();
    }
}

fn primary_release(
    mut event: On<PointerRelease>,
    focus: Option<ResMut<bevy::input_focus::InputFocus>>,
    mut commands: Commands,
) {
    event.propagate(false);
    drop_pointer_focus(event.entity, focus);
    if event.button == PointerButton::Primary {
        commands.entity(event.entity).remove::<Pressed>();
    }
}

fn primary_drag_end(
    mut event: On<PointerDragEnd>,
    focus: Option<ResMut<bevy::input_focus::InputFocus>>,
    mut commands: Commands,
) {
    event.propagate(false);
    drop_pointer_focus(event.entity, focus);
    if event.button == PointerButton::Primary {
        commands.entity(event.entity).remove::<Pressed>();
    }
}

fn cancel_press(mut event: On<PointerCancel>, mut commands: Commands) {
    event.propagate(false);
    commands.entity(event.entity).remove::<Pressed>();
}

fn activate(
    event: On<Activate>,
    guard: ModalGuard,
    controls: Query<(&ActionControl, &Generation)>,
    capacities: Res<BarCapacities>,
    owner: NonSend<HostOwner>,
    editor: Res<editor::EditorState>,
    menu: Res<SlotMenu>,
) {
    // The menu claim is immediate, even before its deferred modal layer exists in the world.
    if menu.0.is_some() || !guard.allows(event.entity) {
        return;
    }
    let Ok((control, generation)) = controls.get(event.entity) else {
        return;
    };
    if owner.modal_active() || editor.active() || generation.0 != owner.generation() {
        return;
    }
    let Some(play) = &owner.play else {
        return;
    };
    let layout = play.link.bar_layout();
    match *control {
        ActionControl::Slot(slot) => {
            let Some(row) = layout.rows.get(slot / ROW_SLOTS) else {
                return;
            };
            if !row.enabled || slot % ROW_SLOTS >= usize::from(row.count) {
                return;
            }
            if play.view.gameplay_input_blocked(&play.link) {
                return;
            }
            if let Ok(slot) = u32::try_from(slot + 1)
                && let Some(slot) = std::num::NonZeroU32::new(slot)
            {
                play.link.cast_spell_slot(slot);
            }
        }
        ActionControl::Lock(dock) => docks::toggle_lock(&play.link, dock),
        ActionControl::Jump(bar, _) | ActionControl::Scroll(bar, _) => {
            let row = &layout.rows[bar];
            if !row.enabled || !owner.settings.preferences.action_bar.visible {
                return;
            }
            let side = row.dock != crate::play::BarDock::Bottom;
            if let Some(delta) = arrows::delta(
                *control,
                side,
                row.visible_slots(capacities.0[bar]),
                row.count,
                row.offset,
            ) {
                play.link.bar_gesture(BarGesture::Scroll { bar, by: delta });
            }
        }
    }
}

/// Flips a bar's visibility (`hide`) or lock (`lock`) through the existing layout owner.
fn configure(link: &crate::play::PlayLink, bar: usize, hide: bool, lock: bool) {
    let layout = link.bar_layout();
    let Some(row) = layout.rows.get(bar) else {
        return;
    };
    for (index, other) in layout.rows.iter().enumerate() {
        if index == bar || lock && other.dock == row.dock {
            link.bar_gesture(BarGesture::Configure {
                bar: index,
                dock: other.dock,
                enabled: other.enabled && !(index == bar && hide),
                locked: row.locked != lock,
            });
        }
    }
}
