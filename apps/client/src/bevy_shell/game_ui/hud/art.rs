//! Named art slots for the Tibia Global sidebar icons. Each slot names one image under
//! `images/game/sidebar/` in the `--ui-assets` directory and is loaded through the asset server
//! the same way as the shared skin files; until that image has loaded (or when the file is
//! absent) the slot shows its short text fallback instead.
use bevy::prelude::*;
#[path = "condition_art.rs"]
mod condition_art;
#[path = "cyclo_glyphs.rs"]
mod cyclo_glyphs;
#[path = "local_icons.rs"]
mod local_icons;
pub(in crate::bevy_shell) use local_icons::{Icons as LocalIcons, MapStrips};
pub(in crate::bevy_shell) fn skill_icon(icons: &LocalIcons, family: u8) -> Option<&Handle<Image>> {
    let name = oteryn_client_ui::skill_progress::SKILL_LABELS.get(usize::from(family))?;
    icons.get(name).map(|(handle, _)| handle)
}
#[path = "own_icons.rs"]
mod own_icons;
pub(super) use own_icons::mark as own_mark;
#[path = "pixel_controls.rs"]
pub(super) mod pixel_controls;
#[path = "sidebar_glyphs.rs"]
mod sidebar_glyphs;
use oteryn_client_ui_bevy as source;

/// The directory, relative to the UI asset root, that holds every sidebar art slot.
pub(in crate::bevy_shell) const DIRECTORY: &str = "images/game/sidebar/";

/// One icon of the sidebar art: the image key and the text shown while the image is absent.
#[derive(Component, Clone, Debug, PartialEq, Eq)]
pub(in crate::bevy_shell) struct ArtSlot {
    pub key: String,
    handle: Option<Handle<Image>>,
    fallback_only: bool,
    /// The key of the symbol for a title bar, where a button with this key has a larger picture.
    title: Option<String>,
}
impl ArtSlot {
    /// The image this slot loads, relative to the UI asset root.
    pub(in crate::bevy_shell) fn path(&self) -> String {
        format!("{DIRECTORY}{}.png", self.key)
    }
}
/// The text a slot shows until its image has loaded.
#[derive(Component)]
pub(in crate::bevy_shell) struct ArtFallback;

/// The fixed slots of the sidebar chrome; condition and control-button slots add their own
/// keys (`condition-*`, `player-state-flags-*`, `control-*`).
pub(in crate::bevy_shell) const SLOTS: &[(&str, &str)] = &[
    ("battle-filter-monsters", "M"),
    ("battle-filter-players", "P"),
    ("battle-fold", "v"),
    ("battle-sort", "≡"),
    ("chat-float", "Fl"),
    ("combat-balanced", "Ba"),
    ("combat-chase", "Ch"),
    ("combat-defensive", "De"),
    ("combat-offensive", "Of"),
    ("combat-pvp-dove", "Dv"),
    ("combat-pvp-redfist", "Rf"),
    ("combat-pvp-whitehand", "Wh"),
    ("combat-pvp-yellowhand", "Yh"),
    ("combat-secure", "Sc"),
    ("combat-stand", "St"),
    ("control-analysers", "A"),
    ("control-vip", "V"),
    ("inventory-blessings", "Bless"),
    ("inventory-maximise", "+"),
    ("inventory-minimise", "−"),
    ("inventory-purse", "Purse"),
    ("minimap-centre", "◎"),
    ("minimap-float", "Fl"),
    ("minimap-floor-down", "▼"),
    ("minimap-floor-up", "▲"),
    ("minimap-full-map", "Map"),
    ("minimap-rose", "✛"),
    ("minimap-zoom-in", "+"),
    ("minimap-zoom-out", "−"),
    ("sidebar-add", "‹"),
    ("sidebar-remove", "›"),
    ("slot-ammo", "Am"),
    ("slot-armor", "Ar"),
    ("slot-backpack", "Bp"),
    ("slot-feet", "Ft"),
    ("slot-head", "Hd"),
    ("slot-left-hand", "Lh"),
    ("slot-legs", "Lg"),
    ("slot-necklace", "Nk"),
    ("slot-right-hand", "Rh"),
    ("slot-ring", "Rg"),
    ("status-harmony", "Hm"),
    ("status-health", "♥"),
    ("status-mana", "♦"),
    ("status-serene", "Sr"),
    ("widget-battle", "B"),
    ("widget-close", "×"),
    ("widget-container", "C"),
    ("widget-float", "^"),
    ("widget-lock", "L"),
    ("widget-maximise", "+"),
    ("widget-menu", "≡"),
    ("widget-minimise", "−"),
    ("widget-skills", "S"),
    ("widget-up", "▲"),
];

