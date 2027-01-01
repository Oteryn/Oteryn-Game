//! Writes the client's state into the widgets of the open tab.
use super::*;
use crate::bevy_shell::game_ui::{
    cyclopedia_frame::comma,
    parts::Combo,
    projection::{ItemArtwork, RenderedItem},
};
use crate::bevy_shell::ui::sheet;
use bevy::{
    ecs::system::SystemParam,
    text::LineBreak,
    ui::{Checked, InteractionDisabled},
};
use oteryn_client_ui::npc_shop::NpcTradeSide;

/// OTClient's classes of an item; the first two are not numbered.
pub const CLASSES: [&str; 6] = ["All", "None", "Class 1", "Class 2", "Class 3", "Class 4"];

/// What stands in the place of the details that are not here.
pub(super) fn status(chosen: &Chosen) -> &str {
    match &chosen.refused {
        Some(reason) => reason,
        None => caption("Status: Loading, please wait..."),
    }
}

/// Categories whose items are held in one hand or two (`hasHandedFilter`), by their names in
/// Tibia's market and by the names the server gives its item types and slots.
fn weapons(category: &str) -> bool {
    let name = category.to_lowercase();
    [
        "weapon", "wand", "rods", "axe", "club", "sword", "distance", "fist", "hands",
    ]
    .iter()
    .any(|part| name.contains(part))
}
/// Categories whose items have a class (`hasClassificationFilter`).
fn classed(category: &str) -> bool {
    let name = category.to_lowercase();
    weapons(category)
        || [
            "armors",
            "creature products",
            "helmets",
            "valuables",
            "legs",
            "boots",
            "shield",
            "spellbook",
        ]
        .iter()
        .any(|part| name.contains(part))
        || ["head", "body", "feet"].contains(&name.as_str())
}

#[cfg(test)]
#[test]
fn the_server_names_of_weapons_and_armour_have_their_filters() {
    for name in [
        "Axe",
        "Club",
        "Distance",
        "Fist",
        "Sword",
        "Wand",
        "weapon hand",
        "both hands",
        "wand/rod",
        "Swords",
    ] {
        assert!(weapons(name) && classed(name), "{name}");
    }
    for name in [
        "head",
        "body",
        "legs",
        "feet",
        "Shield",
        "shield hand",
        "Armors",
    ] {
        assert!(!weapons(name) && classed(name), "{name}");
    }
    assert!(!weapons("Creature Products"));
    for name in ["Bed", "Container", "Rune", "neck", "finger", "TrashHolder"] {
        assert!(!weapons(name) && !classed(name), "{name}");
    }
}

#[cfg(test)]
#[test]
fn a_value_has_the_colour_of_its_step() {
    assert_eq!((worth_mark(0), worth_mark(49)), (None, None));
    let marks = [50, 1_000, 10_000, 100_000, 1_000_000].map(worth_mark);
    for (index, mark) in marks.iter().enumerate() {
        assert!(mark.is_some() && !marks[..index].contains(mark));
    }
    assert_eq!(worth_mark(999), marks[0]);
    assert_eq!(worth_mark(999_999), marks[3]);
}

