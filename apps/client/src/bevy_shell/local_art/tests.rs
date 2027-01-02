//! The pictures of these tests are made in code.
use super::*;

pub(in crate::bevy_shell) type TestResult = Result<(), Box<dyn std::error::Error>>;

/// Writes a picture of `art`'s name and size whose red is its x and whose green is its y.
pub(in crate::bevy_shell) fn write(root: &Path, art: Art) -> TestResult {
    write_as(root, art.file, art.width, art.height)
}
fn write_as(root: &Path, file: &str, width: u32, height: u32) -> TestResult {
    let pixels = (0..height)
        .flat_map(|y| (0..width).flat_map(move |x| [x as u8, y as u8, 40, 255]))
        .collect();
    let image = Image::new(
        Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        },
        TextureDimension::D2,
        pixels,
        TextureFormat::Rgba8UnormSrgb,
        RenderAssetUsages::default(),
    );
    let path = root.join(file);
    if let Some(folder) = path.parent() {
        std::fs::create_dir_all(folder)?;
    }
    let format = ImageFormat::Png
        .as_image_crate_format()
        .ok_or("no PNG support")?;
    image
        .try_into_dynamic()?
        .write_to(&mut std::fs::File::create(path)?, format)?;
    Ok(())
}
/// An app that draws the pictures of `root`, and the plain skins of a window in it.
pub(in crate::bevy_shell) fn window_app(root: &Path) -> (App, crate::bevy_shell::ui::Skins) {
    let mut app = App::new();
    app.add_plugins((MinimalPlugins, bevy::asset::AssetPlugin::default()))
        .init_asset::<Image>()
        .insert_resource(LocalArt::at(root));
    skin::install(&mut app);
    let skins = crate::bevy_shell::ui::Skins {
        buttons: oteryn_client_ui_bevy::ButtonImages {
            up: default(),
            down: default(),
        },
        checked: default(),
        unchecked: default(),
        frame: default(),
        inset: default(),
        font: default(),
    };
    (app, skins)
}
/// The cells of `art` that are drawn in the nodes below `root`; a whole picture is one cell.
pub(in crate::bevy_shell) fn cells(app: &App, root: Entity, art: Art) -> Vec<Rect> {
    let world = app.world();
    let Some(wanted) = world.resource::<LocalArt>().known(art) else {
        return Vec::new();
    };
    let whole = Rect::new(0., 0., art.width as f32, art.height as f32);
    let mut found = Vec::new();
    let mut open = vec![root];
    while let Some(entity) = open.pop() {
        if let Some(image) = world.get::<ImageNode>(entity)
            && image.image == *wanted
        {
            found.push(image.rect.unwrap_or(whole));
        }
        if let Some(children) = world.get::<Children>(entity) {
            open.extend(children.iter());
        }
    }
    found
}
fn pixel(image: &Image, x: u32, y: u32) -> Option<&[u8]> {
    let at = ((y * image.width() + x) * 4) as usize;
    image.data.as_ref()?.get(at..at + 4)
}

const ICON: Art = Art::new("images/icon.png", 6, 4);

#[test]
fn a_present_picture_is_loaded_once() -> TestResult {
    let folder = tempfile::tempdir()?;
    write(folder.path(), ICON)?;
    let mut images = Assets::<Image>::default();
    let mut art = LocalArt::at(folder.path());
    assert!(art.known(ICON).is_none());
    let handle = art.get(&mut images, ICON).ok_or("picture not loaded")?;
    assert_eq!(art.known(ICON), Some(&handle));
    let image = images.get(&handle).ok_or("no pixels")?;
    assert_eq!(image.size(), UVec2::new(6, 4));
    assert_eq!(pixel(image, 5, 3), Some(&[5, 3, 40, 255][..]));
    std::fs::remove_file(folder.path().join(ICON.file))?;
    assert_eq!(art.get(&mut images, ICON), Some(handle));
    assert_eq!(images.len(), 1);
    Ok(())
}

