use super::*;
use bevy::ui_widgets::Activate;

#[derive(Component)]
pub(super) struct AreaRow(u64);
#[derive(Component)]
pub(super) struct AreaText;

pub(super) fn setup(commands: &mut Commands, skins: &Skins, generation: u64) -> Entity {
    let button = commands
        .spawn(source::button(skins.buttons.clone(), 110.))
        .with_child(source::button_caption(
            tr!("Current area"),
            skins.font.clone(),
        ))
        .observe(request)
        .id();
    let text = commands
        .spawn((
            AreaText,
            source::text("", source::font(skins.font.clone(), true)),
        ))
        .id();
    commands
        .spawn((
            Name::new("Minimap current area"),
            AreaRow(generation),
            Node {
                display: Display::None,
                flex_direction: FlexDirection::Column,
                flex_shrink: 0.,
                ..default()
            },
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

pub(super) fn project(
    owner: NonSend<HostOwner>,
    mut rows: Query<(&mut Node, &AreaRow)>,
    mut texts: Query<&mut Text, With<AreaText>>,
) {
    let Some(play) = &owner.play else { return };
    let (selected, status) = play.link.subarea_status();
    for (mut node, row) in &mut rows {
        node.display = if selected && row.0 == owner.generation() {
            Display::Flex
        } else {
            Display::None
        };
    }
    for mut text in &mut texts {
        if text.0 != status {
            text.0.clone_from(&status);
        }
    }
}
