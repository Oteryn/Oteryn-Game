//! Named point builds use the retained local store; importing never applies to the server.
use super::*;
use bevy::{input_focus::tab_navigation::TabIndex, text::EditableText, ui_widgets::TextInput};
use oteryn_client_ui_bevy as source;

#[derive(Component)]
pub(super) struct Field(pub usize);
#[derive(Component)]
pub(super) struct Action {
    pub key: Key,
    pub index: usize,
}
pub(super) fn render(
    commands: &mut Commands,
    skins: &Skins,
    parent: Entity,
    key: Key,
    panel: &WheelPanel,
    fields: &[String; 2],
    ready: bool,
) {
    for (index, caption) in [
        oteryn_client_ui::tr!("Preset name"),
        oteryn_client_ui::tr!("Build code or URL (select and copy / paste)"),
    ]
    .into_iter()
    .enumerate()
    {
        widgets::label(commands, skins, parent, caption);
        text_field(commands, skins, parent, Field(index), &fields[index]);
    }
    let selected = panel.preset_book.0.contains_key(&panel.preset_fields[0]);
    for (index, caption) in [
        (0, oteryn_client_ui::tr!("Save named build")),
        (6, oteryn_client_ui::tr!("Rename selected")),
        (2, oteryn_client_ui::tr!("Delete selected")),
        (3, oteryn_client_ui::tr!("Export code")),
        (4, oteryn_client_ui::tr!("Export URL")),
        (7, oteryn_client_ui::tr!("Export Tibia code")),
        (5, oteryn_client_ui::tr!("Import code / URL")),
    ] {
        let entity = widgets::action_button(
            commands,
            skins,
            parent,
            caption,
            ready && (!matches!(index, 2 | 6) || selected),
        );
        commands
            .entity(entity)
            .try_insert(Action { key, index })
            .observe(activate);
    }
    widgets::label(
        commands,
        skins,
        parent,
        oteryn_client_ui::tr!(
            "Save named build replaces the same name. Loaded points are a proposal; Save applies them. Codes contain points only."
        ),
    );
}
/// Whether typed text is still queued. A field that loses the focus queues an IME clear; that
/// is no typed text, so it must not refuse the button that took the focus.
pub(in crate::bevy_shell::game_ui) fn editing(text: &EditableText) -> bool {
    text.pending_paste.is_some()
        || text
            .pending_edits
            .iter()
            .any(|edit| edit.is_destructive() && *edit != bevy::text::TextEdit::clear_ime_compose())
}
pub(super) fn text_field(
    commands: &mut Commands,
    skins: &Skins,
    parent: Entity,
    field: impl Component,
    value: &str,
) {
    let entity = commands
        .spawn((
            field,
            TextInput,
            EditableText::new(value),
            source::font(skins.font.clone(), false),
            TextColor(source::TEXT_COLOR),
            bevy::text::TextCursorStyle::default(),
            TabIndex(0),
            Node {
                width: percent(100.),
                min_height: px(26.),
                ..default()
            },
            BackgroundColor(Color::srgb(0.1, 0.1, 0.1)),
        ))
        .id();
    commands.entity(parent).add_child(entity);
}
fn activate(
    event: On<Activate>,
    actions: Query<&Action>,
    fields: Query<(&Field, &EditableText)>,
    guard: ModalGuard,
    owner: NonSend<HostOwner>,
    state: Res<State>,
) {
    let Ok(action) = actions.get(event.entity) else {
        return;
    };
    let Some((key, expected)) = &state.snapshot else {
        return;
    };
    if !guard.allows(event.entity)
        || action.key != *key
        || key.generation != owner.generation()
        || owner.modal_active()
    {
        return;
    }
    let Some(play) = &owner.play else {
        return;
    };
    if play.view.gameplay_input_blocked(&play.link) {
        return;
    }
    if fields.iter().any(|(_, text)| editing(text)) {
        return;
    }
    let mut values = expected.preset_fields.clone();
    for (field, text) in &fields {
        values[field.0] = text.value().to_string();
    }
    if action.index == 2 {
        values[0] = expected.preset_fields[0].clone();
    }
    play.link.wheel_preset_bound(expected, action.index, values);
}
