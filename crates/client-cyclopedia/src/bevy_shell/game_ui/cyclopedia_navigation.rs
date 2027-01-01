use super::otui;
use crate::bevy_shell::owner::BossTab;
use crate::bevy_shell::ui::sheet;
// Shared subject selector for the live Cyclopedia windows.
use super::{
    feature_dialogs::houses::HouseWindow,
    modal::ModalGuard,
    parts::{self, HoverText, LocalPicture, Picture},
};
use crate::bevy_shell::{
    owner::{HostOwner, Phase},
    ui::{Control, Skins, toolbar::open_toolbar},
};
use bevy::{prelude::*, ui::InteractionDisabled, ui_widgets::Activate};
use oteryn_client_ui::localization::{Language, current, translate};
use oteryn_client_ui_bevy as source;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Subject {
    Charms,
    Bestiary,
    Bosstiary,
    Character,
    Houses,
    Items,
    MagicalArchive,
    Map,
}
#[derive(Component, Clone, Copy, PartialEq, Eq)]
pub enum Destination {
    Open(Subject),
    Back,
}
impl Destination {
    #[cfg(any(test, feature = "test-support"))]
    const ALL: [Self; 9] = [
        Self::Back,
        Self::Open(Subject::Charms),
        Self::Open(Subject::Bestiary),
        Self::Open(Subject::Bosstiary),
        Self::Open(Subject::Character),
        Self::Open(Subject::Houses),
        Self::Open(Subject::Items),
        Self::Open(Subject::MagicalArchive),
        Self::Open(Subject::Map),
    ];

    fn caption(self, language: Language) -> &'static str {
        let (en, pl) = match self {
            Self::Back => ("Back", "Wstecz"),
            Self::Open(Subject::Charms) => ("Charms", "Amulety"),
            Self::Open(Subject::Bestiary) => ("Bestiary", "Bestiariusz"),
            Self::Open(Subject::Bosstiary) => ("Bosstiary", "Księga bossów"),
            Self::Open(Subject::Character) => ("Character", "Postać"),
            Self::Open(Subject::Houses) => ("Houses", "Domy"),
            Self::Open(Subject::Items) => ("Items", "Przedmioty"),
            Self::Open(Subject::MagicalArchive) => ("Magical Archive", "Archiwum magii"),
            Self::Open(Subject::Map) => ("Map", "Mapa"),
        };
        if language == Language::Pl {
            pl
        } else {
            translate(language, en)
        }
    }
}

#[derive(Component)]
pub struct SubjectButton {
    generation: u64,
    pub from: Subject,
    pub to: Destination,
}
#[derive(Resource, Default)]
pub struct History {
    generation: u64,
    current: Option<Subject>,
    /// The left tabs, and the page of the boss window that was open there.
    previous: Vec<(Subject, BossTab)>,
}
impl History {
    pub(super) fn visit(&mut self, generation: u64, from: (Subject, BossTab), to: Subject) {
        if self.current != Some(from.0) || self.generation != generation {
            self.previous.clear();
        }
        self.generation = generation;
        self.current = Some(to);
        if self.previous.len() == 64 {
            self.previous.remove(0);
        }
        self.previous.push(from);
    }
}
#[derive(Component)]
struct BossRoute(BossTab);
#[derive(Resource, Default)]
pub struct CharmPage(pub bool);

