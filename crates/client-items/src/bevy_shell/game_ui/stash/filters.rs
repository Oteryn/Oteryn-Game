//! The search and the three selectors above the stash as `game_stash.lua` keeps them: the search
//! starts 150 ms after the last change, a chosen option at once.
use super::*;
use crate::bevy_shell::ui::sheet;
use bevy::ui_widgets::{Button, ScrollArea};
use oteryn_client_ui::stash::Sort;
use std::time::Duration;

const SEARCH_DELAY: Duration = Duration::from_millis(150);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Combo {
    Category,
    Trader,
    Order,
}

/// The categories of the reference client that the server knows, by its own name for them.
const CATEGORIES: [(&str, &str); 22] = [
    ("Show All", ""),
    ("Show Delivery Items", "delivery"),
    ("Show Imbuement Items", "imbuement"),
    ("Show Ammunition", "ammunition"),
    ("Show Amulets", "amulet"),
    ("Show Armors", "torso"),
    ("Show Axes", "axe"),
    ("Show Boots", "feet"),
    ("Show Clubs", "club"),
    ("Show Containers", "container"),
    ("Show Distance Weapons", "distance"),
    ("Show Fist Weapons", "fist"),
    ("Show Food", "food"),
    ("Show Helmets/Hats", "head"),
    ("Show Legs", "legs"),
    ("Show Others", "other"),
    ("Show Potions", "potions"),
    ("Show Rings", "ring"),
    ("Show Runes", "rune"),
    ("Show Shields", "shield"),
    ("Show Swords", "sword"),
    ("Show Wands/Rods", "wand"),
];

const TRADERS: [&str; 40] = [
    "Alaister",
    "Alesar",
    "Alexander",
    "Arkulius",
    "Asnarus",
    "Asphota",
    "Augustin",
    "Avan",
    "Brengus",
    "Chondur",
    "Dal the Huntress",
    "Domizian",
    "Esrik",
    "Fadil",
    "Fiona",
    "Flint",
    "Gladys",
    "Gnominission",
    "Grizzly Adams",
    "Haroun",
    "Inigo",
    "Irmana",
    "Khanna",
    "Kiru",
    "Lailene",
    "Luna",
    "Malunga",
    "Mugruu",
    "Nah'bob",
    "Rafzan",
    "Rashid",
    "Rock in a Hard Place",
    "Talila",
    "Tamoril",
    "Tamru",
    "Telas",
    "Tothdral",
    "Valindara",
    "Yaman",
    "Yasir",
];

const ORDERS: [(&str, Sort, bool); 4] = [
    ("Name (A-Z)", Sort::Name, false),
    ("Name (Z-A)", Sort::Name, true),
    ("Quantity (High to Low)", Sort::Stock, false),
    ("Quantity (Low to High)", Sort::Stock, true),
];

fn seller(name: &str) -> String {
    format!("{} {name}", widgets::tr("Sell to"))
}

impl Combo {
    /// The width of the selector and its list.
    pub fn width(self) -> f32 {
        match self {
            Self::Category => 245.,
            Self::Trader | Self::Order => 257.,
        }
    }

    fn options(self) -> Vec<String> {
        match self {
            Self::Category => CATEGORIES
                .iter()
                .map(|(caption, _)| widgets::tr(caption).to_owned())
                .collect(),
            Self::Trader => std::iter::once(widgets::tr("No Trader Selected").to_owned())
                .chain(TRADERS.iter().map(|name| seller(name)))
                .collect(),
            Self::Order => ORDERS
                .iter()
                .map(|(caption, ..)| widgets::tr(caption).to_owned())
                .collect(),
        }
    }

    fn chosen(self, panel: &StashPanel) -> Option<usize> {
        match self {
            Self::Category => {
                let current = SupplyFilter::parse(&panel.category).category;
                CATEGORIES
                    .iter()
                    .position(|(_, value)| value.eq_ignore_ascii_case(&current))
            }
            Self::Trader if panel.trader.is_empty() => Some(0),
            Self::Trader => TRADERS
                .iter()
                .position(|name| name.eq_ignore_ascii_case(&panel.trader))
                .map(|index| index + 1),
            Self::Order => ORDERS
                .iter()
                .position(|(_, sort, reverse)| (*sort, *reverse) == (panel.sort, panel.reverse)),
        }
    }

    /// The chosen option; a filter saved by an earlier version may name none of them.
    pub fn caption(self, panel: &StashPanel) -> String {
        self.chosen(panel)
            .and_then(|index| self.options().into_iter().nth(index))
            .unwrap_or_else(|| match self {
                Self::Category => SupplyFilter::parse(&panel.category).category,
                Self::Trader => seller(&panel.trader),
                Self::Order => String::new(),
            })
    }
}

/// The option of the order selector, for the request that names both parts at once.
pub fn order(index: usize) -> Option<(Sort, bool)> {
    ORDERS
        .get(index)
        .map(|(_, sort, reverse)| (*sort, *reverse))
}

