//! The two loot lists of `quickloot.lua`, each under its name and what it does.
use super::*;
use crate::bevy_shell::ui::sheet;
use crate::bevy_shell::{game_ui::parts::HoverText, gameplay_dialogs::popup::context_caption};

/// The items of a list by name and picture; a click takes one out.
pub(super) fn spawn(
    commands: &mut Commands,
    skins: &Skins,
    parent: Entity,
    key: Key,
    (mode, entries): (Mode, &std::collections::BTreeSet<u32>),
    names: &item_facts::Names,
) {
    let (name, title, meaning, hint) = match mode {
        Mode::Skip => (
            "skip",
            context_caption("Skipped loot", "Pomijany łup"),
            context_caption(
                "Everything is looted except the items on this list.",
                "Zbierane jest wszystko oprócz przedmiotów z tej listy.",
            ),
            context_caption("Remove from skipped loot", "Usuń z pomijanego łupu"),
        ),
        Mode::Accept => (
            "accept",
            context_caption("Accepted loot", "Zbierany łup"),
            context_caption(
                "Only the items on this list are looted.",
                "Zbierane są tylko przedmioty z tej listy.",
            ),
            context_caption("Remove from accepted loot", "Usuń ze zbieranego łupu"),
        ),
    };
    text(
        commands,
        skins,
        parent,
        format!("{title}: {}", entries.len()),
    );
    text(commands, skins, parent, meaning);
    for definition in entries {
        let row = filter_button(
            commands,
            skins,
            parent,
            key,
            FilterAction::Remove(mode, *definition),
            &item_facts::label(names, *definition),
            &format!("quick_loot.remove.{name}.{definition}"),
            names,
        );
        commands.entity(row).try_insert(HoverText(hint.to_owned()));
        commands
            .spawn((
                source::button_caption("×", skins.font.clone()),
                ChildOf(row),
            ))
            .try_insert(sheet::styled(
                "quick_loot.remove.mark",
                Node {
                    margin: UiRect::left(auto()),
                    flex_shrink: 0.,
                    ..default()
                },
            ));
    }
}