// A single tiled skin per window. Keep the existing frame if the package has no sidebar art.
pub(super) fn skin_window(commands: &mut Commands, parent: Entity) {
    commands.queue(move |world: &mut World| {
        let Some(assets) = world.get_resource::<AssetServer>() else {
            return;
        };
        let Some(image) = super::viewport::sidebar_texture(
            assets,
            world.get_resource::<crate::bevy_shell::ui::OptionalArt>(),
        ) else {
            return;
        };
        if let Ok(mut window) = world.get_entity_mut(parent) {
            window.remove::<source::Frame>();
            window.insert((
                BackgroundColor(Color::srgb_u8(72, 72, 72)),
                ImageNode {
                    visual_box: bevy::ui::VisualBox::BorderBox,
                    image,
                    rect: Some(Rect::new(4., 19., 100., 111.)),
                    image_mode: NodeImageMode::Tiled {
                        tile_x: true,
                        tile_y: true,
                        stretch_value: 1.,
                    },
                    ..default()
                },
                BorderColor {
                    top: Color::srgb_u8(120, 120, 120),
                    left: Color::srgb_u8(108, 108, 108),
                    right: Color::srgb_u8(27, 27, 27),
                    bottom: Color::srgb_u8(27, 27, 27),
                },
            ));
            if let Some(mut node) = window.get_mut::<Node>() {
                // The border takes its place from the padding, so the contents stay where they were.
                let edge = 2.;
                node.border = UiRect::all(px(edge));
                let less = |side: Val| match side {
                    Val::Px(value) => px((value - edge).max(0.)),
                    other => other,
                };
                node.padding = UiRect {
                    left: less(node.padding.left),
                    right: less(node.padding.right),
                    top: less(node.padding.top),
                    bottom: less(node.padding.bottom),
                };
            }
        }
    });
}
#[allow(clippy::too_many_arguments)] // One observer routes every Cyclopedia subject to its own page state.
fn activate(
    event: On<Activate>,
    buttons: Query<&SubjectButton>,
    routes: Query<&BossRoute>,
    mut charms: Option<ResMut<CharmPage>>,
    guard: ModalGuard,
    mut owner: NonSendMut<HostOwner>,
    history: Option<ResMut<History>>,
    mut houses: Option<ResMut<HouseWindow>>,
) {
    let (Ok(button), Some(mut history)) = (buttons.get(event.entity), history) else {
        return;
    };
    let Some(play) = &owner.play else { return };
    if owner.phase != Phase::Playing
        || owner.generation() != button.generation
        || owner.input_locked()
        || play.view.gameplay_input_blocked(&play.link)
        || !guard.allows(event.entity)
    {
        return;
    }
    if !button.from.is_open(&owner, houses.as_deref()) {
        return;
    }
    let left = (button.from, owner.boss_tab);
    let (to, boss_page) = match button.to {
        Destination::Open(to) => (to, routes.get(event.entity).ok().map(|route| route.0)),
        Destination::Back
            if history.generation == button.generation && history.current == Some(button.from) =>
        {
            let Some((to, page)) = history.previous.last() else {
                return;
            };
            (*to, Some(*page))
        }
        Destination::Back => return,
    };
    if to == Subject::Houses && houses.is_none() {
        return;
    }
    let book = |s| matches!(s, Subject::Charms | Subject::Bestiary);
    if let Some(page) = charms.as_mut() {
        page.0 = to == Subject::Charms;
    }
    let same_book = book(button.from) && book(to);
    // The pages of the boss window share one window, as Charms and the Bestiary do.
    let same_boss = button.from == Subject::Bosstiary && to == Subject::Bosstiary;
    if !same_book && !same_boss {
        close_tab(&mut owner, houses.as_deref_mut(), button.from);
    }
    let Some(play) = &owner.play else { return };
    match to {
        Subject::Items => play.link.item_catalogue_open(),
        Subject::Character => {
            if !play.link.cyclopedia_character_panel().open {
                open_toolbar(&mut owner, Control::Shortcut("cyclopedia"));
            }
        }
        Subject::Bestiary | Subject::Charms => {
            if !same_book {
                play.link.charm_progression_open()
            }
        }
        Subject::MagicalArchive => super::open_spells(&mut owner),
        Subject::Map => play.link.cyclopedia_atlas_open(),
        Subject::Houses => {
            if let Some(h) = houses.as_mut() {
                h.navigate(true, button.generation)
            }
        }
        Subject::Bosstiary => {
            let closed = !owner.settings.preferences.panel_visible("bosstiary");
            if closed {
                open_toolbar(&mut owner, Control::Panel("bosstiary"));
            }
            if (closed || same_boss)
                && let Some(page) = boss_page
            {
                super::bosstiary::show_tab(&mut owner, page);
            }
        }
    }
    if button.to == Destination::Back {
        history.previous.pop();
        history.current = Some(to);
    } else {
        history.visit(button.generation, left, to);
    }
}

/// Closes the open tab, as the footer's Close button and a change of the tab do.
pub(super) fn close_tab(owner: &mut HostOwner, houses: Option<&mut HouseWindow>, from: Subject) {
    let generation = owner.generation();
    let Some(play) = &owner.play else { return };
    match from {
        Subject::Character => {
            play.link
                .window_toggle("0199-cyclopedia-character-open", &[]);
        }
        Subject::Items => play.link.item_catalogue_set_open(false),
        Subject::Bestiary | Subject::Charms => play.link.bestiary_close(),
        Subject::MagicalArchive => play.link.spellbook_set_open(false),
        Subject::Map => play.link.cyclopedia_atlas_close(),
        Subject::Bosstiary => {
            open_toolbar(owner, Control::Panel("bosstiary"));
        }
        Subject::Houses => {
            if let Some(houses) = houses {
                houses.navigate(false, generation);
                play.link.cancel_house_ownership_open_read();
            }
        }
    }
}

