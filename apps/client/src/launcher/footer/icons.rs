//! The drawn icons of the status bar.
use super::{super::music::MusicState, Glyph};
use bevy::{
    prelude::*,
    render::render_resource::{Extent3d, TextureDimension, TextureFormat},
};

#[derive(Resource)]
pub(super) struct Glyphs {
    playing: Handle<Image>,
    muted: Handle<Image>,
    history: Handle<Image>,
    globe: Handle<Image>,
    chevron: Handle<Image>,
}

// Sample the same 24-unit speaker outline and globe strokes as the launcher design.
fn stroke(p: Vec2, path: &[(f32, f32)]) -> f32 {
    path.windows(2)
        .map(|pair| {
            let start = Vec2::from(pair[0]);
            let span = Vec2::from(pair[1]) - start;
            let progress = ((p - start).dot(span) / span.length_squared()).clamp(0., 1.);
            p.distance(start + span * progress)
        })
        .fold(f32::INFINITY, f32::min)
}
fn icon_image(kind: Glyph, muted: bool) -> Image {
    const SIZE: u32 = 72;
    let mut rgba = Vec::with_capacity((SIZE * SIZE * 4) as usize);
    for y in 0..SIZE {
        for x in 0..SIZE {
            let p = (Vec2::new(x as f32, y as f32) + Vec2::splat(0.5)) * 24. / SIZE as f32;
            let distance = match kind {
                Glyph::Speaker => {
                    let outline = stroke(
                        p,
                        &[
                            (3., 9.),
                            (7., 9.),
                            (12., 5.),
                            (12., 19.),
                            (7., 15.),
                            (3., 15.),
                            (3., 9.),
                        ],
                    );
                    let sound = if muted {
                        stroke(p, &[(16., 9.), (21., 15.)]).min(stroke(p, &[(21., 9.), (16., 15.)]))
                    } else {
                        let inner = stroke(
                            p,
                            &[
                                (15.5, 8.),
                                (16.55, 9.8),
                                (17., 12.),
                                (16.55, 14.2),
                                (15.5, 16.),
                            ],
                        );
                        inner.min(stroke(
                            p,
                            &[
                                (18., 5.),
                                (19.6, 7.2),
                                (20.55, 9.6),
                                (20.85, 12.),
                                (20.55, 14.4),
                                (19.6, 16.8),
                                (18., 19.),
                            ],
                        ))
                    };
                    outline.min(sound)
                }
                Glyph::Chevron => stroke(p, &[(4., 8.), (12., 16.), (20., 8.)]) / 1.65,
                Glyph::History => {
                    let v = p - Vec2::splat(12.);
                    let rim = if v.x < 0. && v.y > 0. && v.y < 5. {
                        20.
                    } else {
                        (v.length() - 9.).abs()
                    };
                    rim.min(stroke(p, &[(12., 6.), (12., 12.), (16., 15.)]))
                        .min(stroke(p, &[(2., 5.), (2., 11.), (7., 11.)]))
                }
                Glyph::Globe => {
                    let center = p - Vec2::splat(12.);
                    let circle = (center.length() - 10.).abs();
                    let oval = (Vec2::new(center.x * 2.15, center.y).length() - 10.).abs() / 1.75;
                    circle.min(oval).min(stroke(p, &[(2., 12.), (22., 12.)]))
                }
            };
            let coverage = ((1. - distance) * 3. + 0.3).clamp(0., 1.);
            rgba.extend_from_slice(&[192, 194, 202, (coverage * 255.) as u8]);
        }
    }
    let mut im = Image::new(
        Extent3d {
            width: SIZE,
            height: SIZE,
            depth_or_array_layers: 1,
        },
        TextureDimension::D2,
        rgba,
        TextureFormat::Rgba8UnormSrgb,
        default(),
    );
    im.sampler = bevy::image::ImageSampler::linear();
    im
}
pub(super) fn load_icons(mut commands: Commands, mut images: ResMut<Assets<Image>>) {
    commands.insert_resource(Glyphs {
        playing: images.add(icon_image(Glyph::Speaker, false)),
        muted: images.add(icon_image(Glyph::Speaker, true)),
        history: images.add(icon_image(Glyph::History, false)),
        globe: images.add(icon_image(Glyph::Globe, false)),
        chevron: images.add(icon_image(Glyph::Chevron, false)),
    });
}
pub(super) fn paint_icons(
    icons: Res<Glyphs>,
    music: Res<MusicState>,
    mut targets: Query<(&Glyph, &mut ImageNode)>,
) {
    for (glyph, mut node) in &mut targets {
        let current = match glyph {
            Glyph::History => &icons.history,
            Glyph::Globe => &icons.globe,
            Glyph::Chevron => &icons.chevron,
            Glyph::Speaker if music.is_muted() => &icons.muted,
            Glyph::Speaker => &icons.playing,
        };
        if node.image != *current {
            node.image = current.clone();
        }
    }
}
