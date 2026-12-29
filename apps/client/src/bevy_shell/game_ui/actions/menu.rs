use super::editor::Page;
use super::*;
use crate::bevy_shell::game_ui::hud_panes::context_menu;
use crate::play::BarAction;

/// What a slot holds, which names its entries "Edit ..." and offers "Clear Action".
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct Filled {
    pub(super) action: Option<MenuChoice>,
    pub(super) hotkey: bool,
}
impl Filled {
    fn of(owner: &HostOwner, slot: usize) -> Self {
        let Some(play) = &owner.play else {
            return Self::default();
        };
        let prefs = &owner.settings.preferences;
        let chat = play.link.preference_chat_open();
        Self {
            action: play
                .link
                .slot_snapshot(slot)
                .and_then(|snapshot| match snapshot.action {
                    Some(BarAction::Spell { .. }) => Some(MenuChoice::AssignSpell),
                    Some(
                        BarAction::Use { .. }
                        | BarAction::Equip { .. }
                        | BarAction::ToggleContainer { .. },
                    ) => Some(MenuChoice::AssignObject),
                    Some(BarAction::Text { .. }) => Some(MenuChoice::SetText),
                    Some(BarAction::Passive { .. }) => Some(MenuChoice::AssignPassive),
                    Some(BarAction::Special { .. }) => Some(MenuChoice::AssignAction),
                    Some(BarAction::Multi { .. }) => Some(MenuChoice::AssignMulti),
                    None => snapshot.cast_index.map(|_| MenuChoice::AssignSpell),
                }),
            hotkey: editor::slot_binding(slot).is_some_and(|binding| {
                !editor::slot_chord(prefs, &binding, slot, chat)
                    .trim()
                    .is_empty()
            }),
        }
    }
}

/// The slot popup in OTClient's order (`ActionButtonLogic.lua`), then the bar's lock and
/// visibility, which moved here from the removed configuration row.
pub(super) fn menu_items(locked: bool, filled: Filled) -> Vec<(popup::Item, Option<MenuChoice>)> {
    let mut rows = Vec::new();
    for (choice, name) in [
        (MenuChoice::AssignSpell, "Spell"),
        (MenuChoice::AssignObject, "Object"),
        (MenuChoice::SetText, "Text"),
        (MenuChoice::AssignPassive, "Passive Ability"),
        (MenuChoice::AssignAction, "Action"),
        (MenuChoice::EditHotkey, "Hotkey"),
        (MenuChoice::AssignMulti, "Multi-Action"),
    ] {
        let edit =
            filled.action == Some(choice) || (choice == MenuChoice::EditHotkey && filled.hotkey);
        let verb = if edit { "Edit" } else { "Assign" };
        rows.push((popup::Item::entry(format!("{verb} {name}")), Some(choice)));
    }
    if filled.action.is_some() {
        rows.extend([
            (popup::Item::Separator, None),
            (popup::Item::entry("Clear Action"), Some(MenuChoice::Clear)),
        ]);
    }
    rows.extend([
        (popup::Item::Separator, None),
        (
            popup::Item::check("Lock Action Bar", locked),
            Some(MenuChoice::Lock),
        ),
        (
            popup::Item::entry("Hide Action Bar"),
            Some(MenuChoice::Hide),
        ),
        (popup::Item::Separator, None),
        (
            popup::Item::entry("Reset Zoom"),
            Some(MenuChoice::ResetZoom),
        ),
    ]);
    rows
}

