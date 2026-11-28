use super::{Kind, Skins, button, source};
use bevy::prelude::*;
use oteryn_client_ui::appearance::FamiliarPanel;

pub(super) fn build(
    commands: &mut Commands,
    skin: &Skins,
    root: Entity,
    generation: u64,
    panel: &FamiliarPanel,
) {
    if !panel.available() {
        return;
    }
    let caption = |commands: &mut Commands, text: &str| {
        let entity = commands
            .spawn(source::button_caption(text, skin.font.clone()))
            .id();
        commands.entity(root).add_child(entity);
    };
    caption(commands, "Familiars");
    if let Some(catalogue) = panel.catalogue() {
        let current = catalogue
            .selected
            .as_ref()
            .map_or("None", |choice| choice.key.as_str());
        caption(commands, &format!("Current familiar: {current}"));
        if catalogue.choices.is_empty() {
            caption(commands, "No familiar appearances available");
        }
        if !panel.pending() {
            for choice in &catalogue.choices {
                button(
                    commands,
                    skin,
                    root,
                    generation,
                    Kind::Familiar(choice.key.clone()),
                    &choice.key,
                );
            }
        }
    }
    if let Some(key) = panel.draft()
        && panel.can_apply()
    {
        caption(commands, &format!("Selected familiar: {key}"));
        button(
            commands,
            skin,
            root,
            generation,
            Kind::FamiliarApply,
            "Apply familiar",
        );
    }
    if panel.pending() {
        caption(commands, "Waiting for the server");
    } else {
        button(
            commands,
            skin,
            root,
            generation,
            Kind::FamiliarQuery,
            "Refresh familiars",
        );
        if !panel.feedback().is_empty() {
            caption(commands, panel.feedback());
        }
    }
}
