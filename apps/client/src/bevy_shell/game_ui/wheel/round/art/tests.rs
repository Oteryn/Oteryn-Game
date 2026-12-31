
use super::*;
use crate::bevy_shell::local_art::tests::{TestResult, write};

#[test]
fn a_corner_shows_its_ornament_and_the_mark_of_the_choice() -> TestResult {
    let folder = tempfile::tempdir()?;
    let front = Art::new(FRONTS[0].1, SIZE, SIZE);
    for art in [GROUND, front, MARKER, art::MEDIUM, art::LARGE] {
        write(folder.path(), art)?;
    }
    for (files, _) in &CORNERS {
        for (file, [width, height]) in files.iter().zip(CORNER_SIZES) {
            write(folder.path(), Art::new(file, width, height))?;
        }
    }
    let faces = Faces::load(&LocalArt::at(folder.path())).ok_or("no faces")?;
    assert!(faces.has_corners("Elite Knight") && !faces.fits("druid"));
    let look = Look {
        points: [0; 36],
        open: [true; 36],
        vessels: [false; 36],
        selected: None,
        hover: None,
    };
    let corners = [false, false, true, false].map(|selected| Corner {
        stage: 1,
        share: 128,
        selected,
    });
    let image = faces.draw("knight", &look, &corners).ok_or("no picture")?;
    let data = image.data.ok_or("no pixels")?;
    let pixel = |x: usize, y: usize| data.get((y * 522 + x) * 4..).and_then(|p| p.get(..2));
    // The ornament of the first corner, then the mark in the middle of the chosen one.
    assert_eq!(pixel(41, 41), Some(&[41, 41][..]));
    assert_eq!(pixel(521 - 41, 521 - 41), Some(&[23, 23][..]));
    assert!(faces.draw("druid", &look, &corners).is_none());
    Ok(())
}