/// The text fallback of a fixed slot.
pub(in crate::bevy_shell) fn fallback(key: &str) -> &'static str {
    SLOTS
        .iter()
        .find(|(slot, _)| *slot == key)
        .map_or("?", |(_, text)| *text)
}

/// Spawns a `width` x `height` art slot whose text fallback is `text`.
pub(in crate::bevy_shell) fn spawn(
    commands: &mut Commands,
    font: &Handle<Font>,
    key: impl Into<String>,
    text: &str,
    size: Vec2,
) -> Entity {
    let key = key.into();
    let slot = commands
        .spawn((
            Name::new(key.clone()),
            ArtSlot {
                key: key.clone(),
                handle: None,
                fallback_only: false,
                title: (key.starts_with("control-") && size.max_element() <= 13.)
                    .then(|| format!("small-{key}")),
            },
            ImageNode {
                color: Color::NONE,
                ..default()
            },
            Node {
                width: px(size.x),
                height: px(size.y),
                flex_shrink: 0.,
                justify_content: JustifyContent::Center,
                align_items: AlignItems::Center,
                overflow: Overflow::clip(),
                ..default()
            },
        ))
        .id();
    // The hand of the PvP button lies on a button already.
    if key.starts_with("control-")
        || (key.starts_with("combat-") && key != "combat-secure")
        || key.starts_with("battle-filter-")
        || key.starts_with("inventory-")
        || key == "battle-sort"
    {
        let color = match key.as_str() {
            "control-store" => Color::srgb_u8(26, 72, 109),
            _ => Color::srgb_u8(73, 73, 72),
        };
        commands.entity(slot).try_insert(BackgroundColor(color));
    }
    let caption = commands
        .spawn((
            ArtFallback,
            source::text(text, source::font(font.clone(), false)),
        ))
        .id();
    commands.entity(slot).add_child(caption);
    slot
}
/// Spawns a fixed slot from [`SLOTS`].
pub(in crate::bevy_shell) fn fixed(
    commands: &mut Commands,
    font: &Handle<Font>,
    key: &'static str,
    size: Vec2,
) -> Entity {
    spawn(commands, font, key, fallback(key), size)
}

pub(in crate::bevy_shell) fn install(app: &mut App) {
    app.add_systems(Startup, local_icons::setup);
    app.add_systems(
        PostUpdate,
        (own_icons::fit, project)
            .chain()
            .before(bevy::ui::UiSystems::Prepare),
    );
}
/// Artwork slots with the state that picks their image clip.
type ArtSlots<'w, 's> = Query<
    'w,
    's,
    (
        &'static mut ArtSlot,
        &'static mut ImageNode,
        Option<&'static Children>,
        Has<bevy::ui::Pressed>,
        Has<bevy::ui::Checked>,
    ),
>;

