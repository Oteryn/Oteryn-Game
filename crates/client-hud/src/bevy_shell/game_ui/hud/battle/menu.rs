//! The menus of the battle list: `BattleListSubMenu` of the header button and the window's own
//! right-click menu (game_battle/battle.lua).
use super::*;
use crate::bevy_shell::{
    game_ui::hud_panes::{BattlePage, OfList, context_menu},
    gameplay_dialogs::popup::{Item, context_caption},
};
use crate::play::feature_0017_attack::view::BattleSort;
use bevy::picking::pointer::PointerButton;

const SORTS: [(BattleSort, &str, &str); 8] = [
    (
        BattleSort::Appearance,
        "Sort Ascending by Display Time",
        "Sortuj rosnąco według czasu wyświetlania",
    ),
    (
        BattleSort::AppearanceDescending,
        "Sort Descending by Display Time",
        "Sortuj malejąco według czasu wyświetlania",
    ),
    (
        BattleSort::DistanceAscending,
        "Sort Ascending by Distance",
        "Sortuj rosnąco według odległości",
    ),
    (
        BattleSort::DistanceDescending,
        "Sort Descending by Distance",
        "Sortuj malejąco według odległości",
    ),
    (
        BattleSort::HealthAscending,
        "Sort Ascending by % Hit Points",
        "Sortuj rosnąco według % punktów życia",
    ),
    (
        BattleSort::HealthDescending,
        "Sort Descending by % Hit Points",
        "Sortuj malejąco według % punktów życia",
    ),
    (
        BattleSort::Name,
        "Sort Ascending by Name",
        "Sortuj rosnąco według nazwy",
    ),
    (
        BattleSort::NameDescending,
        "Sort Descending by Name",
        "Sortuj malejąco według nazwy",
    ),
];

type Rows = Vec<(Item, Option<HudAction>)>;

fn entry(rows: &mut Rows, generation: u64, item: Item, command: Command) {
    rows.push((
        item,
        Some(HudAction {
            generation,
            command,
        }),
    ));
}

/// The button of the header opens the menu of its list below itself. The list becomes the active
/// one, which the entries of the menu act on.
pub fn button(
    event: On<Activate>,
    guard: ModalGuard,
    owner: NonSend<HostOwner>,
    buttons: Query<(
        &HudAction,
        Option<&OfList>,
        &ComputedNode,
        &UiGlobalTransform,
    )>,
    (skins, scale): (Res<Skins>, Option<Res<UiScale>>),
    mut commands: Commands,
) {
    let Ok((action, of, node, place)) = buttons.get(event.entity) else {
        return;
    };
    if !matches!(action.command, Command::BattleMenu)
        || action.generation != owner.generation()
        || !guard.allows(event.entity)
        || owner.modal_active()
    {
        return;
    }
    let Some(play) = &owner.play else { return };
    let lists = &owner.settings.preferences.battle_lists;
    let active = play.link.active_battle_list();
    let index = of.map_or(active, |list| list.0);
    let Some(list) = lists.get(index) else {
        return;
    };
    if index != active && !play.link.battle_select_list(index) {
        return;
    }
    let generation = action.generation;
    let mut rows = Rows::new();
    entry(
        &mut rows,
        generation,
        Item::entry(context_caption("Edit Name", "Edytuj nazwę")),
        Command::BattleListEditor,
    );
    entry(
        &mut rows,
        generation,
        Item::entry(context_caption(
            "Open secondary battle list",
            "Otwórz dodatkową listę walki",
        )),
        Command::BattleListNew,
    );
    rows.push((Item::Separator, None));
    for (sort, en, pl) in SORTS {
        entry(
            &mut rows,
            generation,
            Item::check(context_caption(en, pl), list.sort == sort),
            Command::BattleSort(sort),
        );
    }
    let scale = scale.as_deref();
    let at = context_menu::below(node, place, scale);
    context_menu::open(&mut commands, &skins, (at, scale), rows);
}

/// A right click on the free part of the page of a list.
pub fn window(
    event: On<PointerClick>,
    guard: ModalGuard,
    owner: NonSend<HostOwner>,
    regions: Res<crate::bevy_shell::game_ui::GameRegions>,
    (parents, pages, actions): (
        Query<&ChildOf>,
        Query<&BattlePage>,
        Query<(), With<HudAction>>,
    ),
    (skins, scale): (Res<Skins>, Option<Res<UiScale>>),
    mut commands: Commands,
) {
    if event.entity != event.original_event_target()
        || super::super::vip::menu::button_role(&owner, event.button) != PointerButton::Secondary
        || !guard.allows(event.entity)
        || owner.modal_active()
    {
        return;
    }
    if owner.play.is_none() {
        return;
    }
    let mut list = None;
    for entity in std::iter::once(event.entity).chain(parents.iter_ancestors(event.entity)) {
        // A creature row has a menu of its own.
        if actions.contains(entity) {
            return;
        }
        let page = pages.get(entity).ok().map(|page| page.list);
        list = page.or((entity == regions.battle).then_some(0));
        if list.is_some() {
            break;
        }
    }
    let Some(list) = list else { return };
    let generation = owner.generation();
    let mut rows = Rows::new();
    entry(
        &mut rows,
        generation,
        Item::entry(context_caption("Edit Name", "Edytuj nazwę")),
        Command::BattleListName(list),
    );
    // Only the lists the player added can be cleared and closed.
    if list > 0 {
        for (en, pl, command) in [
            (
                "Create New Battle List",
                "Utwórz nową listę walki",
                Command::BattleListNew,
            ),
            (
                "Clear Configurations",
                "Wyczyść ustawienia",
                Command::BattleListClear(list),
            ),
            (
                "Close Battle List",
                "Zamknij listę walki",
                Command::BattleListClose(list),
            ),
        ] {
            entry(
                &mut rows,
                generation,
                Item::entry(context_caption(en, pl)),
                command,
            );
        }
    }
    context_menu::open(
        &mut commands,
        &skins,
        (event.pointer.location().position, scale.as_deref()),
        rows,
    );
}
