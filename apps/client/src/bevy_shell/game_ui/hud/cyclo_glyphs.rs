//! Original Cyklopedia pictograms. Each core has a one-pixel ink margin.
use bevy::{
    asset::RenderAssetUsages,
    image::ImageSampler,
    prelude::*,
    render::render_resource::{Extent3d, TextureDimension, TextureFormat},
};

type Mask = [&'static [u8; 12]; 12];

const GLYPHS: &[(&str, Mask)] = &[
    (
        "cyclo-items",
        [
            b"....YYyo....",
            b"...y....o...",
            b"..YYYYyyoo..",
            b".yyyyyyoooo.",
            b".yyyoyyoooo.",
            b".oooYWWyrrr.",
            b"yorr.Yy.rroo",
            b"yoorroorrroo",
            b"yoYYYYyyyoro",
            b"yoyoooooryro",
            b".oyyyyyyyor.",
            b"..oooooooo..",
        ],
    ),
    (
        "cyclo-bestiary",
        [
            b".G........G.",
            b".gg..GG..gg.",
            b".GggGGGgggG.",
            b"..gggggggg..",
            b".gGYggggYGg.",
            b".G..YggY..G.",
            b".gG.gGGg.Gg.",
            b"..gGGggGGg..",
            b"...g.gg.g...",
            b"...WrrrrW...",
            b"...W.gg.W...",
            b"....gggg....",
        ],
    ),
    (
        "cyclo-charms",
        [
            b"Y..........o",
            b".y........o.",
            b"..y......o..",
            b"...o.Yy.o...",
            b"....yyyy....",
            b"...yWCccy...",
            b"..YWCccBBo..",
            b"..yCccBBBo..",
            b"...ycBBBo...",
            b"....yBBo....",
            b".....yo.....",
            b".....o......",
        ],
    ),
    (
        "cyclo-map",
        [
            b"...YY...Yy..",
            b".YYYyGGGYYy.",
            b"YYYGybGGyYYy",
            b"YYGGybbGyYYy",
            b"YYGGyGbbyYrY",
            b"YYGYyGGbbrYr",
            b"YYYYyGGGbYrY",
            b"YGYYyYYYybbY",
            b"YGGYyYGGyYbY",
            b"YGGYyYGGyYYY",
            b"YYyyooYyyYyy",
            b".....oyo....",
        ],
    ),
    (
        "cyclo-houses",
        [
            b".....Yy..ss.",
            b"....Yrro.ss.",
            b"...YrrRroSs.",
            b"..YrrRrRros.",
            b".YrrRrRrRro.",
            b"YrrRrRrRrRro",
            b".YYYooooooy.",
            b".YooyyooYyo.",
            b".YCyYyrrYyo.",
            b".YyyYyrroyo.",
            b".YYYYyrroyy.",
            b".ssssssssss.",
        ],
    ),
    (
        "cyclo-character",
        [
            b"....yyyo....",
            b"...YYyyooo..",
            b"..YYyoooor..",
            b"..yyoYYYYo..",
            b"..yo.YYo.y..",
            b"..ooYYYYyo..",
            b"...oyyyyo...",
            b"...b.oo.b...",
            b".WSBbYYbBSS.",
            b"WSSBBbbBBSSs",
            b"SsBBBbbBBBss",
            b"ssBBBbbBBBss",
        ],
    ),
    (
        "cyclo-bosstiary",
        [
            b"W..........Y",
            b"YY...WW...Yy",
            b".YyWWWWWWyy.",
            b".yWWWWWWWWy.",
            b".WWWWWWWWWY.",
            b".WYRRYYRRYW.",
            b".W.r.YY.r.W.",
            b".Y...YY...Y.",
            b"..YYW..WYY..",
            b"...WWYYWW...",
            b"...W.YY.W...",
            b"...Y.YY.Y...",
        ],
    ),
    (
        "cyclo-slots",
        [
            b"Y.Y..YY..Y.Y",
            b"YyY..Yy..Yyo",
            b".yyyyyyyyyy.",
            b".okooRRooko.",
            b".yyyyYYyyyy.",
            b"............",
            b".YYYY..YYYY.",
            b".YBBY..YccY.",
            b".YBBY..YccY.",
            b".oooo..oooo.",
            b"....yyyy....",
            b"...oooooo...",
        ],
    ),
    (
        "cyclo-magic",
        [
            b"......W.....",
            b"..V..VWV....",
            b"....VWWWV...",
            b"..VVWWCWWVV.",
            b"....VWWWV...",
            b"..V..VWV..V.",
            b"YY....W...YY",
            b"oYYY....YYYo",
            b"oYyyYYyYyyYo",
            b"poyyyyoyyyop",
            b"pppooyoooppp",
            b"...pppppp...",
        ],
    ),
    (
        "cyclo-encounter",
        [
            b"WW........WW",
            b"WSW......WSW",
            b".SSW....WSS.",
            b"..SSW..WSS..",
            b"...SSWWSS...",
            b"y...SSSS...y",
            b".yy.WSSW.yy.",
            b"..yWSSSSWy..",
            b"..yy....yy..",
            b".o..y..y..o.",
            b"yo........oy",
            b"y..........y",
        ],
    ),
];

fn palette(sample: u8) -> Option<[u8; 4]> {
    Some(match sample {
        b'W' => [255, 251, 229, 255],
        b'Y' => [255, 228, 152, 255],
        b'y' => [236, 171, 66, 255],
        b'o' => [156, 84, 42, 255],
        b'r' => [162, 43, 57, 255],
        b'R' => [255, 99, 81, 255],
        b'S' => [198, 225, 234, 255],
        b's' => [102, 134, 164, 255],
        b'g' => [79, 157, 67, 255],
        b'G' => [168, 235, 87, 255],
        b'C' => [168, 255, 243, 255],
        b'c' => [38, 219, 193, 255],
        b'b' => [69, 182, 255, 255],
        b'B' => [40, 100, 191, 255],
        b'V' => [203, 148, 255, 255],
        b'p' => [122, 67, 194, 255],
        b'k' => [53, 191, 222, 255],
        _ => return None,
    })
}

pub(super) fn has(key: &str) -> bool {
    GLYPHS.iter().any(|(name, _)| *name == key)
}

pub(super) fn build(key: &str) -> Option<Image> {
    let (_, mask) = GLYPHS.iter().find(|(name, _)| *name == key)?;
    let mut pixels = [[0u8; 4]; 14 * 14];
    for (y, row) in mask.iter().enumerate() {
        for (x, &value) in row.iter().enumerate() {
            if let Some(color) = palette(value) {
                let center = 14 * (y + 1) + x + 1;
                pixels[center] = color;
                for i in [center - 14, center - 1, center + 1, center + 14] {
                    if pixels[i][3] == 0 {
                        pixels[i] = [22, 16, 29, 255];
                    }
                }
            }
        }
    }
    let mut image = Image::new(
        Extent3d {
            width: 14,
            height: 14,
            depth_or_array_layers: 1,
        },
        TextureDimension::D2,
        pixels.into_iter().flatten().collect(),
        TextureFormat::Rgba8UnormSrgb,
        RenderAssetUsages::default(),
    );
    image.sampler = ImageSampler::nearest();
    Some(image)
}

#[cfg(test)]
#[test]
fn cyclopedia_glyphs_are_distinct_and_use_known_inks() -> Result<(), &'static str> {
    let mut unique = std::collections::HashSet::new();
    for (name, mask) in GLYPHS {
        assert!(has(name));
        for row in mask {
            assert!(row.iter().all(|&b| b == b'.' || palette(b).is_some()));
        }
        let image = build(name).ok_or("missing glyph")?;
        assert_eq!(image.size(), UVec2::splat(14));
        assert!(unique.insert(image.data.ok_or("missing pixels")?));
    }
    assert_eq!(unique.len(), 10);
    assert!(!has("unknown") && build("unknown").is_none());
    Ok(())
}
