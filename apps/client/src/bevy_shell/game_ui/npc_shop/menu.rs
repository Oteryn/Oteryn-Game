//! The menus of the trade: Options, and the right click on an offer.
use super::*;
use crate::bevy_shell::{game_ui::hud_panes::context_menu, gameplay_dialogs::popup::Item};
use bevy::picking::{events::PointerClick, pointer::PointerButton};

type Rows = Vec<(Item, Option<Action>)>;

fn ready(owner: &HostOwner, generation: u64) -> Option<oteryn_client_ui::npc_shop::NpcShopPanel> {
    if generation != owner.generation() || owner.input_locked() {
        return None;
    }
    let play = owner.play.as_ref()?;
    play.link
        .npc_shop_is_open()
        .then(|| play.link.npc_shop_panel())
}

/// The orders of the list and the checks of the side that is shown.
fn orders(
    panel: &oteryn_client_ui::npc_shop::NpcShopPanel,
    generation: u64,
    side: Option<NpcTradeSide>,
) -> Rows {
    let run = |kind| Some(Action { generation, kind });
    let entry = |en, pl, kind| (Item::entry(context_caption(en, pl)), run(kind));
    let check = |en, pl, on, kind| (Item::check(context_caption(en, pl), on), run(kind));
    let options = &panel.live.options;
    let mut rows: Rows = vec![
        entry("Sort by Name", "Sortuj według nazwy", Kind::SortName),
        entry("Sort by Price", "Sortuj według ceny", Kind::SortPrice),
        entry("Sort by Weight", "Sortuj według wagi", Kind::SortWeight),
        (Item::Separator, None),
    ];
    if side == Some(NpcTradeSide::Buy) {
        rows.push(check(
            "Ignore Capacity",
            "Ignoruj udźwig",
            options.ignore_capacity,
            Kind::IgnoreCapacity,
        ));
        if panel.live.options_selected {
            rows.push(check(
                "Buy with Backpack",
                "Kupuj z plecakiem",
                options.buy_in_backpacks,
                Kind::BuyInBackpacks,
            ));
        }
    } else {
        if panel.live.options_selected {
            rows.push(check(
                "Sell Equipped",
                "Sprzedawaj założone",
                panel.live.includes_equipment(),
                Kind::IncludeEquipped,
            ));
        }
        rows.push(check(
            "Only owned",
            "Tylko posiadane",
            options.only_owned,
            Kind::OnlyOwned,
        ));
    }
    rows.push((Item::Separator, None));
    rows.push(entry("Open backpack", "Otwórz plecak", Kind::OpenBackpack));
    rows
}

/// The menu of the options button.
pub(super) fn options(
    event: On<Activate>,
    guard: ModalGuard,
    owner: NonSend<HostOwner>,
    state: Res<State>,
    buttons: Query<(&Action, &ComputedNode, &UiGlobalTransform)>,
    (skins, scale): (Res<Skins>, Option<Res<UiScale>>),
    mut commands: Commands,
) {
    if !guard.allows(event.entity) {
        return;
    }
    let Ok((action, node, place)) = buttons.get(event.entity) else {
        return;
    };
    let Some(panel) = ready(&owner, action.generation) else {
        return;
    };
    let rows = orders(&panel, action.generation, state.side);
    let scale = scale.as_deref();
    let at = context_menu::below(node, place, scale);
    context_menu::open_with(&mut commands, &skins, (at, scale), rows, activate);
}

/// Look and Inspect of the offer under the pointer, then the options of the list.
pub(super) fn offer(
    event: On<PointerClick>,
    guard: ModalGuard,
    owner: NonSend<HostOwner>,
    state: Res<State>,
    actions: Query<&Action>,
    (skins, scale): (Res<Skins>, Option<Res<UiScale>>),
    mut commands: Commands,
) {
    if event.button != PointerButton::Secondary || !guard.allows(event.entity) {
        return;
    }
    let Ok(&Action {
        generation,
        kind: Kind::Select(quote),
    }) = actions.get(event.entity)
    else {
        return;
    };
    let Some(panel) = ready(&owner, generation) else {
        return;
    };
    let mut rows = Rows::new();
    if panel.selected {
        rows.push((
            Item::entry(context_caption("Look", "Obejrzyj")),
            Some(Action {
                generation,
                kind: Kind::LookAt(quote),
            }),
        ));
    }
    if owner
        .play
        .as_ref()
        .is_some_and(|play| play.link.inspection_panel().selected)
    {
        rows.push((
            Item::entry(context_caption("Inspect", "Zbadaj")),
            Some(Action {
                generation,
                kind: Kind::InspectAt(quote),
            }),
        ));
    }
    if !rows.is_empty() {
        rows.push((Item::Separator, None));
    }
    rows.extend(orders(&panel, generation, state.side));
    context_menu::open_with(
        &mut commands,
        &skins,
        (event.pointer.location().position, scale.as_deref()),
        rows,
        activate,
    );
}
