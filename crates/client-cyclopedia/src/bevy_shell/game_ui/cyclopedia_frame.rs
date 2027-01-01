//! The one window every Cyclopedia tab lives in (`game_cyclopedia.otui`): the row of tab icons,
//! the body of the open tab and the footer with gold, charm points, Back and Close.
//!
//! A tab calls [`frame`] with its own layer id, fills [`Frame::body`] and despawns
//! [`Frame::overlay`] when it closes. The frame switches tabs, goes back and closes by itself.
//! The panel is the layout entry "cyclopedia" in every tab, so it keeps its place and size.
use super::{
    GameModal,
    bosstiary::WindowAccess,
    cyclopedia_navigation::{FOOT_BUTTON, Subject, close_tab, fit_caption, spawn_back, tab_icons},
    feature_dialogs::houses::HouseWindow,
    parts::{HoverText, LocalPicture, Picture, picture},
};
use crate::bevy_shell::ui::sheet;
use crate::bevy_shell::{
    owner::{ActivePlay, BossTab, HostOwner, Phase},
    ui::{
        Skins,
        window_layout::{WindowLayer, window},
    },
    window_drag::DraggableDialog,
};
use bevy::{input_focus::tab_navigation::TabGroup, prelude::*, ui_widgets::Activate};
use oteryn_client_ui::localization::{Language, current};
use oteryn_client_ui_bevy as source;

/// The gold coin, whose picture stands beside the balance.
const GOLD_COIN: u16 = 3031;

/// What a tab gets from the frame.
#[derive(Clone, Copy, Debug)]
pub struct Frame {
    /// The root to despawn; the tab keeps its own modal and focus state on it.
    pub overlay: Entity,
    /// The window itself, for a tab that keeps its overlay (see [`panel`]).
    pub panel: Entity,
    /// The empty column between the tab icons and the footer.
    pub body: Entity,
    /// The end of the footer's left side, for a button of the tab ("Bestiary Tracker").
    pub footer: Entity,
}

/// A value of the footer, on its text; the box around it hides while the value is unknown.
#[derive(Component, Clone, Copy, PartialEq, Eq, Debug)]
pub enum Balance {
    Gold(Subject),
    Charms,
    Echoes,
}

#[derive(Component)]
pub struct Close {
    generation: u64,
    pub from: Subject,
}

/// The balances OTClient shows beside each tab.
fn balances_of(from: Subject, boss: Option<BossTab>) -> &'static [Balance] {
    match (from, boss) {
        (Subject::Map, _) => &[Balance::Gold(Subject::Map)],
        (Subject::Houses, _) => &[Balance::Gold(Subject::Houses)],
        (Subject::Bosstiary, Some(BossTab::Slots)) => &[Balance::Gold(Subject::Bosstiary)],
        (Subject::Bestiary, _) => &[Balance::Gold(Subject::Bestiary), Balance::Charms],
        (Subject::Charms, _) => &[
            Balance::Gold(Subject::Charms),
            Balance::Charms,
            Balance::Echoes,
        ],
        (Subject::Character, _) => &[
            Balance::Gold(Subject::Character),
            Balance::Charms,
            Balance::Echoes,
        ],
        (Subject::Items | Subject::MagicalArchive | Subject::Bosstiary, _) => &[],
    }
}

/// Opens the Cyclopedia window for a tab. `layer` names the tab's own window layer; `boss` is
/// the open page of the Bosstiary tab, which has two icons in the row.
pub fn frame(
    commands: &mut Commands,
    skins: &Skins,
    layer: &'static str,
    generation: u64,
    (from, boss): (Subject, Option<BossTab>),
) -> Frame {
    let overlay = commands
        .spawn((
            GameModal,
            WindowLayer(layer),
            GlobalZIndex(165),
            TabGroup {
                order: 2,
                modal: true,
            },
            sheet::styled(
                "cyclopedia.overlay",
                Node {
                    position_type: PositionType::Absolute,
                    width: percent(100.),
                    height: percent(100.),
                    align_items: AlignItems::Center,
                    justify_content: JustifyContent::Center,
                    ..default()
                },
            ),
        ))
        .id();
    panel(commands, skins, overlay, generation, (from, boss))
}

