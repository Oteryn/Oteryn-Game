//! The Tibia Global popup menu: anchored at the cursor, sized to its entries, kept inside the
//! window. A press outside closes it through the scrim's observer; there is no Cancel.
use crate::bevy_shell::ui::sheet;
use bevy::{
    ecs::{message::MessageCursor, system::SystemParam},
    picking::{
        hover::Hovered,
        pointer::{PointerAction, PointerInput},
    },
    prelude::*,
    ui::InteractionDisabled,
};
use oteryn_client_ui_bevy as source;

// Tibia Global PopupMenu QML: entry height 16, spacing 3, shortcut at least 40 px after the label.
pub const ENTRY_HEIGHT: f32 = 16.;
pub const ENTRY_SPACING: f32 = 3.;
pub(in crate::bevy_shell) const SHORTCUT_GAP: f32 = 40.;
const PADDING: f32 = 4.;
const CHECK_SIZE: f32 = 12.;
/// OTClient's `$disabled` caption is a grey below the white of a usable entry.
pub(in crate::bevy_shell) const DISABLED: Color = Color::srgb_u8(112, 112, 112);

/// One row of a popup menu.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Item {
    Entry {
        label: String,
        /// The modifier of the default control scheme that runs this entry by click.
        shortcut: Option<&'static str>,
        /// `Some` for a checkable entry.
        checked: Option<bool>,
    },
    Separator,
}
impl Item {
    pub fn entry(label: impl Into<String>) -> Self {
        Self::Entry {
            label: label.into(),
            shortcut: None,
            checked: None,
        }
    }
    pub fn shortcut(label: impl Into<String>, shortcut: &'static str) -> Self {
        Self::Entry {
            label: label.into(),
            shortcut: Some(shortcut),
            checked: None,
        }
    }
    pub fn check(label: impl Into<String>, checked: bool) -> Self {
        Self::Entry {
            label: label.into(),
            shortcut: None,
            checked: Some(checked),
        }
    }
}

/// Localise only the fixed captions of game actions, never a player's name
/// or a menu supplied by another widget. Keep the action and shortcut intact.
pub fn context_caption(en: &'static str, pl: &'static str) -> &'static str {
    use oteryn_client_ui::localization::{Language, current, tr};
    if current() == Language::Pl {
        pl
    } else {
        tr(en)
    }
}

impl Item {
    /// Keeps the click hint that the control scheme gives: none in Classic, where Ctrl and a click
    /// open the menu, and no Look in the smart left click scheme.
    pub fn hint_for(&mut self, scheme: crate::play::MouseScheme) {
        use crate::play::MouseScheme;
        if let Self::Entry { shortcut, .. } = self
            && (scheme == MouseScheme::Classic
                || (scheme == MouseScheme::LeftSmart && *shortcut == Some("Shift")))
        {
            *shortcut = None;
        }
    }

