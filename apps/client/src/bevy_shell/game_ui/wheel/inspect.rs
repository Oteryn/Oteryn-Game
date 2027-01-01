use super::*;
use bevy::text::EditableText;

#[derive(Component)]
pub(super) struct Field;

#[derive(Component)]
struct Submit(Key);

pub(super) fn render(
    commands: &mut Commands,
    skins: &Skins,
    parent: Entity,
    key: Key,
    value: &str,
    enabled: bool,
) {
    widgets::label(
        commands,
        skins,
        parent,
        oteryn_client_ui::tr!(
            "To see a shared wheel, inspect the player after they grant access and select Share wheel."
        ),
    );
    // Spatial actor references are opaque and cannot identify a Character for 6378.
    widgets::label(
        commands,
        skins,
        parent,
        oteryn_client_ui::tr!("Character ID (UUIDv7)"),
    );
    presets::text_field(commands, skins, parent, Field, value);
    let button = widgets::action_button(
        commands,
        skins,
        parent,
        oteryn_client_ui::tr!("Inspect Character Wheel"),
        enabled,
    );
    commands
        .entity(button)
        .try_insert(Submit(key))
        .observe(activate);
}

fn activate(
    event: On<Activate>,
    buttons: Query<&Submit>,
    fields: Query<&EditableText, With<Field>>,
    guard: ModalGuard,
    owner: NonSend<HostOwner>,
    state: Res<State>,
) {
    if !guard.allows(event.entity) {
        return;
    }
    let (Ok(button), Ok(text)) = (buttons.get(event.entity), fields.single()) else {
        return;
    };
    if !crate::bevy_shell::pending_text::editing(text) {
        perform(
            &owner,
            &state,
            &Control {
                key: button.0,
                kind: Kind::InspectCharacter(text.value().to_string()),
            },
            None,
        );
    }
}
