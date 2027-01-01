//! Minimap import and export on the Help page: the path field and the two transfer actions
//! that the settings owner applies to the active world's minimap at once.
use super::*;
use crate::bevy_shell::ui::sheet;
use bevy::{
    text::EditableText,
    ui_widgets::{Activate, TextInput},
};

#[derive(Component)]
pub struct TransferPath;
#[derive(Component, Clone, Copy)]
pub struct Transfer {
    pub import: bool,
}

pub fn build(commands: &mut Commands, parent: Entity, skins: &Skins) {
    let label = commands
        .spawn(source::text(
            widgets::localized(
                "Minimap file: import replaces this world's map; export writes a new file.",
            ),
            source::font(skins.font.clone(), false),
        ))
        .id();
    let mut text = EditableText::new("");
    text.max_characters = Some(240);
    let field = commands
        .spawn((
            TransferPath,
            TextInput,
            text,
            source::font(skins.font.clone(), false),
            TextColor(source::TEXT_COLOR),
            bevy::text::TextCursorStyle::default(),
            bevy::input_focus::tab_navigation::TabIndex(0),
            Name::new("minimap.transfer-path"),
            sheet::styled_as(
                "options.field",
                Node {
                    width: percent(100.),
                    ..default()
                },
            ),
            BackgroundColor(Color::srgb(0.1, 0.1, 0.1)),
        ))
        .id();
    commands.entity(parent).add_children(&[label, field]);
    for (import, caption) in [(true, "Import and replace"), (false, "Export new file")] {
        let button = commands
            .spawn((
                source::button(skins.buttons.clone(), 140.),
                Transfer { import },
            ))
            .observe(transfer)
            .id();
        let text = commands
            .spawn(source::button_caption(
                widgets::localized(caption),
                skins.font.clone(),
            ))
            .id();
        commands.entity(button).add_child(text);
        commands.entity(parent).add_child(button);
    }
}

pub fn transfer(
    event: On<Activate>,
    buttons: Query<&Transfer>,
    fields: Query<&EditableText, With<TransferPath>>,
    mut owner: NonSendMut<HostOwner>,
    state: Res<OptionsState>,
    guard: ModalGuard,
) {
    let Ok(action) = buttons.get(event.entity) else {
        return;
    };
    if !guard.allows(event.entity)
        || state.page != Page::Help
        || state.generation != Some(owner.generation())
        || top_server_dialog(&owner)
    {
        return;
    }
    let Ok(field) = fields.single() else {
        return;
    };
    let path = std::path::PathBuf::from(field.value().to_string().trim());
    let owner = &mut *owner;
    let Some(play) = &mut owner.play else {
        owner.settings.feedback = tr!("Join a world before exporting its minimap").into();
        return;
    };
    owner.settings.request_minimap_transfer(action.import, path);
    owner.settings.feedback = match owner.settings.apply_minimap_transfer(&mut play.view) {
        Ok(true) => tr!("Minimap transfer saved").into(),
        Ok(false) if !action.import => "Exporting minimap…".into(),
        Ok(false) => "Importing minimap…".into(),
        Err(error) => lfmt!("Minimap transfer failed: {error}", error = error),
    };
}