    pub fn context_row(&self) -> Self {
        let Self::Entry {
            label,
            shortcut,
            checked,
        } = self
        else {
            return Self::Separator;
        };
        let translated = match label.as_str() {
            "Manage Containers" => context_caption("Manage Containers", "Zarządzaj pojemnikami"),
            "Look" => context_caption("Look", "Obejrzyj"),
            "Use" => context_caption("Use", "Użyj"),
            "Use with ..." => context_caption("Use with ...", "Użyj na…"),
            "Use rune ..." => context_caption("Use rune ...", "Użyj runy…"),
            "Open" => context_caption("Open", "Otwórz"),
            "Open in New Window" => context_caption("Open in New Window", "Otwórz w nowym oknie"),
            "Move up" => context_caption("Move up", "Przenieś poziom wyżej"),
            "Write ..." => context_caption("Write ...", "Napisz…"),
            "Timed item ..." => context_caption("Timed item ...", "Przedmiot czasowy…"),
            "Quick Loot" => context_caption("Quick Loot", "Szybkie zbieranie"),
            "Remove from Loot List" => {
                context_caption("Remove from Loot List", "Usuń z listy łupów")
            }
            "Add to Loot List" => context_caption("Add to Loot List", "Dodaj do listy łupów"),
            "Stow" => context_caption("Stow", "Odłóż do magazynu"),
            "Stow all items of this type" => {
                context_caption("Stow all items of this type", "Odłóż wszystkie tego typu")
            }
            "Stow container's content" => {
                context_caption("Stow container's content", "Odłóż zawartość pojemnika")
            }
            "Cyclopedia" => context_caption("Cyclopedia", "Cyklopedia"),
            "Weapon Proficiency" => context_caption("Weapon Proficiency", "Biegłość w broni"),
            "Rotate" => context_caption("Rotate", "Obróć"),
            "Stop Attack" => context_caption("Stop Attack", "Przerwij atak"),
            "Attack" => context_caption("Attack", "Atakuj"),
            "Follow" => context_caption("Follow", "Podążaj"),
            "Stop Follow" => context_caption("Stop Follow", "Przestań podążać"),
            "Wrap/Unwrap" => context_caption("Wrap/Unwrap", "Zapakuj lub rozpakuj"),
            "Wrap" => context_caption("Wrap", "Zapakuj"),
            "Unwrap" => context_caption("Unwrap", "Rozpakuj"),
            "Loot corpse" => context_caption("Loot corpse", "Ograb zwłoki"),
            "Prey Dialog" => context_caption("Prey Dialog", "Okno ofiar"),
            "Manage Loot Containers" => {
                context_caption("Manage Loot Containers", "Zarządzaj pojemnikami na łupy")
            }
            "Browse Field" => context_caption("Browse Field", "Przeglądaj pole"),
            "Add marker on this tile" => {
                context_caption("Add marker on this tile", "Dodaj znacznik na polu")
            }
            "Talk" => context_caption("Talk", "Porozmawiaj"),
            "Trade" => context_caption("Trade", "Handluj"),
            "Add to VIP list" => context_caption("Add to VIP list", "Dodaj do listy VIP"),
            "Invite to Party" => context_caption("Invite to Party", "Zaproś do drużyny"),
            "Party" => context_caption("Party", "Drużyna"),
            "Trade with ..." => context_caption("Trade with ...", "Handluj z…"),
            "Inspect" => context_caption("Inspect", "Sprawdź wyposażenie"),
            "Report" => context_caption("Report", "Zgłoś"),
            "Copy Name" => context_caption("Copy Name", "Kopiuj imię"),
            "Invite to private chat" => {
                context_caption("Invite to private chat", "Zaproś na prywatny czat")
            }
            "Exclude from private chat" => {
                context_caption("Exclude from private chat", "Usuń z prywatnego czatu")
            }
            "Customise Character" => context_caption("Customise Character", "Dostosuj postać"),
            "Dismount" => context_caption("Dismount", "Zsiądź z wierzchowca"),
            "Mount" => context_caption("Mount", "Dosiądź wierzchowca"),
            "Leave Party" => context_caption("Leave Party", "Opuść drużynę"),
            "Disable Shared Experience" => context_caption(
                "Disable Shared Experience",
                "Wyłącz dzielenie doświadczenia",
            ),
            "Enable Shared Experience" => {
                context_caption("Enable Shared Experience", "Włącz dzielenie doświadczenia")
            }

            _ => return self.clone(),
        };
        Self::Entry {
            label: translated.into(),
            shortcut: *shortcut,
            checked: *checked,
        }
    }
}

#[test]
fn context_localization_preserves_actions_and_shortcuts() {
    use oteryn_client_ui::localization::{Language, with_language};
    with_language(Language::Pl, || {
        assert_eq!(
            Item::shortcut("Use", "Ctrl").context_row(),
            Item::shortcut("Użyj", "Ctrl")
        );
        assert_eq!(
            Item::entry("Stop Attack").context_row(),
            Item::entry("Przerwij atak")
        );
        assert_eq!(
            Item::entry("Talk").context_row(),
            Item::entry("Porozmawiaj")
        );
        assert_eq!(Item::Separator.context_row(), Item::Separator);
        assert_eq!(
            Item::entry("Message to Attack").context_row(),
            Item::entry("Message to Attack")
        );
    });
}
/// The images a popup draws with.
pub struct Look {
    pub font: Handle<Font>,
    pub frame: Handle<Image>,
    pub checked: Option<Handle<Image>>,
    pub unchecked: Option<Handle<Image>>,
}

