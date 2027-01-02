//! The menu of a right click on the minimap and the description of the mark under the pointer:
//! OTClient `gamelib/ui/uiminimap.lua`, `onMouseRelease`, `onFlagMouseRelease` and `addFlag`.
use super::markers::{Editor, MarkerKey, has_mark, remove};
use super::*;
use crate::bevy_shell::{
    game_ui::hud_panes::context_menu,
    gameplay_dialogs::popup::{Item, context_caption},
};
use bevy::ui_widgets::Activate;

/// An entry and the place its menu belongs to.
#[derive(Component, Clone, Copy)]
struct Choice {
    key: MarkerKey,
    /// Otherwise the entry opens the window of a new mark or of the mark that is here.
    delete: bool,
}

/// A right click opens the menu; a map or session that changed meanwhile refuses its choice.
pub fn open(
    event: On<PointerClick>,
    nodes: Query<(&MiniImage, &RelativeCursorPosition)>,
    owner: NonSend<HostOwner>,
    guard: super::super::modal::ModalGuard,
    skins: Res<Skins>,
    scale: Option<Res<UiScale>>,
    mut commands: Commands,
) {
    if button_role(&owner, event.button) != bevy::picking::pointer::PointerButton::Secondary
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
    let Some(at) = play.view.minimap_position(pixel.x, pixel.y) else {
        return;
    };
    let key = (
        owner.generation(),
        at,
        play.view.minimap_binding_generation(),
    );
    let entry = |label: &'static str, delete| (Item::entry(label), Some(Choice { key, delete }));
    let rows = if has_mark(&play.view, at) {
        vec![
            entry(context_caption("Delete mark", "Usuń znacznik"), true),
            entry(context_caption("Edit mark", "Zmień znacznik"), false),
        ]
    } else {
        vec![entry(
            context_caption("Create mark", "Utwórz znacznik"),
            false,
        )]
    };
    context_menu::open_with(
        &mut commands,
        &skins,
        (event.pointer.location().position, scale.as_deref()),
        rows,
        choose,
    );
}

fn choose(
    event: On<Activate>,
    choices: Query<&Choice>,
    guard: super::super::modal::ModalGuard,
    mut editor: ResMut<Editor>,
    mut owner: NonSendMut<HostOwner>,
) {
    if !guard.allows(event.entity) {
        return;
    }
    let Ok(choice) = choices.get(event.entity) else {
        return;
    };
    if choice.delete {
        remove(&mut owner, choice.key);
    } else {
        editor.open(choice.key);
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