impl Subject {
    fn is_open(self, owner: &HostOwner, houses: Option<&HouseWindow>) -> bool {
        let Some(play) = &owner.play else {
            return false;
        };
        match self {
            Subject::Character => play.link.cyclopedia_character_panel().open,
            Subject::Items => play.link.inspection_panel().catalogue_open,
            Subject::Bestiary | Subject::Charms => play.link.charm_progression_panel().open,
            Subject::MagicalArchive => play.link.spellbook_window_open(),
            Subject::Map => play.link.cyclopedia_atlas_panel().is_some(),
            Subject::Bosstiary => owner.settings.preferences.panel_visible("bosstiary"),
            Subject::Houses => houses
                .as_ref()
                .is_some_and(|h| h.is_open(owner.generation())),
        }
    }
}
#[allow(clippy::too_many_arguments)] // The tabs, their buttons and the history live apart.
pub fn update_history(
    mut owner: NonSendMut<HostOwner>,
    mut houses: Option<ResMut<HouseWindow>>,
    mut history: ResMut<History>,
    mut charms: Option<ResMut<CharmPage>>,
    buttons: Query<(Entity, &SubjectButton, Has<InteractionDisabled>)>,
    mut commands: Commands,
    mut captions: Query<(&Destination, &mut Text)>,
    mut previous_language: Local<Option<Language>>,
    mut shown: Local<Vec<Subject>>,
) {
    // One window shows one tab: a tab opened from outside it replaces the open one.
    let tabs = [
        Subject::Character,
        Subject::Items,
        Subject::Bestiary,
        Subject::MagicalArchive,
        Subject::Map,
        Subject::Houses,
        Subject::Bosstiary,
    ];
    shown.retain(|tab| tab.is_open(&owner, houses.as_deref()));
    if let Some(opened) = tabs
        .into_iter()
        .find(|tab| !shown.contains(tab) && tab.is_open(&owner, houses.as_deref()))
    {
        for old in shown.drain(..) {
            let page = owner.boss_tab;
            close_tab(&mut owner, houses.as_deref_mut(), old);
            let old = if old == Subject::Bestiary && charms.as_ref().is_some_and(|page| page.0) {
                Subject::Charms
            } else {
                old
            };
            history.visit(owner.generation(), (old, page), opened);
        }
        shown.push(opened);
    }
    if let Some(page) = charms.as_mut()
        && page.0
        && !Subject::Charms.is_open(&owner, houses.as_deref())
    {
        page.0 = false;
    }
    // Changing language does not necessarily rebuild an open Cyclopedia window.
    let language = current();
    if *previous_language != Some(language) {
        for (destination, mut text) in &mut captions {
            let caption = destination.caption(language);
            if text.0 != caption {
                *text = Text::new(caption);
            }
        }
        *previous_language = Some(language);
    }
    if history.generation != owner.generation()
        || history
            .current
            .is_some_and(|s| !s.is_open(&owner, houses.as_deref()))
    {
        *history = History::default();
    }
    for (entity, button, disabled) in &buttons {
        if button.to == Destination::Back {
            let empty = history.current != Some(button.from) || history.previous.is_empty();
            if empty && !disabled {
                commands.entity(entity).try_insert(InteractionDisabled);
            } else if !empty && disabled {
                commands.entity(entity).try_remove::<InteractionDisabled>();
            }
        }
    }
}

#[cfg(test)]
#[test]
fn shared_navigation_has_polish_captions_for_every_destination() {
    assert_eq!(
        Destination::ALL.map(|to| to.caption(Language::Pl)),
        [
            "Wstecz",
            "Amulety",
            "Bestiariusz",
            "Księga bossów",
            "Postać",
            "Domy",
            "Przedmioty",
            "Archiwum magii",
            "Mapa"
        ]
    );
    assert_eq!(
        Destination::Open(Subject::MagicalArchive).caption(Language::En),
        "Magical Archive"
    );
}
#[derive(Clone, Copy)]
pub enum Hint {
    Page(Destination),
    Local(&'static str, &'static str),
}
impl Hint {
    fn caption(self, language: Language) -> &'static str {
        match self {
            Self::Page(to) => to.caption(language),
            Self::Local(en, pl) => {
                if language == Language::Pl {
                    pl
                } else {
                    translate(language, en)
                }
            }
        }
    }
}

