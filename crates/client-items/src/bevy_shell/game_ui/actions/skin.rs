use super::*;
use crate::bevy_shell::{game_ui::art::LocalIcons, ui::sheet};

#[derive(Component)]
struct Sheet(Entity);

fn key(action: ActionControl, side: bool) -> Option<&'static str> {
    use ActionControl::{Jump, Scroll};
    Some(match (action, side) {
        (Scroll(_, -1), false) => "bar-arrow-left",
        (Scroll(_, 1), false) => "bar-arrow-right",
        (Jump(_, -1), false) => "bar-double-arrow-left",
        (Jump(_, 1), false) => "bar-double-arrow-right",
        (Scroll(_, -1), true) => "bar-arrow-up",
        (Scroll(_, 1), true) => "bar-arrow-down",
        (Jump(_, -1), true) => "bar-double-arrow-up",
        (Jump(_, 1), true) => "bar-double-arrow-down",
        _ => return None,
    })
}

fn clip(disabled: bool, pressed: bool) -> Rect {
    let y = if disabled {
        34.
    } else if pressed {
        17.
    } else {
        0.
    };
    Rect::new(0., y, 17., y + 17.)
}

fn attach(
    mut commands: Commands,
    local: Option<Res<LocalIcons>>,
    glyphs: Query<(Entity, &ChildOf), With<arrows::Glyph>>,
) {
    let Some(local) = local else { return };
    // The local loader accepts the eight directional sheets as one group.
    if local.get("bar-arrow-left").is_none() {
        return;
    }
    for (glyph, parent) in &glyphs {
        commands.entity(glyph).try_insert(Visibility::Hidden);
        let image = commands
            .spawn((
                Sheet(glyph),
                Pickable::IGNORE,
                ImageNode {
                    color: Color::NONE,
                    ..default()
                },
                sheet::styled(
                    "action_bar.arrow.sheet",
                    Node {
                        position_type: PositionType::Absolute,
                        left: px(-1.),
                        right: px(-1.),
                        top: px(-1.),
                        bottom: px(-1.),
                        ..default()
                    },
                ),
            ))
            .id();
        commands.entity(parent.parent()).add_child(image);
    }
}

fn update(
    local: Option<Res<LocalIcons>>,
    buttons: Query<(&ActionControl, Has<InteractionDisabled>, Has<Pressed>)>,
    glyphs: Query<&UiTransform, With<arrows::Glyph>>,
    mut images: Query<(&ChildOf, &Sheet, &mut ImageNode)>,
) {
    let Some(local) = local else { return };
    for (parent, sheet, mut image) in &mut images {
        let Ok((control, disabled, pressed)) = buttons.get(parent.parent()) else {
            continue;
        };
        let Ok(glyph) = glyphs.get(sheet.0) else {
            continue;
        };
        let Some((handle, _)) =
            key(*control, glyph.rotation != Rot2::IDENTITY).and_then(|k| local.get(k))
        else {
            continue;
        };
        let crop = clip(disabled, pressed);
        if image.image != *handle {
            image.image = handle.clone();
        }
        if image.color != Color::WHITE {
            image.color = Color::WHITE;
        }
        if image.rect != Some(crop) {
            image.rect = Some(crop);
        }
    }
}

pub fn install(app: &mut App) {
    app.add_systems(PostStartup, attach)
        .add_systems(PostUpdate, update.before(bevy::ui::UiSystems::Prepare));
}

#[test]
fn scrolling_uses_local_sheet_for_each_orientation_and_state() {
    let mut app = App::new();
    app.insert_resource(LocalIcons::fixture(&["bar-arrow-left", "bar-arrow-up"]));
    install(&mut app);
    let glyph = app
        .world_mut()
        .spawn((arrows::Glyph, UiTransform::default()))
        .id();
    let button = app
        .world_mut()
        .spawn(ActionControl::Scroll(0, -1))
        .add_child(glyph)
        .id();
    let mut query = app.world_mut().query_filtered::<&ImageNode, With<Sheet>>();
    app.update();
    assert_eq!(
        query.single(app.world()).ok().and_then(|image| image.rect),
        Some(Rect::new(0., 0., 17., 17.))
    );
    app.world_mut()
        .entity_mut(glyph)
        .insert(UiTransform::from_rotation(Rot2::degrees(90.)));
    app.world_mut().entity_mut(button).insert(Pressed);
    app.update();
    assert_eq!(
        query.single(app.world()).ok().and_then(|image| image.rect),
        Some(Rect::new(0., 17., 17., 34.))
    );
    app.world_mut()
        .entity_mut(button)
        .insert(InteractionDisabled);
    app.update();
    assert_eq!(
        query.single(app.world()).ok().and_then(|image| image.rect),
        Some(Rect::new(0., 34., 17., 51.))
    );
    assert_eq!(
        key(ActionControl::Jump(0, 1), true),
        Some("bar-double-arrow-down")
    );
    assert_eq!(
        key(ActionControl::Jump(0, -1), false),
        Some("bar-double-arrow-left")
    );
}
