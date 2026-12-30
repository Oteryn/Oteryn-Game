//! Shortcuts shares the sidebar catalog, with changes staged until Apply or Ok.
use super::*;
use crate::bevy_shell::{game_ui::art, ui::toolbar::grid};
use bevy::ui_widgets::{Activate, Button, ScrollArea};

#[derive(Component, Clone, Copy)]
enum Edit {
    Select(&'static str),
    Add,
    Remove,
    Up,
    Down,
}

type Entry = (&'static str, &'static str);

fn title_for(label: &'static str) -> &'static str {
    if keys::polish() {
        match label {
            "Action Bars" => "Paski akcji",
            "Analysers" => "Analizatory",
            "Battle" => "Lista walki",
            "Bestiary" => "Bestiariusz",
            "Bestiary Tracker" => "Śledzenie bestiariusza",
            "Bosstiary" => "Katalog bossów",
            "Bosstiary Tracker" => "Śledzenie bossów",
            "Change Channel" => "Zmień kanał",
            "Chat" => "Czat",
            "Compendium" => "Kompendium",
            "Cyclopedia" => "Encyklopedia",
            "Cyclopedia Map" => "Mapa encyklopedii",
            "Daily Rewards" => "Codzienne nagrody",
            "Depot" => "Depozyt",
            "Forge" => "Kuźnia",
            "Highscores" => "Ranking",
            "Houses" => "Domy",
            "Imbuing" => "Nasycanie przedmiotów",
            "Inspection" => "Inspekcja",
            "Inventory" => "Ekwipunek",
            "Loot Containers" => "Pojemniki na łupy",
            "Map Overview" => "Przegląd mapy",
            "Market" => "Rynek",
            "Minimap" => "Minimapa",
            "NPC Trade" => "Handel z NPC",
            "Outfit" => "Strój",
            "Outfit Memorial" => "Pamiątka stroju",
            "Party" => "Drużyna",
            "Premium" => "Premium",
            "Prey" => "Polowanie",
            "Private Channels" => "Kanały prywatne",
            "Quest Log" => "Dziennik zadań",
            "Report Bug" => "Zgłoś błąd",
            "Report Player" => "Zgłoś gracza",
            "Rule Violation Record" => "Historia naruszeń zasad",
            "Skills" => "Umiejętności",
            "Social" => "Społeczność",
            "Spellbook" => "Księga zaklęć",
            "Stash" => "Skrytka",
            "Store Inbox" => "Skrzynka sklepowa",
            "Task Board" => "Tablica zadań",
            "Unjustified Points" => "Punkty za nieuzasadnione zabójstwa",
            "VIP" => "VIP",
            "Weapon Proficiency" => "Biegłość w posługiwaniu się bronią",
            "Welcome Back" => "Witaj ponownie",
            "Wheel" => "Koło przeznaczenia",
            "Boss Slots" => "Miejsca na bossów",
            "Friends" => "Znajomi",
            "Imbuement Tracker" => "Śledzenie nasyceń",
            "Lens Help" => "Pomoc kontekstowa",
            "Player Guide" => "Podręcznik gracza",
            "Prey Widget" => "Panel polowania",
            "Remove" => "Usuń",
            "Up" => "W górę",
            "Down" => "W dół",
            "+ Add" => "+ Dodaj",
            _ => crate::bevy_shell::ui::toolbar::forms::polish(label)
                .unwrap_or_else(|| oteryn_client_ui::localization::tr(label)),
        }
    } else {
        oteryn_client_ui::localization::tr(label)
    }
}

fn lists(draft: &crate::play::ReferencePreferences) -> (Vec<Entry>, Vec<Entry>) {
    let mut available: Vec<_> = grid::entries().map(|(label, id, _)| (label, id)).collect();
    available.sort_unstable();
    let mut displayed = Vec::new();
    let mut take = |id: &str| {
        if let Some(i) = available.iter().position(|entry| entry.1 == id) {
            displayed.push(available.remove(i));
        }
    };
    if let Some(order) = &draft.toolbar_order {
        for id in order {
            take(id);
        }
    } else {
        for id in grid::DEFAULT {
            take(id);
        }
    }
    (displayed, available)
}

pub(super) fn build(
    commands: &mut Commands,
    parent: Entity,
    skins: &Skins,
    draft: &crate::play::ReferencePreferences,
    selection: Option<&'static str>,
) {
    let (displayed, available) = lists(draft);
    for (title, entries, shown) in [
        (
            keys::localized("Displayed Shortcuts", "Widoczne skróty"),
            displayed,
            true,
        ),
        (
            keys::localized("Available Shortcuts", "Dostępne skróty"),
            available,
            false,
        ),
    ] {
        section::label(commands, parent, skins, title);
        let selected = entries.iter().position(|entry| Some(entry.1) == selection);
        let group = commands
            .spawn(Node {
                width: percent(100.),
                height: px(180.),
                flex_shrink: 0.,
                column_gap: px(5.),
                ..default()
            })
            .id();
        commands.entity(parent).add_child(group);
        let offset = selected.unwrap_or_default().saturating_sub(6) as f32 * 24.;
        let list = commands
            .spawn((
                source::frame(skins.inset.clone(), [1.; 4]),
                ScrollArea,
                ScrollPosition(Vec2::new(0., offset)),
                Node {
                    flex_direction: FlexDirection::Column,
                    flex_grow: 1.,
                    min_width: px(0.),
                    height: percent(100.),
                    overflow: Overflow::scroll_y(),
                    padding: UiRect::all(px(3.)),
                    ..default()
                },
            ))
            .id();
        let tools = commands
            .spawn(Node {
                flex_direction: FlexDirection::Column,
                row_gap: px(4.),
                ..default()
            })
            .id();
        commands.entity(group).add_children(&[list, tools]);
        if entries.is_empty() {
            section::label(commands, list, skins, keys::localized("None", "Brak"));
        }
        for (i, &(label, id)) in entries.iter().enumerate() {
            let color = if Some(i) == selected {
                Color::srgb(0.30, 0.36, 0.43)
            } else if i % 2 == 0 {
                Color::srgba(0., 0., 0., 0.19)
            } else {
                Color::NONE
            };
            let row = commands
                .spawn((
                    Name::new(format!("shortcuts.{id}")),
                    Button,
                    Edit::Select(id),
                    bevy::input_focus::tab_navigation::TabIndex(0),
                    Node {
                        width: percent(100.),
                        height: px(24.),
                        flex_shrink: 0.,
                        align_items: AlignItems::Center,
                        column_gap: px(6.),
                        ..default()
                    },
                    BackgroundColor(color),
                ))
                .observe(edit)
                .id();
            let icon = art::spawn(
                commands,
                &skins.font,
                grid::key(label),
                &grid::short(label),
                Vec2::splat(20.),
            );
            let caption = commands
                .spawn(source::text(
                    title_for(label),
                    source::font(skins.font.clone(), false),
                ))
                .id();
            commands.entity(row).add_children(&[icon, caption]);
            commands.entity(list).add_child(row);
        }
        let mut action = |caption: &'static str, role: Edit, enabled: bool| {
            let entity = section::action(
                commands,
                tools,
                skins,
                title_for(caption),
                68.,
                &format!("shortcuts.{caption}"),
                false,
            );
            commands.entity(entity).try_insert(role).observe(edit);
            if !enabled {
                commands
                    .entity(entity)
                    .try_insert(bevy::ui::InteractionDisabled);
            }
        };
        if shown {
            action("Remove", Edit::Remove, selected.is_some());
            action("Up", Edit::Up, selected.is_some_and(|i| i > 0));
            action(
                "Down",
                Edit::Down,
                selected.is_some_and(|i| i + 1 < entries.len()),
            );
        } else {
            action("+ Add", Edit::Add, selected.is_some());
        }
    }
}

fn edit(
    event: On<Activate>,
    actions: Query<&Edit>,
    mut owner: NonSendMut<HostOwner>,
    mut state: ResMut<OptionsState>,
    guard: ModalGuard,
) {
    if !section::editable(&owner, &state, &guard, event.entity, Page::Shortcuts) {
        return;
    }
    let Ok(&action) = actions.get(event.entity) else {
        return;
    };
    if let Edit::Select(id) = action {
        state.binding = Some(id);
    } else {
        let Some(id) = state.binding else { return };
        let Some(draft) = owner.preferences_draft() else {
            return;
        };
        let (mut displayed, available) = lists(draft);
        let index = displayed.iter().position(|entry| entry.1 == id);
        match (action, index) {
            (Edit::Add, None) => {
                let Some(entry) = available.into_iter().find(|entry| entry.1 == id) else {
                    return;
                };
                displayed.push(entry);
            }
            (Edit::Remove, Some(i)) => {
                displayed.remove(i);
            }
            (Edit::Up, Some(i)) if i > 0 => displayed.swap(i, i - 1),
            (Edit::Down, Some(i)) if i + 1 < displayed.len() => displayed.swap(i, i + 1),
            _ => return,
        }
        owner.edit_preferences(|draft| {
            draft.toolbar_order = Some(displayed.iter().map(|entry| entry.1.to_owned()).collect());
        });
    }
    state.revision = state.revision.wrapping_add(1);
}

#[cfg(test)]
#[test]
fn shortcuts_edit_the_sidebar_draft_and_reset_to_defaults() -> Result<(), Box<dyn std::error::Error>>
{
    let mut app = super::tests::app(Page::Shortcuts, None)?;
    let click = |app: &mut App, action| {
        let entity = app.world_mut().spawn(action).observe(edit).id();
        app.world_mut().trigger(Activate { entity });
    };
    click(&mut app, Edit::Select("battle"));
    click(&mut app, Edit::Up);
    let owner = app.world().non_send::<HostOwner>();
    assert_eq!(
        lists(owner.preferences_draft().ok_or("draft")?).0[0].1,
        "battle"
    );
    assert!(owner.settings.preferences.toolbar_order.is_none());
    click(&mut app, Edit::Remove);
    let owner = app.world().non_send::<HostOwner>();
    assert!(
        lists(owner.preferences_draft().ok_or("draft")?)
            .1
            .iter()
            .any(|e| e.1 == "battle")
    );
    click(&mut app, Edit::Add);
    assert_eq!(app.world().resource::<OptionsState>().revision, 4);
    app.world_mut().non_send_mut::<HostOwner>().apply(false);
    let owner = app.world().non_send::<HostOwner>();
    assert_eq!(
        lists(&owner.settings.preferences).0.last().map(|e| e.1),
        Some("battle")
    );
    let entity = app.world_mut().spawn(Control::Reset).observe(activate).id();
    app.world_mut().trigger(Activate { entity });
    let owner = app.world().non_send::<HostOwner>();
    assert!(
        owner
            .preferences_draft()
            .ok_or("draft")?
            .toolbar_order
            .is_none()
    );
    Ok(())
}