/// The menu's frame; `anchor` is the cursor position it opened at, in logical window pixels.
#[derive(Component, Debug)]
pub struct PopupMenu {
    pub anchor: Vec2,
}
/// The full-window layer under the menu that takes the click outside it.
#[derive(Component)]
pub struct PopupScrim;
/// A selectable entry; the index counts entries only, separators excluded.
#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
pub struct PopupEntry(pub usize);
#[derive(Component)]
pub(in crate::bevy_shell) struct PopupShortcut;

/// The spawned menu: its scrim, its frame and one entity per entry in order.
pub struct Popup {
    pub scrim: Entity,
    pub root: Entity,
    pub entries: Vec<Entity>,
}
/// The top-left corner that keeps a menu of `size` opened at `anchor` inside `window`.
pub(in crate::bevy_shell) fn clamp(anchor: Vec2, size: Vec2, window: Vec2) -> Vec2 {
    Vec2::new(
        anchor.x.min(window.x - size.x).max(0.),
        anchor.y.min(window.y - size.y).max(0.),
    )
}

/// Spawns a menu at `anchor` above everything but other popups. The caller attaches its
/// actions to the entry entities and its close observer to the scrim.
pub fn spawn(commands: &mut Commands, look: &Look, anchor: Vec2, items: &[Item]) -> Popup {
    let scrim = commands
        .spawn((
            PopupScrim,
            GlobalZIndex(260),
            sheet::styled(
                "popup.scrim",
                Node {
                    position_type: PositionType::Absolute,
                    width: percent(100.),
                    height: percent(100.),
                    ..default()
                },
            ),
            BackgroundColor(Color::srgba(0., 0., 0., 0.01)),
        ))
        .id();
    let root = commands
        .spawn((
            PopupMenu { anchor },
            // A menu higher than the window scrolls to its last entries.
            bevy::ui_widgets::ScrollArea,
            GlobalZIndex(261),
            source::frame(look.frame.clone(), [PADDING; 4]),
            sheet::styled(
                "popup.menu",
                Node {
                    position_type: PositionType::Absolute,
                    left: px(anchor.x),
                    top: px(anchor.y),
                    max_height: vh(100.),
                    overflow: Overflow::scroll_y(),
                    padding: UiRect::all(px(PADDING)),
                    flex_direction: FlexDirection::Column,
                    row_gap: px(ENTRY_SPACING),
                    ..default()
                },
            ),
            BackgroundColor(Color::srgb_u8(54, 54, 54)),
        ))
        .id();
    let mut entries = Vec::new();
    for item in items {
        match item {
            Item::Separator => {
                let line = commands
                    .spawn((
                        sheet::styled(
                            "popup.separator",
                            Node {
                                width: percent(100.),
                                flex_shrink: 0.,
                                ..default()
                            },
                        ),
                        sheet::background("popup.separator"),
                        crate::bevy_shell::local_art::skin::Dress::Separator,
                    ))
                    .id();
                commands.entity(root).add_child(line);
            }
            Item::Entry {
                label,
                shortcut,
                checked,
            } => {
                let entry = commands
                    .spawn((
                        PopupEntry(entries.len()),
                        bevy::ui_widgets::Button,
                        Hovered::default(),
                        sheet::styled(
                            "popup.entry",
                            Node {
                                height: px(ENTRY_HEIGHT),
                                min_height: px(ENTRY_HEIGHT),
                                flex_direction: FlexDirection::Row,
                                align_items: AlignItems::Center,
                                ..default()
                            },
                        ),
                        BackgroundColor(Color::NONE),
                    ))
                    .id();
                if let Some(checked) = checked {
                    let image = if *checked {
                        look.checked.clone()
                    } else {
                        look.unchecked.clone()
                    };
                    let check = commands
                        .spawn((
                            Pickable::IGNORE,
                            sheet::styled(
                                "popup.check",
                                Node {
                                    width: px(CHECK_SIZE),
                                    height: px(CHECK_SIZE),
                                    flex_shrink: 0.,
                                    ..default()
                                },
                            ),
                        ))
                        .id();
                    match image {
                        Some(image) => {
                            commands.entity(check).insert(ImageNode::new(image));
                        }
                        None => {
                            let mark = commands
                                .spawn((source::text(
                                    if *checked { "x" } else { "" },
                                    source::font(look.font.clone(), false),
                                ),))
                                .id();
                            commands.entity(check).add_child(mark);
                        }
                    }
                    commands.entity(entry).add_child(check);
                    if *checked {
                        commands.entity(entry).try_insert(bevy::ui::Checked);
                    }
                }
                let caption = commands
                    .spawn((
                        source::text(label.as_str(), source::font(look.font.clone(), false)),
                        sheet::styled(
                            "popup.caption",
                            Node {
                                flex_grow: 1.,
                                ..default()
                            },
                        ),
                    ))
                    .id();
                commands.entity(entry).add_child(caption);
                if let Some(shortcut) = shortcut {
                    let hint = commands
                        .spawn((
                            PopupShortcut,
                            source::text(*shortcut, source::font(look.font.clone(), false)),
                            sheet::styled(
                                "popup.shortcut",
                                Node {
                                    margin: UiRect::left(px(SHORTCUT_GAP)),
                                    flex_shrink: 0.,
                                    ..default()
                                },
                            ),
                        ))
                        .id();
                    commands.entity(entry).add_child(hint);
                }
                commands.entity(root).add_child(entry);
                entries.push(entry);
            }
        }
    }
    Popup {
        scrim,
        root,
        entries,
    }
}

