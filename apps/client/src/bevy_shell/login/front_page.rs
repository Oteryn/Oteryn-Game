//! Oteryn's entry screen. The installed art can still override the bundled panorama.
use super::*;
use bevy::{
    asset::RenderAssetUsages,
    image::{CompressedImageFormats, ImageFormat, ImageSampler, ImageType},
    ui::widget::NodeImageMode,
};

pub(super) fn install(app: &mut App) {
    app.add_systems(Update, super::masthead::fit);
}

pub(super) fn png(images: &mut Assets<Image>, bytes: &[u8]) -> Result<ImageNode> {
    let image = Image::from_buffer(
        bytes,
        ImageType::Format(ImageFormat::Png),
        CompressedImageFormats::NONE,
        true,
        ImageSampler::linear(),
        RenderAssetUsages::default(),
    )?;
    Ok(ImageNode {
        image_mode: NodeImageMode::Stretch,
        ..ImageNode::new(images.add(image))
    })
}
pub(super) fn label(text: &str, face: &Handle<Font>, size: f32, color: Color) -> impl Bundle {
    weighted(text, face, size, color, 550)
}
pub(super) fn weighted(
    text: &str,
    face: &Handle<Font>,
    size: f32,
    color: Color,
    weight: u16,
) -> impl Bundle {
    (
        bevy::ui::widget::TextShadow {
            offset: Vec2::new(0., 1.),
            color: Color::srgba_u8(12, 13, 16, 150),
        },
        Text::new(text),
        TextFont {
            font: face.clone().into(),
            font_size: FontSize::Px(size),
            weight: bevy::text::FontWeight(weight),
            font_variations: bevy::text::FontVariations::builder()
                .set(bevy::text::FontVariationTag::WEIGHT, (weight) as f32)
                .build(),
            ..default()
        },
        TextColor(color),
        Pickable::IGNORE,
    )
}
pub(super) fn full() -> Node {
    Node {
        position_type: PositionType::Absolute,
        left: px(0.),
        top: px(0.),
        width: percent(100.),
        height: percent(100.),
        ..default()
    }
}

pub(super) struct Page {
    pub panel: Entity,
    pub mark: ImageNode,
    pub menu: Entity,
    pub menu_button: Entity,
    pub(super) sans: Handle<Font>,
}
pub(super) fn spawn(
    commands: &mut Commands,
    modal: Entity,
    images: &mut Assets<Image>,
    fonts: &mut Assets<Font>,
) -> Result<Page> {
    let mark = png(
        images,
        include_bytes!("../../launcher/assets/oteryn-wordmark.png"),
    )?;
    let sans = fonts.add(Font::from_bytes(
        include_bytes!("../../launcher/assets/manrope.ttf").to_vec(),
    ));
    let serif = fonts.add(Font::from_bytes(
        include_bytes!("../../launcher/assets/alegreya.ttf").to_vec(),
    ));
    let caps = fonts.add(Font::from_bytes(
        include_bytes!("art/barlow-condensed-semibold.ttf").to_vec(),
    ));
    let panel = super::hero::spawn(commands, modal, images, &sans, &serif, &caps)?;
    let brand = super::masthead::Brand {
        mark: png(images, include_bytes!("art/compass.png"))?,
        sans: sans.clone(),
        gear: png(images, include_bytes!("../../launcher/assets/gear.png"))?,
        help: png(images, include_bytes!("../../launcher/assets/help.png"))?,
    };
    let (menu, menu_button) =
        super::masthead::spawn(commands, modal, &brand, super::masthead::Stage::Account);
    commands.insert_resource(brand);
    Ok(Page {
        panel,
        mark,
        menu,
        menu_button,
        sans,
    })
}