// Preserve native activation and the shared navigation history in the icon strip.
#[derive(Component)]
pub(super) struct StripIcon {
    selected: bool,
}
/// The name of the open tab in its icon.
#[derive(Component)]
pub(super) struct StripLabel(Hint);

/// The tab's picture in the player's own folder.
fn own_picture(key: &str) -> Option<LocalPicture> {
    let (file, width, height) = match key {
        "cyclo-items" => ("images/icon-cyclopedia-iteminfo.png", 32, 32),
        "cyclo-bestiary" => ("images/icon-cyclopedia-monsterinfo.png", 32, 32),
        "cyclo-charms" => ("images/icon-cyclopedia-monsterbonusinfo.png", 32, 32),
        "cyclo-magic" => ("images/icon-cyclopedia-magicalarchive.png", 32, 32),
        "cyclo-map" => ("images/icon-cyclopedia-map.png", 31, 30),
        "cyclo-houses" => ("images/icon-cyclopedia-houses.png", 23, 29),
        "cyclo-character" => ("images/icon-cyclopedia-characterinfo.png", 31, 28),
        "cyclo-bosstiary" => ("images/icon-cyclopedia-bosstiary.png", 32, 32),
        "cyclo-slots" => ("images/icon-cyclopedia-bossslots.png", 32, 32),
        _ => return None,
    };
    Some(LocalPicture::whole(file, width, height))
}

pub(super) fn strip_icon(
    commands: &mut Commands,
    parent: Entity,
    skin: &Skins,
    key: &'static str,
    short: &'static str,
    to: Hint,
    selected: bool,
) -> Entity {
    let cell = commands
        .spawn((
            ChildOf(parent),
            StripIcon { selected },
            bevy::picking::hover::Hovered::default(),
            bevy::ui_widgets::Button,
            bevy::input_focus::tab_navigation::TabIndex(0),
            sheet::styled(
                "cyclopedia.strip.tab",
                Node {
                    width: px(if selected {
                        otui::CYCLO_SELECTED
                    } else {
                        otui::CYCLO_CELL_W
                    }),
                    height: px(otui::CYCLO_CELL_H),
                    align_items: AlignItems::Center,
                    justify_content: JustifyContent::Center,
                    flex_shrink: 0.,
                    ..default()
                },
            ),
            BorderColor::all(Color::srgb_u8(33, 33, 33)),
            BackgroundColor(Color::srgb_u8(65, 65, 65)),
        ))
        .id();
    let glyph = Picture::Art(key, short);
    let glyph = match own_picture(key) {
        Some(own) => Picture::Local(own, Box::new(glyph)),
        None => glyph,
    };
    let glyph = parts::picture(commands, skin, cell, &glyph, otui::CYCLO_GLYPH_W);
    parts::local_size(commands, glyph, otui::CYCLO_CELL_W - 2.);
    if selected {
        commands
            .spawn((
                ChildOf(cell),
                StripLabel(to),
                source::text(
                    to.caption(current()),
                    source::font(skin.font.clone(), false),
                ),
                sheet::styled(
                    "cyclopedia.strip.label",
                    Node {
                        overflow: Overflow::clip(),
                        ..default()
                    },
                ),
            ))
            .try_insert(TextColor(Color::srgb_u8(251, 218, 141)));
    }
    cell
}
/// The nine tab icons in OTClient's order; the open tab is wide and shows its name.
pub(super) fn tab_icons(
    commands: &mut Commands,
    skin: &Skins,
    parent: Entity,
    generation: u64,
    from: Subject,
    boss: Option<BossTab>,
) {
    use Subject::*;
    // The local encounter action follows the nine source tabs.
    for id in otui::CYCLO_ROUTES
        .into_iter()
        .chain(boss.map(|_| "encounter"))
    {
        let (subject, key, short) = match id {
            "items" => (Items, "cyclo-items", "It"),
            "bestiary" => (Bestiary, "cyclo-bestiary", "Be"),
            "charms" => (Charms, "cyclo-charms", "Am"),
            "magicalArchives" => (MagicalArchive, "cyclo-magic", "Ma"),
            "map" => (Map, "cyclo-map", "M"),
            "houses" => (Houses, "cyclo-houses", "H"),
            "character" => (Character, "cyclo-character", "Ch"),
            "bosstiary" | "bossSlot" | "encounter" => {
                let (tab, key, short, hint) = BOSS_LINKS[match id {
                    "bosstiary" => 0,
                    "bossSlot" => 2,
                    _ => 1,
                }];
                let button =
                    strip_icon(commands, parent, skin, key, short, hint, boss == Some(tab));
                commands
                    .entity(button)
                    .try_insert(HoverText(hint.caption(current()).into()));
                if boss.is_some() {
                    super::bosstiary::bind_tab(commands, button, generation, tab);
                } else {
                    commands
                        .entity(button)
                        .try_insert((
                            BossRoute(tab),
                            SubjectButton {
                                generation,
                                from,
                                to: Destination::Open(Bosstiary),
                            },
                        ))
                        .observe(activate);
                }
                continue;
            }
            _ => unreachable!("route validated by OTUI compiler"),
        };
        let to = Destination::Open(subject);
        let button = strip_icon(
            commands,
            parent,
            skin,
            key,
            short,
            Hint::Page(to),
            from == subject,
        );
        commands
            .entity(button)
            .try_insert(HoverText(to.caption(current()).into()));
        if from == subject {
            commands
                .entity(button)
                .remove::<bevy::input_focus::tab_navigation::TabIndex>();
        } else {
            commands
                .entity(button)
                .try_insert(SubjectButton {
                    generation,
                    from,
                    to,
                })
                .observe(activate);
        }
    }
}