/// The window without its overlay, for a tab that shares one with another window.
pub fn panel(
    commands: &mut Commands,
    skins: &Skins,
    overlay: Entity,
    generation: u64,
    (from, boss): (Subject, Option<BossTab>),
) -> Frame {
    let panel = commands
        .spawn((
            DraggableDialog,
            Name::new("cyclopedia.window"),
            super::dialog::dialog_frame(skins.frame.clone()),
            window(
                "cyclopedia",
                Node {
                    max_width: percent(96.),
                    max_height: percent(94.),
                    padding: px(16.).all().with_top(px(29.)),
                    flex_direction: FlexDirection::Column,
                    ..default()
                },
            ),
            ChildOf(overlay),
        ))
        .id();
    source::dialog_caption(commands, panel, "Cyclopedia", skins.font.clone());
    let strip = commands
        .spawn((
            sheet::styled(
                "cyclopedia.strip",
                Node {
                    width: percent(100.),
                    height: px(super::otui::CYCLO_STRIP_H),
                    flex_shrink: 0.,
                    align_items: AlignItems::Center,
                    ..default()
                },
            ),
            BorderColor {
                top: Color::BLACK,
                left: Color::BLACK,
                right: Color::srgb_u8(116, 116, 116),
                bottom: Color::srgb_u8(116, 116, 116),
            },
            sheet::background("cyclopedia.strip"),
            ChildOf(panel),
        ))
        .id();
    tab_icons(commands, skins, strip, generation, from, boss);
    let body = commands
        .spawn((
            sheet::styled(
                "cyclopedia.body",
                Node {
                    width: percent(100.),
                    flex_grow: 1.,
                    flex_basis: px(0.),
                    min_height: px(0.),
                    flex_direction: FlexDirection::Column,
                    ..default()
                },
            ),
            ChildOf(panel),
        ))
        .id();
    let footer = foot(commands, skins, panel, generation, (from, boss));
    Frame {
        overlay,
        panel,
        body,
        footer,
    }
}

fn foot(
    commands: &mut Commands,
    skins: &Skins,
    panel: Entity,
    generation: u64,
    (from, boss): (Subject, Option<BossTab>),
) -> Entity {
    commands.spawn((
        sheet::styled(
            "cyclopedia.groove",
            Node {
                width: percent(100.),
                flex_shrink: 0.,
                margin: px(0.).all().with_top(px(5.)).with_bottom(px(10.)),
                ..default()
            },
        ),
        BorderColor {
            top: Color::srgb_u8(27, 27, 27),
            bottom: Color::srgb_u8(116, 116, 116),
            ..BorderColor::all(Color::NONE)
        },
        crate::bevy_shell::local_art::skin::Dress::Groove,
        ChildOf(panel),
    ));
    let row = commands
        .spawn((
            sheet::styled(
                "cyclopedia.footer",
                Node {
                    width: percent(100.),
                    flex_shrink: 0.,
                    align_items: AlignItems::Center,
                    ..default()
                },
            ),
            ChildOf(panel),
        ))
        .id();
    for balance in balances_of(from, boss) {
        balance_box(commands, skins, row, *balance);
    }
    let left = commands
        .spawn((
            sheet::styled(
                "cyclopedia.footer.left",
                Node {
                    flex_grow: 1.,
                    min_width: px(0.),
                    align_items: AlignItems::Center,
                    ..default()
                },
            ),
            ChildOf(row),
        ))
        .id();
    spawn_back(commands, skins, row, generation, from);
    let close = commands
        .spawn((
            source::button(skins.buttons.clone(), FOOT_BUTTON),
            Close { generation, from },
            ChildOf(row),
        ))
        .observe(closed)
        .id();
    fit_caption(commands, close);
    commands.spawn((
        source::button_caption(
            if current() == Language::Pl {
                "Zamknij"
            } else {
                oteryn_client_ui::localization::tr("Close")
            },
            skins.font.clone(),
        ),
        ChildOf(close),
    ));
    left
}

/// The picture of a charm currency.
fn points(file: &'static str) -> Picture {
    Picture::Local(
        LocalPicture::whole(file, 12, 12),
        Box::new(Picture::Art("cyclo-charms", "")),
    )
}

fn balance_box(commands: &mut Commands, skins: &Skins, row: Entity, balance: Balance) {
    let (icon, hint) = match balance {
        Balance::Gold(_) => (
            Picture::Item {
                appearance: GOLD_COIN,
                count: 1,
            },
            "",
        ),
        Balance::Charms => (points("images/charm-points.png"), "Charm points"),
        Balance::Echoes => (
            points("images/minor-charm-echoes.png"),
            "Minor Charm echoes\nEarned by unlocking or upgrading major charm and promotion your character",
        ),
    };
    let area = commands
        .spawn((
            sheet::styled(
                "cyclopedia.balance",
                Node {
                    display: Display::None,
                    flex_shrink: 0.,
                    justify_content: JustifyContent::FlexEnd,
                    align_items: AlignItems::Center,
                    ..default()
                },
            ),
            source::frame(skins.inset.clone(), [1.; 4]),
            bevy::picking::hover::Hovered::default(),
            ChildOf(row),
        ))
        .id();
    if !hint.is_empty() {
        commands.entity(area).try_insert(HoverText(hint.into()));
    }
    commands
        .spawn((
            balance,
            source::text("", source::font(skins.font.clone(), false)),
            ChildOf(area),
        ))
        .try_insert(TextColor(Color::srgb_u8(189, 189, 189)));
    picture(commands, skins, area, &icon, 14.);
}