/// The open list below its selector; a click beside it closes it.
pub fn open(
    commands: &mut Commands,
    skins: &Skins,
    anchor: Entity,
    state: &State,
    combo: Combo,
    panel: &StashPanel,
) {
    let popup = commands
        .spawn((
            // Above the stash itself (166).
            GlobalZIndex(167),
            sheet::styled(
                "stash.filter_popup",
                Node {
                    position_type: PositionType::Absolute,
                    top: percent(100.),
                    width: percent(100.),
                    ..default()
                },
            ),
        ))
        .id();
    commands.entity(anchor).add_child(popup);
    let outside = commands
        .spawn((
            Button,
            Control {
                generation: state.generation,
                revision: state.revision,
                kind: Kind::Menu(combo),
            },
            sheet::styled(
                "stash.filter_outside",
                Node {
                    position_type: PositionType::Absolute,
                    left: Val::Vw(-100.),
                    top: Val::Vh(-100.),
                    width: Val::Vw(200.),
                    height: Val::Vh(200.),
                    ..default()
                },
            ),
        ))
        .observe(activate)
        .id();
    let list = commands
        .spawn((
            ScrollArea,
            ZIndex(1),
            sheet::background("stash.filter_menu"),
            sheet::styled(
                "stash.filter_menu",
                Node {
                    width: percent(100.),
                    overflow: Overflow::scroll_y(),
                    flex_direction: FlexDirection::Column,
                    ..default()
                },
            ),
        ))
        .id();
    commands.entity(popup).add_children(&[outside, list]);
    let chosen = combo.chosen(panel);
    for (index, caption) in combo.options().iter().enumerate() {
        let option = widgets::button(
            commands,
            skins,
            list,
            state,
            Kind::Pick(combo, index),
            caption,
            true,
        );
        if chosen == Some(index) {
            commands.entity(option).try_insert(bevy::ui::Checked);
        }
    }
}

/// The text the player typed and since when it is unchanged.
#[derive(Default)]
pub struct Typed {
    value: Option<String>,
    since: Duration,
    sent: bool,
}

/// Asks for the typed text once it rests; a pending answer holds it back, never drops it.
pub fn search(
    time: Option<Res<Time<Real>>>,
    owner: NonSend<HostOwner>,
    mut state: ResMut<State>,
    fields: Query<&EditableText, With<Search>>,
    held: Query<(), (With<Control>, With<Pressed>)>,
    guard: ModalGuard,
    mut typed: Local<Typed>,
) {
    let (Some(time), Ok(text), Some(panel), Some(root)) =
        (time, fields.single(), &state.panel, state.root)
    else {
        *typed = Typed::default();
        return;
    };
    let value = text.value().to_string();
    if value.trim() == panel.query.trim() {
        *typed = Typed::default();
        return;
    }
    let now = time.elapsed();
    if typed.value.as_ref() != Some(&value) {
        *typed = Typed {
            value: Some(value),
            since: now,
            sent: false,
        };
        return;
    }
    // The answer rebuilds the window, so a control under the pressed button comes first.
    if typed.sent
        || !held.is_empty()
        || panel.pending
        || state.filter.is_some()
        || now.saturating_sub(typed.since) < SEARCH_DELAY
        || !valid(&owner, &state)
        || !guard.allows(root)
    {
        return;
    }
    typed.sent = true;
    state.filter = Some(Kind::Search);
}

/// Sends the changed filter together with the text in the search field.
pub(super) fn finish(
    owner: NonSend<HostOwner>,
    mut state: ResMut<State>,
    fields: Query<&EditableText, With<Search>>,
    guard: ModalGuard,
) {
    let Some(kind) = state.filter else {
        return;
    };
    if !state.root.is_some_and(|root| guard.allows(root)) || !valid(&owner, &state) {
        state.filter = None;
        state.dirty = true;
        return;
    }
    let text = fields.single().ok();
    if text.is_some_and(|text| {
        text.pending_paste.is_some()
            || text
                .pending_edits
                .iter()
                .any(bevy::text::TextEdit::is_destructive)
    }) {
        return;
    }
    state.filter = None;
    // The list of the selector closes even when the same option was chosen again.
    state.dirty |= matches!(kind, Kind::Pick(..));
    let Some(play) = &owner.play else {
        return;
    };
    let panel = play.link.stash_panel();
    let search = text.map_or(panel.query, |text| text.value().to_string());
    let mut supply = SupplyFilter::parse(&panel.category);
    let mut trader = panel.trader;
    match kind {
        Kind::Supply(selection) => supply.select(selection),
        Kind::Pick(Combo::Category, index) => {
            let Some((_, value)) = CATEGORIES.get(index) else {
                return;
            };
            supply.category = (*value).to_owned();
        }
        Kind::Pick(Combo::Trader, index) => {
            trader = index
                .checked_sub(1)
                .and_then(|index| TRADERS.get(index))
                .map_or_else(String::new, |name| (*name).to_owned());
        }
        _ => {}
    }
    play.link.stash_filter(search, supply.encode(), trader);
}