/// The width of Back and Close, unless the caption needs more.
pub(super) const FOOT_BUTTON: f32 = 43.;

/// Lets a footer button grow with a longer caption.
pub(super) fn fit_caption(commands: &mut Commands, button: Entity) {
    commands
        .entity(button)
        .entry::<Node>()
        .and_modify(|mut node| {
            node.min_width = node.width;
            node.width = Val::Auto;
            node.padding.left = px(5.);
            node.padding.right = px(5.);
        });
}

/// The Back button; it is disabled while no tab was left in this window.
pub(super) fn spawn_back(
    commands: &mut Commands,
    skin: &Skins,
    parent: Entity,
    generation: u64,
    from: Subject,
) -> Entity {
    let back = commands
        .spawn((
            ChildOf(parent),
            source::button(skin.buttons.clone(), FOOT_BUTTON),
            InteractionDisabled,
            SubjectButton {
                generation,
                from,
                to: Destination::Back,
            },
        ))
        .observe(activate)
        .id();
    fit_caption(commands, back);
    commands.spawn((
        ChildOf(back),
        Destination::Back,
        source::button_caption(Destination::Back.caption(current()), skin.font.clone()),
    ));
    back
}
/// Navigation strip icons with their interaction state.
type StripIcons<'w, 's> = Query<
    'w,
    's,
    (
        &'static StripIcon,
        &'static bevy::picking::hover::Hovered,
        Has<bevy::ui::Pressed>,
        &'static mut BorderColor,
        &'static mut BackgroundColor,
    ),
>;

/// Lights the icons under the mouse and keeps the name of the open tab in the chosen language.
pub(super) fn strip_feedback(mut icons: StripIcons, mut labels: Query<(&StripLabel, &mut Text)>) {
    for (icon, over, down, mut edge, mut bg) in &mut icons {
        let shade = if down {
            32
        } else if over.get() {
            94
        } else if icon.selected {
            48
        } else {
            65
        };
        bg.set_if_neq(BackgroundColor(Color::srgb_u8(shade, shade, shade)));
        edge.set_if_neq(BorderColor::all(if icon.selected {
            Color::srgb_u8(202, 167, 90)
        } else if over.get() {
            Color::srgb_u8(164, 164, 164)
        } else {
            Color::srgb_u8(33, 33, 33)
        }));
    }
    for (label, mut text) in &mut labels {
        let caption = label.0.caption(current());
        if text.0 != caption {
            *text = Text::new(caption);
        }
    }
}

pub(super) const BOSS_LINKS: [(BossTab, &str, &str, Hint); 3] = [
    (
        BossTab::Catalogue,
        "cyclo-bosstiary",
        "Bo",
        Hint::Local("Bosstiary", "Księga bossów"),
    ),
    (
        BossTab::Encounter,
        "cyclo-encounter",
        "At",
        Hint::Local("Encounter", "Walka"),
    ),
    (
        BossTab::Slots,
        "cyclo-slots",
        "Sl",
        Hint::Local("Boss slots", "Sloty bossów"),
    ),
];