// The menu owns its own widgets and the shared editor; the queries do not alias.
#[allow(clippy::too_many_arguments)]
pub(super) fn edit_click(
    event: On<PointerClick>,
    guard: ModalGuard,
    controls: Query<(&ActionControl, &Generation)>,
    owner: NonSend<HostOwner>,
    editor: Res<editor::EditorState>,
    skins: Res<Skins>,
    scale: Option<Res<UiScale>>,
    mut menu: ResMut<SlotMenu>,
    mut commands: Commands,
) {
    if event.button != bevy::picking::pointer::PointerButton::Secondary
        || !guard.allows(event.entity)
        || owner.modal_active()
        || editor.active()
    {
        return;
    }
    let Ok((ActionControl::Slot(slot), generation)) = controls.get(event.entity) else {
        return;
    };
    let Some(play) = &owner.play else {
        return;
    };
    if generation.0 != owner.generation() || play.view.gameplay_input_blocked(&play.link) {
        return;
    }
    let Some(row) = play.link.bar_layout().rows.get(*slot / ROW_SLOTS).cloned() else {
        return;
    };
    if !row.enabled {
        return;
    }
    // Assignments are refused on a locked bar.
    let rows = menu_items(row.locked, Filled::of(&owner, *slot))
        .into_iter()
        .map(|(item, choice)| {
            let entry = choice
                .filter(|choice| {
                    !row.locked
                        || matches!(
                            choice,
                            MenuChoice::Lock | MenuChoice::Hide | MenuChoice::ResetZoom
                        )
                })
                .map(|choice| MenuEntry {
                    slot: *slot,
                    generation: owner.generation(),
                    choice,
                });
            (item, entry)
        })
        .collect();
    let opened = context_menu::open(
        &mut commands,
        &skins,
        (event.pointer.location().position, scale.as_deref()),
        rows,
    );
    for entry in &opened.entries {
        commands.entity(*entry).observe(menu_action);
    }
    menu.0 = Some(opened.layer);
}

/// Escape closes the slot menu; a new session generation drops it. A menu that the shared popup
/// closed gives its claim on the bar back.
pub(super) fn close_menu(
    keys: Option<Res<ButtonInput<KeyCode>>>,
    owner: NonSend<HostOwner>,
    entries: Query<&MenuEntry>,
    layers: Query<(), With<context_menu::CursorAnchor>>,
    mut menu: ResMut<SlotMenu>,
    mut commands: Commands,
) {
    let Some(layer) = menu.0 else {
        return;
    };
    if !layers.contains(layer) {
        menu.0 = None;
        return;
    }
    let escape = keys.is_some_and(|keys| keys.just_pressed(KeyCode::Escape));
    let stale = owner.play.is_none()
        || entries
            .iter()
            .any(|entry| entry.generation != owner.generation());
    if escape || stale {
        commands.entity(layer).try_despawn();
        menu.0 = None;
    }
}

fn menu_action(
    event: On<Activate>,
    guard: ModalGuard,
    entries: Query<&MenuEntry>,
    owner: NonSend<HostOwner>,
    mut editor: ResMut<editor::EditorState>,
    (mut menu, mut scale): (ResMut<SlotMenu>, Option<ResMut<ModuleScale>>),
    mut commands: Commands,
) {
    if !guard.allows(event.entity) {
        return;
    }
    let Ok(entry) = entries.get(event.entity) else {
        return;
    };
    if let Some(layer) = menu.0.take() {
        commands.entity(layer).try_despawn();
    }
    let Some(play) = &owner.play else {
        return;
    };
    if entry.generation != owner.generation() || play.view.gameplay_input_blocked(&play.link) {
        return;
    }
    let generation = entry.generation;
    let bar = entry.slot / ROW_SLOTS;
    let Some(row) = play.link.bar_layout().rows.get(bar).cloned() else {
        return;
    };
    match entry.choice {
        MenuChoice::Lock => configure(&play.link, bar, false, true),
        MenuChoice::Hide => configure(&play.link, bar, true, false),
        MenuChoice::ResetZoom => {
            if let Some(scale) = scale.as_mut() {
                scale.set(Module::ActionBars, 1.);
            }
        }
        _ if !row.enabled || row.locked => {}
        MenuChoice::AssignSpell => editor.open_page(entry.slot, generation, Page::Spell),
        // An empty slot takes the item that the next click points at.
        MenuChoice::AssignObject
            if Filled::of(&owner, entry.slot).action != Some(MenuChoice::AssignObject) =>
        {
            pick::start(&mut commands, entry.slot, generation);
        }
        MenuChoice::AssignObject => editor.open_page(entry.slot, generation, Page::Object),
        MenuChoice::SetText => editor.open_page(entry.slot, generation, Page::Text),
        MenuChoice::AssignPassive => editor.open_page(entry.slot, generation, Page::Passive),
        MenuChoice::AssignAction => editor.open_page(entry.slot, generation, Page::Action),
        MenuChoice::EditHotkey => editor.open_hotkey(entry.slot, generation),
        MenuChoice::AssignMulti => {
            let saved = owner.settings.preferences.bar_actions.0.get(&entry.slot);
            editor.open_multi(&play.link, entry.slot, generation, saved);
        }
        MenuChoice::Clear => {
            play.link.clear_bar_action(entry.slot);
            play.link.assign_spell_slot(entry.slot, None);
        }
    }
}