#[derive(SystemParam)]
pub struct Widgets<'w, 's> {
    commands: Commands<'w, 's>,
    nodes: Query<'w, 's, &'static mut Node>,
    texts: Query<'w, 's, &'static mut Text>,
    inks: Query<'w, 's, &'static mut TextColor>,
    outlines: Query<'w, 's, &'static Outline>,
    marks: Query<'w, 's, (Has<Checked>, Has<InteractionDisabled>)>,
    lists: Query<'w, 's, &'static mut List>,
    combos: Query<'w, 's, &'static mut Combo>,
    children: Query<'w, 's, &'static Children>,
}
impl Widgets<'_, '_> {
    fn display(&mut self, entity: Entity, shown: bool) {
        let display = if shown { Display::Flex } else { Display::None };
        if let Ok(mut node) = self.nodes.get_mut(entity)
            && node.display != display
        {
            node.display = display;
        }
    }
    fn text(&mut self, entity: Entity, value: &str) {
        if let Ok(mut text) = self.texts.get_mut(entity)
            && text.0 != value
        {
            value.clone_into(&mut text.0);
        }
    }
    /// Draws the chosen item in the field below the list.
    fn draw(&mut self, field: Entity, skins: &Skins, id: u32) {
        let mut field = self.commands.entity(field);
        field.despawn_children().try_remove::<RenderedItem>();
        match drawing(id) {
            Picture::Item { appearance, count } => {
                field.try_insert((
                    ItemArtwork {
                        key: (appearance, count, 0),
                        show_count: false,
                    },
                    ImageNode {
                        color: Color::NONE,
                        ..default()
                    },
                ));
            }
            _ => {
                field
                    .try_remove::<(ItemArtwork, ImageNode)>()
                    .with_child(source::text("?", source::font(skins.font.clone(), false)));
            }
        }
    }
    /// The result and the frame of the chosen item tell how much it is worth.
    fn worth(&mut self, view: &View, value: u64) {
        let mark = worth_mark(value);
        let ink = mark.unwrap_or(oteryn_client_ui_bevy::TEXT_COLOR);
        if let Ok(mut color) = self.inks.get_mut(view.result)
            && color.0 != ink
        {
            color.0 = ink;
        }
        let framed = self.outlines.get(view.picture).ok();
        if framed.map(|outline| outline.color) == mark {
            return;
        }
        let mut picture = self.commands.entity(view.picture);
        match mark {
            Some(color) => picture.try_insert(Outline::new(px(1.), px(0.), color)),
            None => picture.try_remove::<Outline>(),
        };
    }
    fn mark(&mut self, entity: Entity, checked: bool, enabled: bool) {
        let Ok((was_checked, _)) = self.marks.get(entity) else {
            return;
        };
        if was_checked != checked {
            if checked {
                self.commands.entity(entity).try_insert(Checked);
            } else {
                self.commands.entity(entity).try_remove::<Checked>();
            }
        }
        self.enable(entity, enabled);
    }
    fn enable(&mut self, entity: Entity, enabled: bool) {
        if let Ok((_, was_disabled)) = self.marks.get(entity)
            && was_disabled == enabled
        {
            if enabled {
                self.commands
                    .entity(entity)
                    .try_remove::<InteractionDisabled>();
            } else {
                self.commands.entity(entity).try_insert(InteractionDisabled);
            }
        }
    }
    /// The caption of a check box is the text beside its mark.
    fn relabel(&mut self, row: Entity, value: &str) {
        let children: Vec<Entity> = self
            .children
            .get(row)
            .map(|children| children.iter().collect())
            .unwrap_or_default();
        for child in children {
            self.text(child, value);
        }
    }
}

