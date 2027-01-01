//! The title bar of OTClient's `MiniWindow`: lock, minimise and close; the window keeps its place.
use super::*;
use crate::bevy_shell::{
    game_ui::{art, parts::HoverText},
    ui::{
        sheet,
        window_layout::{WindowId, resize::ResizeGrip},
    },
    window_drag::DraggableDialog,
};
use bevy::{picking::hover::Hovered, ui_widgets::Button};

/// The id of the saved place.
pub const ID: &str = "unjustified_points";
/// The height of a minimised window.
pub const MINIMISED: f32 = 21.;

/// How the character left the window.
#[derive(Resource, Default, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Shape {
    pub minimised: bool,
    /// A locked window cannot be dragged.
    pub locked: bool,
}
#[derive(Component, Clone, Copy, PartialEq, Eq)]
pub enum Tool {
    Lock,
    Minimise,
}
/// A part of the window below its title; a minimised window hides it.
#[derive(Component)]
pub struct Below;

/// The state of the window comes back at the character's next login.
pub(super) fn remember(
    owner: NonSend<HostOwner>,
    mut shape: ResMut<Shape>,
    mut last: Local<Option<(u64, Shape)>>,
) {
    if owner.play.is_none() {
        *last = None;
        return;
    }
    let generation = owner.generation();
    if last.is_none_or(|(old, _)| old != generation) {
        *shape = owner.recall(ID).unwrap_or_default();
    } else if *last != Some((generation, *shape)) {
        owner.remember(ID, &*shape);
    } else {
        return;
    }
    *last = Some((generation, *shape));
}

/// The caption at the left and the buttons of the title at the right.
pub(super) fn title(
    commands: &mut Commands,
    skins: &Skins,
    root: Entity,
    caption: Entity,
    generation: u64,
) {
    commands
        .entity(root)
        .try_insert((WindowId(ID), UiTransform::default()));
    commands.entity(caption).try_insert(sheet::styled(
        "unjustified.title",
        Node {
            position_type: PositionType::Absolute,
            justify_content: JustifyContent::FlexStart,
            align_items: AlignItems::Center,
            overflow: Overflow::clip_x(),
            ..default()
        },
    ));
    let tools = commands
        .spawn((
            sheet::styled(
                "unjustified.title.buttons",
                Node {
                    position_type: PositionType::Absolute,
                    align_items: AlignItems::Center,
                    ..default()
                },
            ),
            ChildOf(root),
        ))
        .id();
    for (tool, key, name) in [
        (Tool::Lock, "bar-unlocked", "unjustified.title.lock"),
        (
            Tool::Minimise,
            "widget-minimise",
            "unjustified.title.minimise",
        ),
    ] {
        let slot = art::styled(commands, &skins.font, key, art::fallback(key), name);
        commands
            .entity(slot)
            .try_insert((tool, Button, ChildOf(tools)))
            .observe(press);
        if tool == Tool::Lock {
            commands
                .entity(slot)
                .try_insert((Hovered::default(), HoverText(String::new())));
        }
    }
    let key = "widget-close";
    let text = art::fallback(key);
    let close = art::styled(commands, &skins.font, key, text, "unjustified.title.close");
    commands
        .entity(close)
        .try_insert((Control(generation), Button, ChildOf(tools)))
        .observe(activate);
}

fn press(
    event: On<Activate>,
    tools: Query<&Tool>,
    owner: NonSend<HostOwner>,
    guard: ModalGuard,
    mut shape: ResMut<Shape>,
) {
    if !guard.allows(event.entity) || owner.phase != Phase::Playing || owner.input_locked() {
        return;
    }
    match tools.get(event.entity) {
        Ok(Tool::Lock) => shape.locked = !shape.locked,
        Ok(Tool::Minimise) => shape.minimised = !shape.minimised,
        Err(_) => {}
    }
}

/// The parts of the window that follow its shape; the root is not one of the parts below it.
type Parts<'w, 's> = Query<'w, 's, &'static mut Node, (With<Below>, Without<WindowId>)>;

pub(super) fn shape(
    mut commands: Commands,
    shape: Res<Shape>,
    state: Res<State>,
    mut roots: Query<(&mut Node, Has<DraggableDialog>), With<WindowId>>,
    mut parts: Parts,
    mut tools: Query<(&Tool, &mut art::ArtSlot, Option<&mut HoverText>)>,
    grips: Query<(Entity, &ChildOf), With<ResizeGrip>>,
) {
    let Some(root) = state.root else {
        return;
    };
    let Ok((mut node, movable)) = roots.get_mut(root) else {
        return;
    };
    let (height, above, under) = if shape.minimised {
        (MINIMISED, MINIMISED, 0.)
    } else {
        (
            crate::bevy_shell::game_ui::otui::UNJUSTIFIEDPOINTS[1],
            22.,
            6.,
        )
    };
    if node.min_height != px(height) || node.padding.top != px(above) {
        node.min_height = px(height);
        node.padding.top = px(above);
        node.padding.bottom = px(under);
    }
    let display = if shape.minimised {
        Display::None
    } else {
        Display::Flex
    };
    for mut part in &mut parts {
        if part.display != display {
            part.display = display;
        }
    }
    if movable == shape.locked {
        if shape.locked {
            commands
                .entity(root)
                .try_remove::<DraggableDialog>()
                // `UIMiniWindow:lock` draws a red line round the window.
                .try_insert(Outline {
                    width: px(1.),
                    offset: px(-1.),
                    color: Color::srgb_u8(211, 60, 60),
                });
        } else {
            commands
                .entity(root)
                .try_remove::<Outline>()
                .try_insert(DraggableDialog);
        }
    }
    // The size follows the content, as in `unjustifiedpoints.otui`.
    for (grip, parent) in &grips {
        if parent.parent() == root {
            commands.entity(grip).try_despawn();
        }
    }
    for (tool, mut slot, hover) in &mut tools {
        let key = match tool {
            Tool::Lock if shape.locked => "bar-locked",
            Tool::Lock => "bar-unlocked",
            Tool::Minimise if shape.minimised => "widget-maximise",
            Tool::Minimise => "widget-minimise",
        };
        if slot.key != key {
            slot.show(key);
        }
        if let Some(mut hover) = hover {
            let says = if shape.locked {
                oteryn_client_ui::tr!("Unlock")
            } else {
                oteryn_client_ui::tr!("Lock")
            };
            if hover.0 != says {
                says.clone_into(&mut hover.0);
            }
        }
    }
}
