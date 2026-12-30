use super::*;
use crate::bevy_shell::game_ui::art::{LocalIcons, own_mark};
use bevy::{
    asset::RenderAssetUsages,
    image::ImageSampler,
    render::render_resource::{Extent3d, TextureDimension, TextureFormat},
};
use oteryn_client_assets::tibia_graphics::{ICON_PX, SHIELD_ICONS, SKULL_ICONS, TibiaGraphics};
use oteryn_client_runtime::party_skull::PartyIcon;
use std::sync::Arc;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Kind {
    Shield,
    Skull,
}

#[derive(Component)]
pub(in crate::bevy_shell::game_ui::hud) struct Mark(EntityRef, Kind);

/// A place of a row for one of the creature's own icons, counted from the right.
#[derive(Component)]
pub(in crate::bevy_shell::game_ui::hud) struct IconSlot(pub(super) EntityRef, pub(super) usize);

/// `iconsMonsterSlot1` to `3` of OTClient's `creaturebutton.otui`.
pub(super) const ICON_SLOTS: usize = 3;

pub(super) fn icon_slot(commands: &mut Commands, actor: EntityRef, slot: usize) -> Entity {
    commands
        .spawn((
            Name::new("Battle creature icon"),
            IconSlot(actor, slot),
            ImageNode::default(),
            Node {
                position_type: PositionType::Absolute,
                display: Display::None,
                width: px(ICON_PX as f32),
                height: px(ICON_PX as f32),
                top: px(2.),
                right: px(4. + 15. * slot as f32),
                ..default()
            },
            Pickable::IGNORE,
        ))
        .id()
}

#[derive(Default)]
pub(in crate::bevy_shell::game_ui) struct Glyphs {
    graphics: Option<Arc<TibiaGraphics>>,
    shields: [Option<Handle<Image>>; SHIELD_ICONS],
    skulls: [Option<Handle<Image>>; SKULL_ICONS],
    icons: Vec<((u8, u8), Handle<Image>)>,
}

pub(super) fn spawn(commands: &mut Commands, actor: EntityRef, kind: Kind) -> Entity {
    commands
        .spawn((
            Name::new(match kind {
                Kind::Shield => "Battle party shield",
                Kind::Skull => "Battle skull",
            }),
            Mark(actor, kind),
            ImageNode::default(),
            Node {
                display: Display::None,
                width: px(ICON_PX as f32),
                height: px(ICON_PX as f32),
                flex_shrink: 0.,
                margin: UiRect {
                    right: px(2.),
                    top: px(1.),
                    ..default()
                },
                ..default()
            },
            Pickable::IGNORE,
        ))
        .id()
}

impl Glyphs {
    /// Forgets the pictures of another graphics bundle.
    fn follow(&mut self, graphics: Option<Arc<TibiaGraphics>>) {
        let same_graphics = match (&self.graphics, &graphics) {
            (None, None) => true,
            (Some(old), Some(new)) => Arc::ptr_eq(old, new),
            _ => false,
        };
        if !same_graphics {
            self.graphics = graphics;
            self.shields.fill(None);
            self.skulls.fill(None);
        }
    }

    /// The picture of one skull, by its number on the wire.
    pub(in crate::bevy_shell::game_ui) fn skull(
        &mut self,
        graphics: Option<Arc<TibiaGraphics>>,
        value: u8,
        images: &mut Assets<Image>,
        own: Option<&LocalIcons>,
    ) -> Option<Handle<Image>> {
        if let Some(own) = own_mark(own, false, value) {
            return Some(own);
        }
        self.follow(graphics);
        let entry = self.skulls.get_mut(usize::from(value).checked_sub(1)?)?;
        let pixels = self.graphics.as_ref().and_then(|art| art.skull(value));
        Some(
            entry
                .get_or_insert_with(|| images.add(glyph_image(pixels, Kind::Skull, value)))
                .clone(),
        )
    }

    /// Shows the icons of the creatures, as `UICreatureButton:updateIcons` does for monsters.
    pub(super) fn creature_icons(
        &mut self,
        actors: &[WorldSpatialEntity],
        images: &mut Assets<Image>,
        slots: &mut Query<(&IconSlot, &mut ImageNode, &mut Node), Without<Mark>>,
    ) {
        for (slot, mut image, mut node) in slots {
            let icon = actors
                .iter()
                .find(|actor| actor.entity == slot.0)
                .and_then(|actor| match actor.detail {
                    oteryn_session::EntityDetail::ActorWithIcons { icons, .. } => icons
                        .iter()
                        .nth(slot.1)
                        .map(|icon| (icon.category, icon.id)),
                    _ => None,
                });
            let display = if let Some(key) = icon {
                let known = self.icons.iter().find(|(known, _)| *known == key);
                let handle = known.map_or_else(
                    || {
                        let pixels = crate::scene::creature_icon_pixels(key.0, key.1);
                        images.add(picture(pixels))
                    },
                    |(_, handle)| handle.clone(),
                );
                if known.is_none() {
                    self.icons.push((key, handle.clone()));
                }
                if image.image != handle {
                    image.image = handle;
                }
                Display::Flex
            } else {
                Display::None
            };
            if node.display != display {
                node.display = display;
            }
        }
    }

