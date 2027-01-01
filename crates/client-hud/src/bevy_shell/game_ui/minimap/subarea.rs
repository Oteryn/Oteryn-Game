use super::*;
use crate::bevy_shell::ui::sheet;
use bevy::ui_widgets::Activate;

const AREA_H: f32 = 15.;

#[derive(Component)]
pub struct AreaRow(pub u64);
#[derive(Component)]
pub struct AreaText;

pub fn setup(commands: &mut Commands, skins: &Skins, generation: u64) -> Entity {
    let button = commands
        .spawn(source::button(skins.buttons.clone(), 78.))
        .with_child(source::button_caption(
            tr!("Current area"),
            skins.font.clone(),
        ))
        .try_insert(super::UnderMouse)
        .observe(request)
        .id();
    commands
        .entity(button)
        .entry::<Node>()
        .and_modify(|mut node| {
            node.height = px(AREA_H);
            node.flex_shrink = 0.;
        });
    let text = commands
        .spawn((
            AreaText,
            source::text("", source::font(skins.font.clone(), true)),
        ))
        .id();
    commands
        .spawn((
            AreaRow(generation),
            sheet::styled(
                "Minimap current area",
                Node {
                    display: Display::None,
                    // Overlay only the action. Its reply still flows below the viewport.
                    margin: UiRect::top(px(-AREA_H)),
                    padding: UiRect::left(px(otui::MAP_LEFT - 2.)),
                    flex_direction: FlexDirection::Column,
                    flex_shrink: 0.,
                    ..default()
                },
            ),
        ))
        .add_children(&[button, text])
        .id()
}

fn request(
    event: On<Activate>,
    owner: NonSend<HostOwner>,
    guard: super::super::modal::ModalGuard,
    parents: Query<&ChildOf>,
    rows: Query<&AreaRow>,
) {
    if !owner.modal_active()
        && guard.allows(event.entity)
        && let Ok(parent) = parents.get(event.entity)
        && let Ok(row) = rows.get(parent.parent())
        && row.0 == owner.generation()
        && let Some(play) = &owner.play
        && !play.view.gameplay_input_blocked(&play.link)
    {
        play.link.request_subarea();
    }
}

/// Subarea captions, disjoint from their rows.
pub type AreaTexts<'w, 's> =
    Query<'w, 's, (&'static mut Text, &'static mut Node), (With<AreaText>, Without<AreaRow>)>;

pub fn project(
    owner: NonSend<HostOwner>,
    mut rows: Query<(&mut Node, &AreaRow)>,
    mut texts: AreaTexts,
) {
    let Some(play) = &owner.play else { return };
    let (selected, status) = play.link.subarea_status();
    for (mut node, row) in &mut rows {
        let display = if selected && row.0 == owner.generation() {
            Display::Flex
        } else {
            Display::None
        };
        if node.display != display {
            node.display = display;
        }
    }
    for (mut text, mut node) in &mut texts {
        let display = if status.is_empty() {
            Display::None
        } else {
            Display::Flex
        };
        if node.display != display {
            node.display = display;
        }
        if text.0 != status {
            text.0.clone_from(&status);
        }
    }
}