pub fn show(owner: NonSend<HostOwner>, mut state: ResMut<State>, mut widgets: Widgets) {
    let (Some(view), Some(play)) = (state.view, &owner.play) else {
        return;
    };
    let state = &mut *state;
    let mut panel = play.link.inspection_panel();
    let current = drive::loaded(&panel).filter(|loaded| *loaded == state.want);
    if state.categories.len() != panel.catalogue_query_categories.len()
        || !(panel.catalogue_query_categories.iter()).all(|name| state.categories.contains(name))
    {
        state
            .categories
            .clone_from(&panel.catalogue_query_categories);
        state
            .categories
            .sort_by_cached_key(|name| captions::category(name));
        if let Ok(mut list) = widgets.lists.get_mut(view.categories) {
            list.show(state.categories.len(), None);
        }
    }
    let category = state
        .categories
        .iter()
        .position(|name| *name == state.want.category);
    if let Ok(mut list) = widgets.lists.get_mut(view.categories)
        && list.selected() != category
    {
        list.select(category);
    }
    state.filters.project(&mut panel, &play.link);
    let rows: Vec<(u32, String)> = if current.is_some() && !state.want.is_empty() {
        panel
            .catalogue
            .values()
            .map(|item| (item.definition_ref, item.name.clone()))
            .collect()
    } else {
        Vec::new()
    };
    let changed = rows != state.rows || std::mem::take(&mut state.repaint);
    state.rows = rows;
    let paged = state.next != panel.catalogue_next && std::mem::take(&mut state.paging);
    state.next = panel.catalogue_next;
    if changed {
        // The cells tell again which rows are in view.
        state.at_end = false;
    } else if paged {
        // The filters let no row of the page through, so the same end is still in view.
        state.at_end = true;
    }
    if state.choose_first
        && let Some((id, _)) = state.rows.first()
    {
        let id = *id;
        state.choose(id);
    }
    let chosen = state
        .chosen
        .as_ref()
        .and_then(|chosen| state.rows.iter().position(|(id, _)| *id == chosen.id));
    if let Ok(mut list) = widgets.lists.get_mut(view.items) {
        if changed {
            list.show(state.rows.len(), chosen);
        } else if list.selected() != chosen {
            list.select(chosen);
        }
    }
    let waiting = !state.want.is_empty() && (current.is_none() || panel.pending);
    widgets.text(
        view.notice,
        if !state.notice.is_empty() {
            state.notice.as_str()
        } else if state.rows.is_empty() && !state.want.is_empty() {
            if waiting {
                caption("Waiting for the server")
            } else {
                caption("No items found")
            }
        } else if panel.catalogue_cut && current.is_some() {
            caption("The list is full. Search for a name to find the other items.")
        } else {
            ""
        },
    );
    let filters = state.filters;
    let handed = weapons(&state.want.category);
    for (entity, checked, enabled) in [
        (view.level, filters.level, true),
        (view.vocation, filters.vocation, true),
        (view.one_hand, filters.hands == 1, handed),
        (view.two_hands, filters.hands == 2, handed),
    ] {
        widgets.mark(entity, checked, enabled);
    }
    widgets.enable(view.class, classed(&state.want.category));
    let class = filters.class.map_or(0, |class| usize::from(class) + 1);
    if let Ok(mut combo) = widgets.combos.get_mut(view.class)
        && combo.selected != class
    {
        combo.selected = class;
    }
}

/// The window, the item, its number of drops, and whether its details or a refusal are there.
type ShownDetails = (Entity, u32, usize, bool, bool);

