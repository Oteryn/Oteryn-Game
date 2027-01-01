//! Rename the session-local dock through the existing Party List preferences.
use super::*;
use crate::bevy_shell::ui::sheet;
use bevy::{input_focus::tab_navigation::TabIndex, text::EditableText, ui_widgets::TextInput};
use oteryn_client_ui::party::ListAction;

#[derive(Clone, Copy)]
pub(super) struct Widgets {
    pub(super) row: Entity,
    pub(super) field: Entity,
    button: Entity,
}

pub(super) fn title(panel: &PartyPanel) -> &str {
    if panel.list_title.is_empty() {
        tr!("Party")
    } else {
        &panel.list_title
    }
}

pub(super) fn build(commands: &mut Commands, skin: &Skins, title: &str) -> Widgets {
    let row = commands
        .spawn(sheet::styled(
            "party.rename_row",
            Node {
                width: percent(100.),
                flex_shrink: 0.,
                align_items: AlignItems::Center,
                ..default()
            },
        ))
        .id();
    let mut text = EditableText::new(title);
    text.max_characters = Some(64);
    let field = commands
        .spawn((
            TextInput,
            text,
            source::font(skin.font.clone(), false),
            TextColor(source::TEXT_COLOR),
            TextLayout::no_wrap(),
            TabIndex(0),
            source::frame(skin.inset.clone(), [1.; 4]),
            sheet::styled(
                "party.list-title",
                Node {
                    flex_basis: px(0.),
                    flex_grow: 1.,
                    overflow: Overflow::clip_x(),
                    ..default()
                },
            ),
        ))
        .id();
    commands
        .entity(field)
        .entry::<bevy::a11y::AccessibilityNode>()
        .and_modify(|mut node| {
            node.set_label(tr!("Party List title"));
        });
    let button = commands
        .spawn((
            source::button(skin.buttons.clone(), 60.),
            Name::new("party.rename"),
        ))
        .observe(request)
        .id();
    let caption = commands
        .spawn(source::button_caption(tr!("Rename"), skin.font.clone()))
        .id();
    commands.entity(button).add_child(caption);
    commands.entity(row).add_children(&[field, button]);
    Widgets { row, field, button }
}

fn request(
    event: On<Activate>,
    owner: NonSend<HostOwner>,
    mut state: ResMut<State>,
    guard: ModalGuard,
    mut editors: Query<&mut EditableText>,
) {
    if state
        .rename
        .is_some_and(|rename| rename.button == event.entity)
    {
        state.rename_pending = true;
        submit(&owner, &mut state, &guard, &mut editors);
    }
}

pub(super) fn finish(
    owner: NonSend<HostOwner>,
    mut state: ResMut<State>,
    guard: ModalGuard,
    mut editors: Query<&mut EditableText>,
) {
    submit(&owner, &mut state, &guard, &mut editors);
}

fn submit(
    owner: &HostOwner,
    state: &mut State,
    guard: &ModalGuard,
    editors: &mut Query<&mut EditableText>,
) {
    if !std::mem::take(&mut state.rename_pending) {
        return;
    }
    let Some(rename) = state.rename else { return };
    if state.generation != owner.generation() || !available(owner) || !guard.allows(rename.button) {
        return;
    }
    let Some(play) = owner.play.as_ref().filter(|play| play.link.party_is_open()) else {
        return;
    };
    let Ok(mut editor) = editors.get_mut(rename.field) else {
        return;
    };
    if editor.pending_paste.is_some()
        || editor
            .pending_edits
            .iter()
            .any(bevy::text::TextEdit::is_destructive)
    {
        state.rename_pending = true;
        return;
    }
    play.link
        .party_list_action(ListAction::Rename(editor.value().to_string()));
    editor
        .editor_mut()
        .set_text(title(&play.link.party_panel()));
}