#[test]
fn missing_damaged_or_wrong_pictures_leave_the_built_in_look() -> TestResult {
    let folder = tempfile::tempdir()?;
    let root = folder.path();
    write_as(root, "images/size.png", 7, 4)?;
    write_as(root, "images/whole.png", 6, 4)?;
    let whole = std::fs::read(root.join("images/whole.png"))?;
    std::fs::write(root.join("images/cut.png"), whole.get(..40).ok_or("short")?)?;
    std::fs::write(root.join("images/text.png"), b"not a picture")?;
    std::fs::write(root.join("images/other.txt"), &whole)?;
    let mut images = Assets::<Image>::default();
    let mut art = LocalArt::at(root);
    for file in [
        "images/size.png",
        "images/none.png",
        "images/cut.png",
        "images/text.png",
        "images/other.txt",
        "images",
    ] {
        assert_eq!(art.get(&mut images, Art::new(file, 6, 4)), None, "{file}");
    }
    assert_eq!(
        LocalArt::default().get(&mut images, Art::new("images/whole.png", 6, 4)),
        None
    );
    assert!(images.is_empty());
    Ok(())
}

#[test]
fn a_path_outside_the_folder_is_refused() -> TestResult {
    let folder = tempfile::tempdir()?;
    write_as(folder.path(), "outside.png", 6, 4)?;
    let inner = folder.path().join("inner");
    std::fs::create_dir(&inner)?;
    let outside = Art::new("../outside.png", 6, 4);
    assert!(LocalArt::at(&inner).read(outside).is_none());
    let inside = Art::new("inner/../outside.png", 6, 4);
    assert!(LocalArt::at(folder.path()).read(inside).is_some());
    Ok(())
}

#[test]
fn a_sheet_takes_every_part_or_none() -> TestResult {
    let folder = tempfile::tempdir()?;
    write(folder.path(), ICON)?;
    let art = LocalArt::at(folder.path());
    let sheet = art
        .sheet([10, 4], &[(ICON, [2, 1, 3, 2], [6, 2])])
        .ok_or("no sheet")?;
    assert_eq!(pixel(&sheet, 6, 2), Some(&[2, 1, 40, 255][..]));
    assert_eq!(pixel(&sheet, 8, 3), Some(&[4, 2, 40, 255][..]));
    assert_eq!(pixel(&sheet, 5, 2), Some(&[0; 4][..]));
    let absent = Art::new("images/none.png", 6, 4);
    for part in [
        (absent, [0, 0, 1, 1], [0, 0]),
        (ICON, [4, 0, 3, 1], [0, 0]),
        (ICON, [0, 0, 6, 4], [5, 0]),
    ] {
        assert!(
            art.sheet([10, 4], &[(ICON, [0, 0, 6, 4], [0, 0]), part])
                .is_none()
        );
    }
    Ok(())
}

#[test]
fn the_marks_of_an_npc_are_cells_of_their_strips() -> TestResult {
    let folder = tempfile::tempdir()?;
    assert_eq!(
        super::marks_of(&LocalArt::at(folder.path())),
        [const { None }; 6]
    );
    write(folder.path(), super::NPC_MARKS)?;
    let marks = super::marks_of(&LocalArt::at(folder.path()));
    assert_eq!(
        marks.each_ref().map(Option::is_some),
        [true, true, true, true, false, false]
    );
    write(folder.path(), super::QUEST_MARKS)?;
    let marks = super::marks_of(&LocalArt::at(folder.path()));
    // Where each mark begins in its strip, and its side.
    for (mark, (left, side)) in
        marks
            .iter()
            .zip([(0, 18), (18, 18), (36, 18), (54, 18), (198, 11), (209, 11)])
    {
        let mark = mark.as_ref().ok_or("no mark")?;
        let at = |x: usize, y: usize| mark.get((y * 32 + x) * 4..(y * 32 + x) * 4 + 4);
        let last = side - 1;
        assert_eq!(
            at(last, last),
            Some(&[(left + last) as u8, last as u8, 40, 255][..])
        );
        assert_eq!(at(side, 0), Some(&[0; 4][..]));
    }
    Ok(())
}