/// What lights up while the mouse is over an entry.
pub type EntryLook = (
    &'static Hovered,
    &'static mut BackgroundColor,
    Has<InteractionDisabled>,
    Option<&'static Children>,
);

/// Keeps every open menu inside the window once its size is known, and lights the hovered
/// entry.
pub fn layout(
    windows: Query<&Window>,
    scale: Option<Res<UiScale>>,
    mut menus: Query<(&PopupMenu, &ComputedNode, &mut Node)>,
    mut entries: Query<EntryLook, With<PopupEntry>>,
    mut captions: Query<&mut TextColor>,
) {
    if let Ok(window) = windows.single() {
        let scale = scale.as_deref().map_or(1., |scale| scale.0);
        let bounds = Vec2::new(window.width(), window.height()) / scale;
        for (menu, computed, mut node) in &mut menus {
            let size = computed.size() * computed.inverse_scale_factor;
            let at = clamp(menu.anchor / scale, size, bounds);
            if node.left != px(at.x) {
                node.left = px(at.x);
            }
            if node.top != px(at.y) {
                node.top = px(at.y);
            }
        }
    }
    for (hovered, mut background, disabled, children) in &mut entries {
        if disabled {
            for child in children.into_iter().flatten() {
                if let Ok(mut caption) = captions.get_mut(*child)
                    && caption.0 != DISABLED
                {
                    caption.0 = DISABLED;
                }
            }
        }
        let color = if hovered.get() && !disabled {
            Color::srgb_u8(98, 98, 98)
        } else {
            Color::NONE
        };
        if background.0 != color {
            background.0 = color;
        }
    }
}

/// The place at which a menu opens, in logical window pixels.
#[derive(SystemParam)]
pub struct Pointer<'w, 's> {
    windows: Query<'w, 's, &'static Window>,
    inputs: Option<Res<'w, Messages<PointerInput>>>,
    read: Local<'s, MessageCursor<PointerInput>>,
    pressed: Local<'s, Option<Vec2>>,
}

