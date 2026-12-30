//! The menu of a line in the conversation: its words and the name of the one who said them.
use super::{
    history::{Blocks, Part, sections},
    *,
};
use crate::bevy_shell::{
    game_ui::{clipboard_writer::ClipboardWriter, hud_panes::context_menu},
    gameplay_dialogs::popup::{Item, context_caption},
};
use bevy::picking::events::PointerClick;

/// The text that an entry of the menu puts on the clipboard.
#[derive(Component)]
pub(in crate::bevy_shell::game_ui::npc_shop) struct Copied(pub String);

pub(super) fn open(
    event: On<PointerClick>,
    guard: ModalGuard,
    state: Res<State>,
    blocks: Blocks,
    parts: Query<&Part>,
    (skins, scale): (Res<Skins>, Option<Res<UiScale>>),
    mut commands: Commands,
) {
    if event.button != PointerButton::Secondary || !guard.allows(event.entity) {
        return;
    }
    let scale = scale.as_deref();
    let Some((text, speaker)) = sections(&event, scale, &blocks, true)
        .into_iter()
        .find_map(|section| parts.get(section).ok())
        .and_then(|part| state.conversation.history.line(*part))
    else {
        return;
    };
    let entry = |en, pl, text: &str| {
        (
            Item::entry(context_caption(en, pl)),
            Some(Copied(text.to_owned())),
        )
    };
    let mut rows = vec![entry("Copy Message", "Kopiuj wiadomość", text)];
    if let Some(name) = speaker {
        rows.push(entry("Copy Name", "Kopiuj nazwę", name));
    }
    let at = event.pointer.location().position;
    context_menu::open_with(&mut commands, &skins, (at, scale), rows, copy);
}

fn copy(event: On<Activate>, texts: Query<&Copied>, clipboard: Option<Res<ClipboardWriter>>) {
    if let (Ok(Copied(text)), Some(clipboard)) = (texts.get(event.entity), clipboard) {
        // Nothing waits for the answer of the clipboard.
        let _ = clipboard.write(text.clone());
    }
}
