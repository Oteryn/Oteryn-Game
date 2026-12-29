//! The options menu (`npc_options.lua`) and the menu of a line of goods
//! (`onTradeItemMouseRelease` in `npc_trader.lua`).
use super::*;
use crate::bevy_shell::{game_ui::hud_panes::context_menu, gameplay_dialogs::popup};
use bevy::{ecs::system::SystemParam, picking::events::PointerClick, window::PrimaryWindow};
use popup::context_caption as caption;

/// The layer of the open menu and the session it was opened in.
#[derive(Resource, Default)]
pub(super) struct OpenMenu(Option<(u64, Entity)>);

impl OpenMenu {
    pub(super) fn is_open(&self) -> bool {
        self.0.is_some()
    }
}

#[derive(SystemParam)]
pub(super) struct Opener<'w, 's> {
    commands: Commands<'w, 's>,
    skins: Res<'w, Skins>,
    windows: Query<'w, 's, &'static Window, With<PrimaryWindow>>,
    scale: Option<Res<'w, UiScale>>,
    open: ResMut<'w, OpenMenu>,
}
impl Opener<'_, '_> {
    fn show(&mut self, generation: u64, rows: &[(popup::Item, Option<Kind>)]) {
        if let Some((_, old)) = self.open.0.take() {
            self.commands.entity(old).despawn();
        }
        let look = popup::Look {
            font: self.skins.font.clone(),
            frame: self.skins.frame.clone(),
            checked: Some(self.skins.checked.clone()),
            unchecked: Some(self.skins.unchecked.clone()),
        };
        let cursor = self
            .windows
            .single()
            .ok()
            .and_then(Window::cursor_position)
            .unwrap_or_default();
        let items: Vec<_> = rows.iter().map(|(item, _)| item.clone()).collect();
        let (opened, layer) = context_menu::spawn(
            &mut self.commands,
            &look,
            cursor,
            self.scale.as_deref(),
            &items,
        );
        self.commands.entity(opened.scrim).observe(dismiss);
        for (entity, kind) in opened
            .entries
            .iter()
            .zip(rows.iter().filter_map(|(_, kind)| *kind))
        {
            self.commands
                .entity(*entity)
                .try_insert(Action { generation, kind })
                .observe(activate)
                .observe(chosen);
        }
        self.open.0 = Some((generation, layer));
    }
}

/// The options button shows how the goods are listed and traded.
pub(super) fn options(
    event: On<Activate>,
    guard: ModalGuard,
    owner: NonSend<HostOwner>,
    state: Res<State>,
    mut opener: Opener,
) {
    let generation = owner.generation();
    if !guard.allows(event.entity) || state.generation != Some(generation) || owner.modal_active() {
        return;
    }
    let Some(play) = owner
        .play
        .as_ref()
        .filter(|play| play.link.npc_shop_is_open())
    else {
        return;
    };
    let shop = play.link.npc_shop_panel().live;
    let mut rows = vec![
        (
            popup::Item::entry(caption("Sort by Name", "Sortuj według nazwy")),
            Some(Kind::SortName),
        ),
        (
            popup::Item::entry(caption("Sort by Price", "Sortuj według ceny")),
            Some(Kind::SortPrice),
        ),
        (
            popup::Item::entry(caption("Sort by Weight", "Sortuj według wagi")),
            Some(Kind::SortWeight),
        ),
        (popup::Item::Separator, None),
    ];
    if state.side == Some(NpcTradeSide::Sell) {
        if shop.options_selected {
            rows.push((
                popup::Item::check(
                    caption("Sell Equipped", "Sprzedawaj założone"),
                    shop.includes_equipment(),
                ),
                Some(Kind::IncludeEquipped),
            ));
        }
        rows.push((
            popup::Item::check(
                caption("Only Owned", "Tylko posiadane"),
                shop.options.only_owned,
            ),
            Some(Kind::OnlyOwned),
        ));
    } else {
        rows.push((
            popup::Item::check(
                caption("Ignore Capacity", "Pomijaj udźwig"),
                shop.options.ignore_capacity,
            ),
            Some(Kind::IgnoreCapacity),
        ));
        if shop.options_selected {
            rows.push((
                popup::Item::check(
                    caption("Buy with Backpack", "Kupuj z plecakiem"),
                    shop.options.buy_in_backpacks,
                ),
                Some(Kind::BuyInBackpacks),
            ));
        }
    }
    opener.show(generation, &rows);
}

/// The right button on a line shows its menu and leaves the chosen goods alone.
pub(super) fn line(
    mut event: On<PointerClick>,
    guard: ModalGuard,
    lines: Query<&Action>,
    owner: NonSend<HostOwner>,
    mut opener: Opener,
) {
    if event.button != PointerButton::Secondary || !guard.allows(event.entity) {
        return;
    }
    let Ok(Action {
        generation,
        kind: Kind::Select(quote),
    }) = lines.get(event.entity).copied()
    else {
        return;
    };
    if generation != owner.generation() || owner.modal_active() {
        return;
    }
    event.propagate(false);
    opener.show(
        generation,
        &[
            (
                popup::Item::entry(caption("Look", "Obejrzyj")),
                Some(Kind::LineLook(quote)),
            ),
            (
                popup::Item::entry(caption("Inspect", "Zbadaj")),
                Some(Kind::LineInspect(quote)),
            ),
        ],
    );
}

fn dismiss(_event: On<PointerClick>, mut open: ResMut<OpenMenu>, mut commands: Commands) {
    if let Some((_, layer)) = open.0.take() {
        commands.entity(layer).despawn();
    }
}

/// A chosen entry closes the menu.
fn chosen(
    event: On<Activate>,
    guard: ModalGuard,
    mut open: ResMut<OpenMenu>,
    mut commands: Commands,
) {
    if guard.allows(event.entity)
        && let Some((_, layer)) = open.0.take()
    {
        commands.entity(layer).despawn();
    }
}

/// Escape closes the menu; so does the end of the trade.
pub(super) fn close(
    keys: Option<Res<ButtonInput<KeyCode>>>,
    owner: NonSend<HostOwner>,
    mut open: ResMut<OpenMenu>,
    mut commands: Commands,
) {
    let Some((generation, layer)) = open.0 else {
        return;
    };
    let ended = generation != owner.generation()
        || !owner
            .play
            .as_ref()
            .is_some_and(|play| play.link.npc_shop_is_open());
    if ended || keys.is_some_and(|keys| keys.just_pressed(KeyCode::Escape)) {
        commands.entity(layer).despawn();
        open.0 = None;
    }
}
