//! The menu of a right click on the minimap and the description of the mark under the pointer:
//! OTClient `gamelib/ui/uiminimap.lua`, `onMouseRelease`, `onFlagMouseRelease` and `addFlag`.
use super::markers::{Editor, MarkerKey, has_mark, remove};
use super::*;
use crate::bevy_shell::gameplay_dialogs::popup::{self, context_caption};
use bevy::ui_widgets::Activate;

/// The open menu and the place it belongs to.
#[derive(Resource, Default)]
pub(super) struct MarkMenu(Option<(Entity, MarkerKey)>);

#[cfg(test)]
impl MarkMenu {
    pub(super) fn is_open(&self) -> bool {
        self.0.is_some()
    }
}

#[derive(Component, Clone, Copy)]
enum Choice {
    /// Opens the window of a new mark or of the mark that is here.
    Edit,
    Delete,
}

// The menu owns its own widgets; the queries do not alias.
#[allow(clippy::too_many_arguments)]
pub(super) fn open(
    event: On<PointerClick>,
    nodes: Query<(&MiniImage, &RelativeCursorPosition)>,
    owner: NonSend<HostOwner>,
    guard: super::super::modal::ModalGuard,
    skins: Res<Skins>,
    scale: Option<Res<UiScale>>,
    mut menu: ResMut<MarkMenu>,
    mut commands: Commands,
) {
    if event.button != bevy::picking::pointer::PointerButton::Secondary
        || owner.modal_active()
        || !guard.allows(event.entity)
    {
        return;
    }
    let Ok((node, cursor)) = nodes.get(event.entity) else {
        return;
    };
    let (Some(point), Some(play)) = (image_position(cursor), &owner.play) else {
        return;
    };
    if node.0 != owner.generation() || play.view.gameplay_input_blocked(&play.link) {
        return;
    }
    let pixel = (point.as_dvec2() * SIZE.as_dvec2()).as_ivec2();
    let Some(at) = play.view.minimap_marker_edit_position(pixel.x, pixel.y) else {
        return;
    };
    let rows: Vec<(&'static str, Choice)> = if has_mark(&play.view, at) {
        vec![
            (context_caption("Edit mark", "Zmień znacznik"), Choice::Edit),
            (
                context_caption("Delete mark", "Usuń znacznik"),
                Choice::Delete,
            ),
        ]
    } else {
        vec![(
            context_caption("Create mark", "Utwórz znacznik"),
            Choice::Edit,
        )]
    };
    let items: Vec<_> = rows
        .iter()
        .map(|(label, _)| popup::Item::entry(*label))
        .collect();
    let look = popup::Look {
        font: skins.font.clone(),
        frame: skins.frame.clone(),
        checked: None,
        unchecked: None,
    };
    if let Some((old, _)) = menu.0.take() {
        commands.entity(old).despawn();
    }
    let (opened, layer) = super::super::hud_panes::context_menu::spawn(
        &mut commands,
        &look,
        event.pointer.location().position,
        scale.as_deref(),
        &items,
    );
    commands.entity(opened.scrim).observe(dismiss);
    for (entry, (_, choice)) in opened.entries.iter().zip(&rows) {
        commands.entity(*entry).try_insert(*choice).observe(choose);
    }
    let key = (
        owner.generation(),
        at,
        play.view.minimap_binding_generation(),
    );
    menu.0 = Some((layer, key));
}

fn dismiss(_: On<PointerClick>, mut menu: ResMut<MarkMenu>, mut commands: Commands) {
    if let Some((layer, _)) = menu.0.take() {
        commands.entity(layer).despawn();
    }
}

/// Escape, a new session or another map closes the menu.
pub(super) fn close(
    keys: Option<Res<ButtonInput<KeyCode>>>,
    owner: NonSend<HostOwner>,
    mut menu: ResMut<MarkMenu>,
    mut commands: Commands,
) {
    let Some((layer, (generation, _, binding))) = menu.0 else {
        return;
    };
    let escape = keys.is_some_and(|keys| keys.just_pressed(KeyCode::Escape));
    let current = generation == owner.generation()
        && owner
            .play
            .as_ref()
            .is_some_and(|play| play.view.minimap_binding_generation() == binding);
    if escape || !current {
        commands.entity(layer).despawn();
        menu.0 = None;
    }
}

fn choose(
    event: On<Activate>,
    choices: Query<&Choice>,
    guard: super::super::modal::ModalGuard,
    mut menu: ResMut<MarkMenu>,
    mut editor: ResMut<Editor>,
    mut owner: NonSendMut<HostOwner>,
    mut commands: Commands,
) {
    if !guard.allows(event.entity) {
        return;
    }
    let (Ok(choice), Some((layer, key))) = (choices.get(event.entity), menu.0.take()) else {
        return;
    };
    commands.entity(layer).despawn();
    match choice {
        Choice::Edit => editor.open(key),
        Choice::Delete => {
            remove(&mut owner, key);
        }
    }
}

/// A mark under the pointer tells its description.
pub(super) fn hints(
    owner: NonSend<HostOwner>,
    mut images: Query<(&Hovered, &RelativeCursorPosition, &mut Hint), With<MiniImage>>,
) {
    for (hovered, cursor, mut hint) in &mut images {
        let label = owner
            .play
            .as_ref()
            .filter(|_| hovered.get())
            .zip(image_position(cursor))
            .and_then(|(play, point)| {
                let pixel = (point.as_dvec2() * SIZE.as_dvec2()).as_ivec2();
                play.view.minimap_mark_label(pixel.x, pixel.y)
            });
        Hint::show(&mut hint, label.unwrap_or_default());
    }
}
