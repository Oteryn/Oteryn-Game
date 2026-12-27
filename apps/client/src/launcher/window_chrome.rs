use super::*;
use bevy::{
    ecs::system::NonSendMarker,
    input_focus::{InputFocus, InputFocusVisible},
};

#[derive(Component)]
pub(super) struct ChromeButton {
    pub(super) action: Action,
    highlight: f32,
    depression: f32,
}

impl ChromeButton {
    pub(super) fn new(action: Action) -> Self {
        Self {
            action,
            highlight: 0.,
            depression: 0.,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Action {
    Minimize,
    Maximize,
    Close,
    Settings,
    Help,
}

pub(super) const NEUTRAL: Color = Color::srgb_u8(198, 202, 187);
const ACCENT: Color = Color::srgb_u8(250, 221, 163);

#[derive(Component)]
struct MaximizeGlyph;

#[derive(Component)]
struct Frame;

pub(super) fn install(app: &mut App) {
    app.add_systems(Update, (sync_window, animate));
}

pub(super) fn spawn(
    commands: &mut Commands,
    root: Entity,
    mast: Entity,
    images: &mut Assets<Image>,
) -> Result<()> {
    let controls = commands
        .spawn((
            Node {
                height: px(32.),
                flex_shrink: 0.,
                margin: UiRect::left(px(10.)),
                border: UiRect::left(px(1.)),
                padding: UiRect::left(px(9.)),
                column_gap: px(1.),
                align_items: AlignItems::Center,
                ..default()
            },
            BorderColor::all(Color::srgba_u8(154, 139, 105, 61)),
            ChildOf(mast),
        ))
        .id();
    let glyphs = png(images, include_bytes!("art/window-controls.png"))?;
    for (index, (action, name, cell)) in [
        (Action::Minimize, "Minimalizuj", 0.),
        (Action::Maximize, "Maksymalizuj lub przywróć", 1.),
        (Action::Close, "Zamknij", 3.),
    ]
    .into_iter()
    .enumerate()
    {
        let control = commands
            .spawn((
                bevy::ui_widgets::Button,
                ChromeButton::new(action),
                Hovered::default(),
                Name::new(name),
                TabIndex(5 + index as i32),
                Node {
                    width: px(30.),
                    height: px(30.),
                    align_items: AlignItems::Center,
                    justify_content: JustifyContent::Center,
                    border_radius: BorderRadius::all(px(5.)),
                    ..default()
                },
                BackgroundColor(Color::NONE),
                ChildOf(controls),
            ))
            .observe(activate)
            .id();
        let mut glyph = glyphs.clone();
        glyph.color = NEUTRAL;
        glyph.rect = Some(glyph_cell(cell));
        let icon = commands
            .spawn((
                glyph,
                Node {
                    width: px(16.),
                    height: px(16.),
                    ..default()
                },
                Pickable::IGNORE,
                ChildOf(control),
            ))
            .id();
        if action == Action::Maximize {
            commands.entity(icon).insert(MaximizeGlyph);
        }
    }

    commands.spawn((
        Frame,
        Node {
            border: UiRect::all(px(1.)),
            ..layer()
        },
        BorderColor::all(Color::srgb_u8(128, 113, 77)),
        Pickable::IGNORE,
        ZIndex(6),
        ChildOf(root),
    ));
    let grip = commands
        .spawn((
            Node {
                position_type: PositionType::Absolute,
                right: px(0.),
                bottom: px(0.),
                width: px(12.),
                height: px(12.),
                ..default()
            },
            ZIndex(5),
            ChildOf(root),
        ))
        .observe(
            |e: On<PointerPress>, mut win: Single<&mut Window, With<PrimaryWindow>>| {
                if e.button == PointerButton::Primary {
                    win.start_drag_resize(bevy::math::CompassOctant::SouthEast);
                }
            },
        )
        .id();
    for (offset, length) in [(2., 6.), (4., 4.)] {
        commands.spawn((
            Node {
                position_type: PositionType::Absolute,
                right: px(offset),
                bottom: px(offset),
                width: px(length),
                height: px(1.),
                ..default()
            },
            UiTransform::from_rotation(Rot2::degrees(-45.)),
            BackgroundColor(Color::srgba_u8(176, 154, 105, 128)),
            Pickable::IGNORE,
            ChildOf(grip),
        ));
    }
    Ok(())
}

fn glyph_cell(cell: f32) -> Rect {
    Rect::new(48. * cell, 0., 48. * (cell + 1.), 48.)
}

fn maximized(entity: Entity) -> bool {
    bevy::winit::WINIT_WINDOWS.with(|windows| {
        windows
            .borrow()
            .get_window(entity)
            .is_some_and(|window| window.is_maximized())
    })
}

fn activate(
    event: On<Activate>,
    actions: Query<&ChromeButton>,
    window: Single<(Entity, &mut Window), With<PrimaryWindow>>,
    mut exit: MessageWriter<bevy::window::WindowCloseRequested>,
    _: NonSendMarker,
) {
    let (entity, mut window) = window.into_inner();
    match actions.get(event.entity).map(|button| button.action) {
        Ok(Action::Minimize) => window.set_minimized(true),
        Ok(Action::Maximize) => window.set_maximized(!maximized(entity)),
        Ok(Action::Close) => {
            exit.write(bevy::window::WindowCloseRequested { window: entity });
        }
        _ => {}
    }
}

fn sync_window(
    window: Single<(Entity, &Window), With<PrimaryWindow>>,
    mut glyph: Single<&mut ImageNode, With<MaximizeGlyph>>,
    mut frame: Single<&mut BorderColor, With<Frame>>,
    _: NonSendMarker,
) {
    let (entity, window) = *window;
    let maxi = maximized(entity);
    let rect = Some(glyph_cell(if maxi { 2. } else { 1. }));
    if glyph.rect != rect {
        glyph.rect = rect;
    }
    let colour = if maxi {
        Color::NONE
    } else if window.focused {
        Color::srgb_u8(128, 113, 77)
    } else {
        Color::srgb_u8(75, 74, 59)
    };
    let next = BorderColor::all(colour);
    if **frame != next {
        **frame = next;
    }
}

/// Window chrome buttons with their interaction state.
type ChromeButtons<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static Hovered,
        Has<Pressed>,
        &'static mut ChromeButton,
        &'static mut BackgroundColor,
        &'static Children,
    ),
>;

fn animate(
    time: Res<Time<Real>>,
    focus: Res<InputFocus>,
    focus_visible: Res<InputFocusVisible>,
    help: Option<Single<&Node, With<HelpPanel>>>,
    mut buttons: ChromeButtons,
    mut icons: Query<(&mut ImageNode, &mut UiTransform)>,
    mut captions: Query<&mut TextColor>,
) {
    let delta = time.delta_secs();
    for (entity, hovered, pressed, mut control, mut background, children) in &mut buttons {
        let focus = focus_visible.0 && focus.get() == Some(entity);
        let selected = control.action == Action::Help
            && help
                .as_ref()
                .is_some_and(|panel| panel.display != Display::None);
        let highlighted = hovered.0 || focus || selected;
        let highlight = approach(control.highlight, highlighted, delta / 0.14);
        let depression = approach(control.depression, pressed, delta / 0.085);
        if highlight == control.highlight && depression == control.depression {
            continue;
        }
        control.highlight = highlight;
        control.depression = depression;
        let neutral_mix = highlight * (2. - highlight);
        let alpha = neutral_mix * (0.18 + depression * 0.20);
        let (rgb, ink) = if control.action == Action::Close {
            ([190, 75, 64], Color::srgb_u8(255, 227, 216))
        } else {
            ([174, 143, 88], ACCENT)
        };
        background.0 = Color::srgba_u8(rgb[0], rgb[1], rgb[2], (255. * alpha).round() as u8);
        let glyph_color = NEUTRAL.mix(&ink, neutral_mix);
        for child in children.iter() {
            if let Ok((mut icon, mut transform)) = icons.get_mut(child) {
                icon.color = glyph_color;
                transform.scale = Vec2::splat(1. + 0.045 * neutral_mix - 0.12 * depression);
            }
            if let Ok(mut caption) = captions.get_mut(child) {
                caption.0 = glyph_color;
            }
        }
    }
}

fn approach(current: f32, on: bool, step: f32) -> f32 {
    if on {
        (current + step).min(1.)
    } else {
        (current - step).max(0.)
    }
}

#[derive(Component)]
pub(super) struct HelpPanel;