/// The right side: the details, prices and check boxes of the chosen item.
pub(super) fn values(
    owner: NonSend<HostOwner>,
    skins: Res<Skins>,
    mut state: ResMut<State>,
    mut widgets: Widgets,
    mut fields: Query<&mut EditableText>,
    mut shown: Local<Option<ShownDetails>>,
    mut marked: Local<Option<(u32, Option<Color>)>>,
) {
    let (Some(view), Some(play)) = (state.view, &owner.play) else {
        return;
    };
    let link = &play.link;
    let Some(chosen) = state.chosen.clone() else {
        return;
    };
    widgets.display(view.empty, false);
    widgets.display(view.info, true);
    widgets.display(view.source, true);
    widgets.display(view.picture, true);
    let details = chosen.item.as_ref();
    let wanted = Some((
        view.overlay,
        chosen.id,
        chosen.drops.len(),
        details.is_some(),
        chosen.refused.is_some(),
    ));
    if *shown != wanted {
        let other =
            shown.is_none_or(|(overlay, id, ..)| overlay != view.overlay || id != chosen.id);
        *shown = wanted;
        let mut lines: Vec<String> = details.map_or_else(
            || vec![status(&chosen).to_owned()],
            |item| {
                let facts = item
                    .attributes
                    .iter()
                    .filter(|(key, _)| {
                        !key.eq_ignore_ascii_case("category") && key != "Drop sources"
                    })
                    .map(|(key, value)| format!("{}: {value}", caption(key)));
                std::iter::once(item.name.clone()).chain(facts).collect()
            },
        );
        if !chosen.drops.is_empty() {
            lines.push(format!(
                "{}: {}",
                caption("Dropped by"),
                chosen.drops.join(", ")
            ));
        }
        rows(&mut widgets.commands, &skins, view.details, &lines);
        if other {
            widgets.draw(view.picture, &skins, chosen.id);
        }
        if other && let Ok(mut field) = fields.get_mut(view.own) {
            let own = Prices::read(link, chosen.id, false).own;
            field
                .editor_mut()
                .set_text(&own.map(|value| value.to_string()).unwrap_or_default());
        }
    }
    let market = link.catalogue_by_market(chosen.id);
    let prices = Prices::read(link, chosen.id, market);
    widgets.text(view.market, &comma(prices.market.unwrap_or(0)));
    let worth = prices.result().unwrap_or(0);
    widgets.text(view.result, &comma(worth));
    widgets.worth(&view, worth);
    // The row of the item has the same frame.
    let mark = Some((
        chosen.id,
        super::worth(link, chosen.id).and_then(worth_mark),
    ));
    if *marked != mark {
        if marked.is_some_and(|(id, _)| id == chosen.id) {
            state.repaint = true;
        }
        *marked = mark;
    }
    let shop = link.npc_shop_panel();
    for (area, side) in [
        (view.sell, NpcTradeSide::Sell),
        (view.buy, NpcTradeSide::Buy),
    ] {
        // The server names the offers of the merchant the player talks to, no others.
        let offers: Vec<String> = shop
            .live
            .quotes()
            .into_iter()
            .filter(|quote| quote.item == chosen.id && quote.side == side)
            .map(|quote| {
                format!(
                    "{} {}{}, {}",
                    comma(u64::from(quote.price)),
                    caption("gold"),
                    // The price is for the whole offer.
                    if quote.count > 1 {
                        format!(" ({}×)", quote.count)
                    } else {
                        String::new()
                    },
                    play.view
                        .inspection_requester_name(quote.npc)
                        .unwrap_or_else(|| caption("this merchant"))
                )
            })
            .collect();
        let text = offers.join("\n");
        widgets.text(area, &text);
    }
    let (analyser, tracked, excluded) = link.catalogue_loot_options(Some(chosen.id));
    let loot = link.quick_loot_panel();
    let mode = loot_mode(&loot);
    let listed = match &loot.pending {
        Some(LootAction::Add { definition, .. }) if *definition == chosen.id => true,
        Some(LootAction::Remove { definition, .. }) if *definition == chosen.id => false,
        _ => match mode {
            Mode::Skip => loot.skipped.contains(&chosen.id),
            Mode::Accept => loot.accepted.contains(&chosen.id),
        },
    };
    widgets.mark(view.npc, !market, analyser);
    widgets.mark(view.average, market, analyser);
    widgets.mark(view.track, tracked, analyser);
    widgets.mark(view.sale, excluded, true);
    widgets.mark(view.loot, listed, loot.selected && loot.pending.is_none());
    widgets.enable(view.manage, loot.selected);
    widgets.relabel(
        view.loot,
        caption(match mode {
            Mode::Skip => "Skip when Quick Looting",
            Mode::Accept => "Loot when Quick Looting",
        }),
    );
    // A refused price or edit says why.
    if state.notice.is_empty() && prices.market.is_none() && chosen.priced {
        let details = link.market_panel().details;
        if details.pending.is_none()
            && let Some(feedback) = details.feedback
        {
            state.notice = feedback.into();
        }
    }
}

fn rows(commands: &mut Commands, skins: &Skins, area: Entity, lines: &[String]) {
    commands.entity(area).despawn_children();
    for line in lines {
        commands
            .spawn((
                source::text(line.clone(), source::font(skins.font.clone(), false)),
                sheet::named("cyclopedia.items.line"),
                ChildOf(area),
            ))
            .try_insert(TextLayout::linebreak(LineBreak::WordOrCharacter));
    }
}
