use super::*;
use bevy::{
    asset::RenderAssetUsages,
    image::ImageSampler,
    render::render_resource::{Extent3d, TextureDimension, TextureFormat},
};
use oteryn_client_assets::tibia_graphics::{ICON_PX, SHIELD_ICONS, TibiaGraphics};
use oteryn_client_runtime::party_skull::PartyIcon;
use std::sync::Arc;

#[derive(Component)]
pub(in crate::bevy_shell::game_ui::hud) struct Mark(EntityRef);

#[derive(Default)]
pub(in crate::bevy_shell::game_ui::hud) struct Glyphs {
    graphics: Option<Arc<TibiaGraphics>>,
    shields: [Option<Handle<Image>>; SHIELD_ICONS],
}

pub(super) fn spawn(commands: &mut Commands, actor: EntityRef) -> Entity {
    commands
        .spawn((
            Name::new("Battle party shield"),
            Mark(actor),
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
    pub(super) fn project(
        &mut self,
        graphics: Option<Arc<TibiaGraphics>>,
        party: &[PartyIcon],
        images: &mut Assets<Image>,
        time: &Time<Real>,
        marks: &mut Query<(&Mark, &mut ImageNode, &mut Node)>,
    ) {
        let same_graphics = match (&self.graphics, &graphics) {
            (None, None) => true,
            (Some(old), Some(new)) => Arc::ptr_eq(old, new),
            _ => false,
        };
        if !same_graphics {
            self.graphics = graphics;
            self.shields.fill(None);
        }
        for (mark, mut image, mut node) in marks {
            let value = party
                .iter()
                .find(|icon| icon.entity == mark.0)
                .map_or(0, |icon| icon.shield);
            let entry = usize::from(value)
                .checked_sub(1)
                .and_then(|index| self.shields.get_mut(index));
            let display = if let Some(entry) = entry {
                let handle = entry.get_or_insert_with(|| {
                    let pixels = self.graphics.as_ref().and_then(|art| art.shield(value));
                    images.add(glyph_image(pixels, value))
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
            let blink_off =
                matches!(value, 7 | 8) && !(time.elapsed().as_millis() / 500).is_multiple_of(2);
            let color = if blink_off { Color::NONE } else { Color::WHITE };
            if image.color != color {
                image.color = color;
            }
        }
    }
}

fn glyph_image(pixels: Option<&[u8]>, value: u8) -> Image {
    let mut image = Image::new(
        Extent3d {
            width: ICON_PX as u32,
            height: ICON_PX as u32,
            depth_or_array_layers: 1,
        },
        TextureDimension::D2,
        pixels.map_or_else(|| fallback(value), <[u8]>::to_vec),
        TextureFormat::Rgba8UnormSrgb,
        RenderAssetUsages::default(),
    );
    image.sampler = ImageSampler::nearest();
    image
}

fn fallback(value: u8) -> Vec<u8> {
    use crate::play::feature_0023_presentation::view::party_icon_rgb;

    // Compact shield shapes and palette used by the map when the graphics bundle is absent.
    let pattern = match value {
        3 | 4 => [0x7e, 0x7e, 0x7e, 0x7e, 0x7e, 0x3c, 0x18, 0],
        5 | 6 => [0x7e, 0x42, 0x5a, 0x7e, 0x5a, 0x24, 0x18, 0],
        7..=10 => [0x7e, 0x46, 0x4a, 0x52, 0x62, 0x24, 0x18, 0],
        _ => [0x7e, 0x42, 0x42, 0x42, 0x42, 0x24, 0x18, 0],
    };
    let [r, g, b] = party_icon_rgb(value, false).map(|channel| channel * 51);
    let mut pixels = vec![0; ICON_PX * ICON_PX * 4];
    for (y, bits) in pattern.into_iter().enumerate() {
        for x in 0..8 {
            if bits & (128 >> x) != 0 {
                let offset = ((y + 1) * ICON_PX + x + 1) * 4;
                pixels[offset..offset + 4].copy_from_slice(&[r, g, b, 255]);
            }
        }
    }
    pixels
}
