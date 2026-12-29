//! The menus of the battle list: `BattleListSubMenu` of the header button and the window's own
//! right-click menu (game_battle/battle.lua).
use super::*;
use crate::bevy_shell::{
    game_ui::hud_panes::context_menu,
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

/// The button of the header opens the menu of the active list below itself.
pub(in crate::bevy_shell::game_ui::hud) fn button(
    event: On<Activate>,
    guard: ModalGuard,
    owner: NonSend<HostOwner>,
    buttons: Query<(&HudAction, &ComputedNode, &UiGlobalTransform)>,
    (skins, scale): (Res<Skins>, Option<Res<UiScale>>),
    mut commands: Commands,
) {
    let Ok((action, node, place)) = buttons.get(event.entity) else {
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
    let Some(list) = lists.get(play.link.active_battle_list()) else {
        return;
    };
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
    // The menu takes logical window coordinates.
    let at = (place.translation + node.size() * Vec2::new(-0.5, 0.5))
        * node.inverse_scale_factor
        * scale.map_or(1., |scale| scale.0);
    context_menu::open(&mut commands, &skins, (at, scale), rows);
}

/// A right click on the free part of the window, or on the header of one of its lists.
pub(in crate::bevy_shell::game_ui::hud) fn window(
    event: On<PointerClick>,
    guard: ModalGuard,
    owner: NonSend<HostOwner>,
    regions: Res<crate::bevy_shell::game_ui::GameRegions>,
    (parents, actions): (Query<&ChildOf>, Query<&HudAction>),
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
    let Some(play) = &owner.play else { return };
    let page = parents.get(regions.battle).map(ChildOf::parent).ok();
    let mut list = None;
    for entity in std::iter::once(event.entity).chain(parents.iter_ancestors(event.entity)) {
        if let Ok(action) = actions.get(entity) {
            let Command::BattleList(index) = action.command else {
                return;
            };
            list = Some(index);
            break;
        }
        if entity == regions.battle || Some(entity) == page {
            list = Some(play.link.active_battle_list());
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
