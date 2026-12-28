//! Local catalogue search; selection and ownership stay in the appearance owner.
use super::*;
use bevy::{text::EditableText, ui_widgets::TextInput};
#[derive(Component)]
pub(super) struct Field;
pub(super) fn matches(key: &str, query: &str) -> bool {
    let query = query.trim().to_lowercase();
    key.to_lowercase().contains(&query) || appearance_name(key).to_lowercase().contains(&query)
}
pub(super) fn update(
    fields: Query<&EditableText, (With<Field>, Changed<EditableText>)>,
    mut state: ResMut<State>,
) {
    for text in &fields {
        let value = text.value().to_string();
        if state.search != value {
            state.search = value;
            state.dirty = true;
        }
    }
}
pub(super) fn build(commands: &mut Commands, skin: &Skins, root: Entity, value: &str) {
    let mut text = EditableText::new(value);
    text.max_characters = Some(128);
    let field = commands
        .spawn((
            Field,
            BackgroundColor(Color::srgb_u8(57, 57, 57)),
            BorderColor::all(Color::srgb_u8(26, 26, 26)),
            TextInput,
            text,
            Name::new("outfit.search"),
            source::font(skin.font.clone(), false),
            TextColor(source::TEXT_COLOR),
            bevy::text::TextCursorStyle::default(),
            bevy::input_focus::tab_navigation::TabIndex(0),
            Node {
                width: px(136.),
                min_width: px(0.),
                height: px(16.),
                align_self: AlignSelf::Center,
                border: px(1.).all(),
                padding: UiRect::horizontal(px(1.)),
                ..default()
            },
        ))
        .id();
    commands.entity(root).add_child(field);
}