/// Loads every slot's image once and swaps the fallback text for it as soon as it is loaded.
fn project(
    assets: Option<Res<AssetServer>>,
    catalog: Option<Res<crate::bevy_shell::ui::OptionalArt>>,
    mut images: Option<ResMut<Assets<Image>>>,
    mut icons: Local<std::collections::HashMap<String, Handle<Image>>>,
    local: Option<Res<local_icons::Icons>>,
    mut slots: ArtSlots,
    mut captions: Query<&mut Node, With<ArtFallback>>,
) {
    for (mut slot, mut image, children, pressed, checked) in &mut slots {
        let picture = local.as_ref().and_then(|icons| {
            if let Some(cell) = condition_art::strip_cell(&slot.key)
                && let Some((strip, _)) = icons.get(own_icons::STATES)
            {
                return Some((strip, Some(cell)));
            }
            let title = slot.title.as_ref().and_then(|key| icons.get(key));
            let (handle, mode) = title.or_else(|| icons.get(&slot.key))?;
            Some((handle, local_icons::clip(*mode, pressed || checked)))
        });
        if let Some((handle, rect)) = picture {
            if image.image != *handle {
                image.image = handle.clone();
                image.image_mode = bevy::ui::widget::NodeImageMode::Stretch;
                image.color = Color::WHITE;
                for child in children.into_iter().flatten() {
                    if let Ok(mut caption) = captions.get_mut(*child) {
                        caption.display = Display::None;
                    }
                }
            }
            if image.rect != rect {
                image.rect = rect;
            }
            continue;
        }
        if slot.fallback_only {
            continue;
        }
        if condition_art::owns(&slot.key) {
            if let Some(images) = images.as_deref_mut() {
                condition_art::project(
                    &mut slot,
                    &mut image,
                    images,
                    &mut icons,
                    assets.as_deref(),
                    catalog.as_deref(),
                );
                for child in children.into_iter().flatten() {
                    if let Ok(mut caption) = captions.get_mut(*child) {
                        caption.display = Display::None;
                    }
                }
            }
            continue;
        }
        if slot.handle.is_none()
            && let Some(assets) = &assets
        {
            let path = slot.path();
            if catalog.as_ref().is_some_and(|c| !c.contains(&path)) {
                if let Some(images) = images.as_deref_mut()
                    && (cyclo_glyphs::has(&slot.key)
                        || sidebar_glyphs::has(&slot.key)
                        || pixel_controls::symbol(&slot.key).is_some())
                {
                    let handle = icons.entry(slot.key.clone()).or_insert_with(|| {
                        images.add(
                            cyclo_glyphs::build(&slot.key)
                                .or_else(|| sidebar_glyphs::build(&slot.key))
                                .unwrap_or_else(|| {
                                    pixel_controls::icon(
                                        pixel_controls::symbol(&slot.key).unwrap_or_default(),
                                    )
                                }),
                        )
                    });
                    image.image = handle.clone();
                    image.color = Color::WHITE;
                    for child in children.into_iter().flatten() {
                        if let Ok(mut node) = captions.get_mut(*child) {
                            node.display = Display::None;
                        }
                    }
                }
                slot.fallback_only = true;
                continue;
            }
            slot.handle = Some(assets.load(path));
        }
        let loaded = match (&slot.handle, &assets) {
            (Some(handle), Some(assets)) => assets.is_loaded_with_dependencies(handle.id()),
            _ => false,
        };
        if loaded && let Some(handle) = &slot.handle {
            if image.image != *handle {
                image.image = handle.clone();
            }
            if image.color != Color::WHITE {
                image.color = Color::WHITE;
            }
        }
        let display = if loaded { Display::None } else { Display::Flex };
        for child in children.into_iter().flatten() {
            if let Ok(mut node) = captions.get_mut(*child)
                && node.display != display
            {
                node.display = display;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn dock_badges_have_native_glyphs_and_text_without_a_local_pack() -> Result<(), &'static str> {
        for key in ["widget-battle", "widget-container", "widget-skills"] {
            assert_ne!(fallback(key), "?");
            let image = sidebar_glyphs::build(key).ok_or("missing dock badge")?;
            assert_eq!(image.size(), UVec2::splat(12));
        }
        Ok(())
    }
    #[test]
    fn fixed_art_slots_have_unique_sorted_keys_and_a_text_fallback() {
        assert!(SLOTS.windows(2).all(|pair| pair[0].0 < pair[1].0));
        assert!(SLOTS.iter().all(|(key, text)| {
            !text.is_empty()
                && key
                    .chars()
                    .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
        }));
    }
    #[test]
    fn a_slot_without_its_image_shows_the_text_fallback() -> Result<(), Box<dyn std::error::Error>>
    {
        let mut app = App::new();
        install(&mut app);
        let mut commands = app.world_mut().commands();
        let slot = fixed(&mut commands, &default(), "widget-close", Vec2::splat(12.));
        app.world_mut().flush();
        app.update();
        let art = app
            .world()
            .entity(slot)
            .get::<ArtSlot>()
            .ok_or("art slot component")?;
        assert_eq!(art.path(), "images/game/sidebar/widget-close.png");
        let mut captions = app
            .world_mut()
            .query_filtered::<(&Text, &Node), With<ArtFallback>>();
        let shown: Vec<_> = captions
            .iter(app.world())
            .map(|(text, node)| (text.0.clone(), node.display))
            .collect();
        assert_eq!(shown, [("×".to_owned(), Display::Flex)]);
        Ok(())
    }
}