impl Pointer<'_, '_> {
    /// Remembers the last press; for every frame, also while no menu opens.
    pub fn follow(&mut self) {
        let Some(inputs) = &self.inputs else {
            return;
        };
        for input in self.read.read(inputs) {
            if matches!(input.action, PointerAction::Press(_)) {
                *self.pressed = Some(input.location.position);
            }
        }
    }

    /// The cursor, or the press that asked for the menu when the window knows no cursor: a
    /// finger, or a mouse that left the window since.
    pub fn position(&self) -> Vec2 {
        self.windows.single().map_or(Vec2::ZERO, |window| {
            window
                .cursor_position()
                .or(*self.pressed)
                .unwrap_or_else(|| Vec2::new(window.width(), window.height()) / 2.)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scaled_menu_clamps_in_ui_units() -> Result<(), Box<dyn std::error::Error>> {
        let mut app = App::new();
        app.insert_resource(UiScale(2.)).add_systems(Update, layout);
        app.world_mut().spawn(Window {
            resolution: (1024, 768).into(),
            ..default()
        });
        let root = app
            .world_mut()
            .spawn((
                PopupMenu {
                    anchor: Vec2::new(1000., 100.),
                },
                Node::default(),
                ComputedNode {
                    size: Vec2::new(240., 80.),
                    inverse_scale_factor: 0.5,
                    ..default()
                },
            ))
            .id();
        app.update();
        let node = app.world().get::<Node>(root).ok_or("menu")?;
        assert_eq!((node.left, node.top), (px(392.), px(50.)));
        Ok(())
    }

    #[test]
    fn a_menu_near_the_edges_stays_inside_the_window() {
        let window = Vec2::new(800., 600.);
        let size = Vec2::new(120., 80.);
        assert_eq!(
            clamp(Vec2::new(10., 20.), size, window),
            Vec2::new(10., 20.)
        );
        assert_eq!(
            clamp(Vec2::new(790., 590.), size, window),
            Vec2::new(680., 520.)
        );
        // A menu larger than the window keeps its top-left corner visible.
        assert_eq!(
            clamp(Vec2::new(50., 50.), Vec2::new(900., 700.), window),
            Vec2::ZERO
        );
    }

    #[test]
    fn entries_are_sixteen_high_with_shortcut_after_a_forty_pixel_gap()
    -> Result<(), Box<dyn std::error::Error>> {
        use bevy::ecs::system::RunSystemOnce;
        let mut app = App::new();
        let font = Handle::default();
        let look = Look {
            font,
            frame: Handle::default(),
            checked: None,
            unchecked: None,
        };
        let popup = app
            .world_mut()
            .run_system_once(move |mut commands: Commands| {
                spawn(
                    &mut commands,
                    &look,
                    Vec2::new(5., 6.),
                    &[
                        Item::shortcut("Look", "Shift"),
                        Item::Separator,
                        Item::check("Lock Action Bar", true),
                    ],
                )
            })
            .map_err(|error| format!("popup fixture: {error:?}"))?;
        assert_eq!(popup.entries.len(), 2);
        let world = app.world();
        for entry in &popup.entries {
            let node = world.get::<Node>(*entry);
            assert_eq!(node.map(|node| node.height), Some(px(ENTRY_HEIGHT)));
        }
        let root = world.get::<Node>(popup.root);
        assert_eq!(root.map(|node| node.row_gap), Some(px(ENTRY_SPACING)));
        assert_eq!(root.map(|node| node.left), Some(px(5.)));
        let hints: Vec<_> = world
            .iter_entities()
            .filter(|entity| entity.contains::<PopupShortcut>())
            .filter_map(|entity| entity.get::<Node>().map(|node| node.margin.left))
            .collect();
        assert_eq!(hints, [px(SHORTCUT_GAP)]);
        assert_eq!(
            world.get::<PopupEntry>(popup.entries[1]),
            Some(&PopupEntry(1))
        );
        Ok(())
    }
}
