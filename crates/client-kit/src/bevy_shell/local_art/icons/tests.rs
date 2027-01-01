//! The icon map, and pictures that follow it. The pictures of these tests are made in code.
use super::*;
use crate::bevy_shell::local_art::{Art, LocalArt, painted};
use bevy::{
    image::ImageFormat,
    prelude::{Assets, Image},
};
use std::path::PathBuf;

pub(in crate::bevy_shell) type TestResult = Result<(), Box<dyn std::error::Error>>;

/// Writes a picture of one row of colours, each `tall` pixels high.
pub(in crate::bevy_shell) fn write(
    root: &Path,
    file: &str,
    row: &[[u8; 4]],
    tall: u32,
) -> TestResult {
    let image = painted(row.len() as u32, tall, row.concat().repeat(tall as usize));
    let path = root.join(file);
    std::fs::create_dir_all(path.parent().ok_or("no folder")?)?;
    let format = ImageFormat::Png
        .as_image_crate_format()
        .ok_or("no PNG support")?;
    image
        .try_into_dynamic()?
        .write_to(&mut std::fs::File::create(path)?, format)?;
    Ok(())
}
pub(in crate::bevy_shell) const RED: [u8; 4] = [200, 0, 0, 255];
pub(in crate::bevy_shell) const BLUE: [u8; 4] = [0, 0, 200, 255];

const ART: Art = Art::new("images/icon-locked.png", 2, 2);
const OTHER: Art = Art::new("images/icon-unlocked.png", 1, 1);

fn pixels(image: Option<&Image>) -> Option<Vec<[u8; 4]>> {
    Some(image?.data.as_ref()?.as_chunks::<4>().0.to_vec())
}

#[test]
fn a_name_outside_the_folder_or_of_another_kind_is_refused() {
    for file in [
        "../a.png",
        "images/../../a.png",
        "/a.png",
        "C:/a.png",
        "images\\\\a.png",
        "a.txt",
        ".png/..",
    ] {
        let raw = format!(r#"{{"images/icon-locked.png":"{file}"}}"#);
        assert!(read(&raw).is_err(), "{file}");
    }
    assert!(read(r#"{"slot/control-store":"mine/shop.PNG"}"#).is_ok());
    assert_eq!(read("{}").as_ref(), Ok(compiled()));
}

#[test]
fn a_replacement_is_drawn_in_the_expected_size_and_the_same_handle() -> TestResult {
    let folder = tempfile::tempdir()?;
    write(folder.path(), ART.file, &[RED, RED], 2)?;
    write(folder.path(), "mine/wide.png", &[RED, RED, BLUE, BLUE], 1)?;
    let mut images = Assets::<Image>::default();
    let mut local = LocalArt::at(folder.path());
    let handle = local.get(&mut images, ART).ok_or("no picture")?;
    assert!(local.get(&mut images, OTHER).is_none());
    let build = |art: &LocalArt| art.sheet([2, 2], &[(ART, [0, 0, 2, 2], [0, 0])]);
    let sheet = local.made(&mut images, "sheet", build).ok_or("no sheet")?;

    let map = |raw: &str| -> Result<Map, String> { read(raw) };
    let edited = map(r#"{"images/icon-locked.png":"mine/wide.png",
            "images/icon-unlocked.png":"mine/wide.png"}"#)?;
    assert!(local.change(&mut images, edited.clone()));
    assert!(!local.change(&mut images, edited), "nothing is new");
    let halves = Some(vec![RED, BLUE, RED, BLUE]);
    assert_eq!(local.get(&mut images, ART), Some(handle.clone()));
    assert_eq!(pixels(images.get(&handle)), halves);
    assert_eq!(local.made(&mut images, "sheet", build), Some(sheet.clone()));
    assert_eq!(pixels(images.get(&sheet)), halves);
    // A picture that was not there before has one now.
    let other = local.get(&mut images, OTHER).ok_or("no second picture")?;
    assert_eq!(pixels(images.get(&other)), Some(vec![RED]));

    // A file that is not there changes nothing; an empty name gives the built-in look.
    let absent = map(r#"{"images/icon-locked.png":"mine/absent.png"}"#)?;
    local.change(&mut images, absent);
    assert_eq!(pixels(images.get(&handle)), halves);
    assert!(local.change(&mut images, map(r#"{"images/icon-locked.png":""}"#)?));
    assert!(local.get(&mut images, ART).is_none());
    assert!(local.known(ART).is_none());
    assert!(local.change(&mut images, map("{}")?));
    assert_eq!(local.get(&mut images, ART), Some(handle.clone()));
    assert_eq!(pixels(images.get(&handle)), Some(vec![RED; 4]));
    Ok(())
}

/// The texts between quotation marks in the code of the client's crates, and the ones that the
/// icon tables put together from a short name.
fn names_in_code(crates: &Path) -> std::io::Result<Vec<(String, PathBuf)>> {
    let mut folders: Vec<PathBuf> = std::fs::read_dir(crates)?
        .flatten()
        .filter(|entry| entry.file_name().to_string_lossy().starts_with("client-"))
        .map(|entry| entry.path().join("src"))
        .filter(|path| path.is_dir())
        .collect();
    let mut names = Vec::new();
    while let Some(folder) = folders.pop() {
        for entry in std::fs::read_dir(folder)?.flatten() {
            let path = entry.path();
            if path.is_dir() {
                folders.push(path);
            } else if path.extension().is_some_and(|kind| kind == "rs") {
                let code = std::fs::read_to_string(&path)?;
                for call in code.split("up_down!(").skip(1) {
                    let Some(name) = call.split('"').nth(1) else {
                        continue;
                    };
                    for state in ["up", "down"] {
                        names.push((format!("images/{name}-{state}.png"), path.clone()));
                    }
                }
                for start in ["\"images/", "\"store/", "\"cursors/"] {
                    for rest in code.split(start).skip(1) {
                        let Some((name, _)) = rest.split_once('"') else {
                            continue;
                        };
                        let name = format!("{}{name}", start.trim_start_matches('"'));
                        names.push((name, path.clone()));
                    }
                }
            }
        }
    }
    Ok(names)
}

/// Folders of the interface assets that the client installs; they are not drawn from the
/// player's own folder.
const INSTALLED: [&str; 3] = ["images/game/", "images/login", "images/market"];

#[test]
fn every_picture_that_the_code_names_has_its_line() -> TestResult {
    let crates = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
    if !crates.join("client-kit/src").is_dir() {
        return Ok(());
    }
    let here = Path::new("local_art/icons/tests.rs");
    for (name, path) in names_in_code(&crates)? {
        if path.ends_with(here)
            || INSTALLED.iter().any(|folder| name.starts_with(folder))
            || !name.ends_with(".png") && !name.starts_with("images/")
        {
            continue;
        }
        // A name without an end is completed by the code, as the ones of the wheel's corners.
        let known = compiled().contains_key(&name)
            || !name.ends_with(".png") && compiled().keys().any(|key| key.starts_with(&name));
        assert!(known, "{name} in {} has no line in icons", path.display());
    }
    Ok(())
}