fn closed(
    event: On<Activate>,
    buttons: Query<&Close>,
    guard: WindowAccess,
    mut owner: NonSendMut<HostOwner>,
    mut houses: Option<ResMut<HouseWindow>>,
) {
    if let Ok(close) = buttons.get(event.entity)
        && guard.allows(event.entity)
        && owner.phase == Phase::Playing
        && owner.generation() == close.generation
        && !owner.input_locked()
    {
        close_tab(&mut owner, houses.as_deref_mut(), close.from);
    }
}

/// Escape closes the front Cyclopedia window, as `onEscape` of `game_cyclopedia.otui` does. The
/// Bosstiary pages are the only tabs without a keyboard of their own.
pub fn escape(
    keys: Option<Res<ButtonInput<KeyCode>>>,
    buttons: Query<(Entity, &Close)>,
    guard: WindowAccess,
    mut owner: NonSendMut<HostOwner>,
) {
    if !keys.is_some_and(|keys| keys.just_pressed(KeyCode::Escape))
        || owner.phase != Phase::Playing
        || owner.input_locked()
    {
        return;
    }
    let open = buttons.iter().any(|(button, close)| {
        close.from == Subject::Bosstiary
            && close.generation == owner.generation()
            && guard.allows(button)
    });
    if open {
        close_tab(&mut owner, None, Subject::Bosstiary);
    }
}

/// `comma_value` of corelib: groups of three digits.
pub fn comma(value: u64) -> String {
    let digits = value.to_string();
    let mut text = String::with_capacity(digits.len() + digits.len() / 3);
    for (index, digit) in digits.chars().enumerate() {
        if index > 0 && (digits.len() - index).is_multiple_of(3) {
            text.push(',');
        }
        text.push(digit);
    }
    text
}

/// The carried and banked gold, once the server has told it.
pub(super) fn known_gold(play: &ActivePlay) -> Option<u64> {
    let counted = play.link.market_panel().funds.or_else(|| {
        let balances = play.link.npc_shop_panel().live.balances?;
        Some((balances.carried_gold, balances.bank_gold))
    });
    counted.map(|(carried, bank)| carried.saturating_add(bank))
}

/// Whether the known gold covers a price. While it is unknown the server decides.
pub(super) fn covers(gold: Option<u64>, price: u64) -> bool {
    gold.is_none_or(|gold| gold >= price)
}

/// The gold the footer showed last, kept while a newer answer is on its way.
#[derive(Default)]
pub struct Purse {
    generation: u64,
    page: Option<Subject>,
    gold: Option<u64>,
}

/// Fills the footer. The gold is asked for whenever a tab that shows it opens.
pub fn balances(
    owner: NonSend<HostOwner>,
    mut labels: Query<(&Balance, &ChildOf, &mut Text)>,
    mut boxes: Query<&mut Node>,
    mut purse: Local<Purse>,
) {
    let page = labels.iter().find_map(|(balance, ..)| match balance {
        Balance::Gold(from) => Some(*from),
        _ => None,
    });
    if purse.generation != owner.generation() {
        *purse = Purse {
            generation: owner.generation(),
            ..default()
        };
    }
    let opened = page.is_some() && purse.page != page;
    purse.page = page;
    let Some(play) = owner.play.as_ref().filter(|_| page.is_some()) else {
        return;
    };
    let shop = play.link.npc_shop_panel().live;
    if opened && shop.resources_selected {
        play.link.market_request_funds();
    }
    if let Some((carried, bank)) = play.link.market_panel().funds {
        purse.gold = Some(carried.saturating_add(bank));
    } else if purse.gold.is_none() {
        purse.gold = shop
            .balances
            .map(|balances| balances.carried_gold.saturating_add(balances.bank_gold));
    }
    let charms = play.link.charm_progression_panel().reply;
    for (balance, area, mut text) in &mut labels {
        let value = match balance {
            Balance::Gold(_) => purse.gold,
            Balance::Charms => charms
                .as_ref()
                .map(|reply| u64::from(reply.charms.charm_points_available)),
            Balance::Echoes => charms
                .as_ref()
                .map(|reply| u64::from(reply.charms.minor_charm_echoes_available)),
        };
        let wanted = value.map(comma).unwrap_or_default();
        if text.0 != wanted {
            text.0 = wanted;
        }
        let display = if value.is_some() {
            Display::Flex
        } else {
            Display::None
        };
        if let Ok(mut node) = boxes.get_mut(area.parent())
            && node.display != display
        {
            node.display = display;
        }
    }
}