    pub(super) fn project(
        &mut self,
        graphics: Option<Arc<TibiaGraphics>>,
        party: &[PartyIcon],
        images: &mut Assets<Image>,
        own: Option<&LocalIcons>,
        time: &Time<Real>,
        marks: &mut Query<(&Mark, &mut ImageNode, &mut Node)>,
    ) {
        self.follow(graphics);
        for (mark, mut image, mut node) in marks {
            let value =
                party
                    .iter()
                    .find(|icon| icon.entity == mark.0)
                    .map_or(0, |icon| match mark.1 {
                        Kind::Shield => icon.shield,
                        Kind::Skull => icon.skull,
                    });
            let glyphs: &mut [_] = match mark.1 {
                Kind::Shield => &mut self.shields,
                Kind::Skull => &mut self.skulls,
            };
            let entry = usize::from(value)
                .checked_sub(1)
                .and_then(|index| glyphs.get_mut(index));
            let display = if let Some(entry) = entry {
                let handle = entry.get_or_insert_with(|| {
                    own_mark(own, mark.1 == Kind::Shield, value).unwrap_or_else(|| {
                        let pixels = self.graphics.as_ref().and_then(|art| match mark.1 {
                            Kind::Shield => art.shield(value),
                            Kind::Skull => art.skull(value),
                        });
                        images.add(glyph_image(pixels, mark.1, value))
                    })
                });
                if image.image != *handle {
                    image.image = handle.clone();
                }
                Display::Flex
            } else {
                Display::None
            };
            if node.display != display {
                node.display = display;
            }
            let blink_off = mark.1 == Kind::Shield
                && matches!(value, 7 | 8)
                && !(time.elapsed().as_millis() / 500).is_multiple_of(2);
            let color = if blink_off { Color::NONE } else { Color::WHITE };
            if image.color != color {
                image.color = color;
            }
        }
    }
}

fn glyph_image(pixels: Option<&[u8]>, kind: Kind, value: u8) -> Image {
    picture(pixels.map_or_else(|| fallback(kind, value), <[u8]>::to_vec))
}

fn picture(pixels: Vec<u8>) -> Image {
    let mut image = Image::new(
        Extent3d {
            width: ICON_PX as u32,
            height: ICON_PX as u32,
            depth_or_array_layers: 1,
        },
        TextureDimension::D2,
        pixels,
        TextureFormat::Rgba8UnormSrgb,
        RenderAssetUsages::default(),
    );
    image.sampler = ImageSampler::nearest();
    image
}

fn fallback(kind: Kind, value: u8) -> Vec<u8> {
    use crate::play::feature_0023_presentation::view::party_icon_rgb;

    // Compact shapes and palette used by the map when the graphics bundle is absent.
    let pattern = match (kind, value) {
        (Kind::Skull, _) => [0x3c, 0x7e, 0xdb, 0xdb, 0xff, 0x66, 0x3c, 0x24],
        (Kind::Shield, 3 | 4) => [0x7e, 0x7e, 0x7e, 0x7e, 0x7e, 0x3c, 0x18, 0],
        (Kind::Shield, 5 | 6) => [0x7e, 0x42, 0x5a, 0x7e, 0x5a, 0x24, 0x18, 0],
        (Kind::Shield, 7..=10) => [0x7e, 0x46, 0x4a, 0x52, 0x62, 0x24, 0x18, 0],
        (Kind::Shield, _) => [0x7e, 0x42, 0x42, 0x42, 0x42, 0x24, 0x18, 0],
    };
    let skull = kind == Kind::Skull;
    let [r, g, b] = party_icon_rgb(value, skull).map(|channel| channel * 51);
    let mut pixels = vec![0; ICON_PX * ICON_PX * 4];
    let dots = pattern.into_iter().enumerate().flat_map(|(y, bits)| {
        (0..8)
            .filter(move |x| bits & (128 >> x) != 0)
            .map(move |x| (x, y))
    });
    let mut paint = |x: usize, y: usize, rgba: [u8; 4]| {
        let offset = (y * ICON_PX + x) * 4;
        pixels[offset..offset + 4].copy_from_slice(&rgba);
    };
    if skull && value == 5 {
        // Keep the same legible white outline as the map's black skull.
        for (x, y) in dots.clone() {
            for dy in 0..3 {
                for dx in 0..3 {
                    paint(x + dx, y + dy, [255; 4]);
                }
            }
        }
    }
    for (x, y) in dots {
        paint(x + 1, y + 1, [r, g, b, 255]);
    }
    pixels
}
