//! Acceptance tests over the pinned 15.30 assets.
use oteryn_client_assets::world::{ITEM_SUPPLEMENT_MANIFEST, MANIFEST_SHA256};
use oteryn_client_assets::{
    AppearanceIndex, AssetError, AssetStore, Catalog, MAX_APPEARANCE_ID, MAX_ENTRY_CELLS,
    MAX_RESIDENT_SHEETS, Placement, SpriteLayout, SpriteSheets,
};
use std::error::Error;
use std::fs;
use std::path::{Path, PathBuf};

type TestResult = Result<(), Box<dyn Error>>;

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn manifest() -> PathBuf {
    root().join("imports/official/client-assets/15.30/manifest.json")
}

fn assets() -> PathBuf {
    root().join("content/assets/files")
}

fn load() -> Result<(AppearanceIndex, SpriteSheets), Box<dyn Error>> {
    let store = AssetStore::open_pinned(&assets(), &manifest(), MANIFEST_SHA256)?;
    let catalog = Catalog::load(&store)?;
    let index = AppearanceIndex::load(&store, &catalog)?;
    Ok((index, SpriteSheets::new(store, catalog)))
}

fn supplement_names() -> Result<Vec<String>, Box<dyn Error>> {
    let inventory: serde_json::Value = serde_json::from_slice(&fs::read(
        manifest().with_file_name(ITEM_SUPPLEMENT_MANIFEST),
    )?)?;
    inventory["files"]
        .as_array()
        .ok_or("missing supplement files")?
        .iter()
        .map(|row| {
            row["name"]
                .as_str()
                .map(str::to_owned)
                .ok_or_else(|| "missing file name".into())
        })
        .collect()
}

/// Copies the base metadata, one base sheet and the small item supplement.
fn scratch_copy(
    tag: &str,
    sheet_id: u32,
) -> Result<(PathBuf, String, Vec<String>), Box<dyn Error>> {
    let store = AssetStore::open_pinned(&assets(), &manifest(), MANIFEST_SHA256)?;
    let catalog = Catalog::load(&store)?;
    let sheets = SpriteSheets::new(store, catalog.clone());
    let sheet = sheets
        .sheet_of(sheet_id)
        .ok_or("sprite has no sheet")?
        .file
        .clone();
    let dir = std::env::temp_dir().join(format!("oteryn-assets-{}-{tag}", std::process::id()));
    fs::create_dir_all(&dir)?;
    let names = [
        "catalog-content.json".to_owned(),
        catalog.appearances_file().to_owned(),
        sheet.clone(),
    ];
    for name in &names {
        fs::copy(assets().join(name), dir.join(name))?;
    }
    for name in supplement_names()? {
        fs::copy(assets().join(&name), dir.join(name))?;
    }
    Ok((dir, sheet, names.to_vec()))
}

fn flip_first_byte(path: &Path) -> TestResult {
    let mut bytes = fs::read(path)?;
    bytes[0] ^= 0xFF;
    fs::write(path, bytes)?;
    Ok(())
}

#[test]
fn pinned_catalogue_and_appearances_load() -> TestResult {
    let (index, _) = load()?;
    assert_eq!(index.len(), 43_516 + 73);
    assert_eq!(index.max_id(), Some(55_901));
    assert_eq!(index.iter().filter(|row| row.id < 55_131).count(), 43_516);
    assert_eq!(
        index
            .iter()
            .map(|row| row.id)
            .filter(|id| *id < 55_131)
            .max(),
        Some(55_117)
    );
    Ok(())
}

#[test]
fn corrupted_files_fail_closed() -> TestResult {
    let (dir, sheet, names) = scratch_copy("corrupt", 106)?;
    let open = || AssetStore::open(&dir, &manifest());
    // Untouched copy loads.
    let catalog = Catalog::load(&open()?)?;
    let appearances = names[1].clone();
    let mut sheets = SpriteSheets::new(open()?, catalog.clone());
    assert!(sheets.cell_rgba(106, 0, 0).is_ok());

    flip_first_byte(&dir.join(&sheet))?;
    let mut sheets = SpriteSheets::new(open()?, catalog);
    assert_eq!(
        sheets.cell_rgba(106, 0, 0),
        Err(AssetError::HashMismatch { file: sheet })
    );

    flip_first_byte(&dir.join(&appearances))?;
    let catalog = Catalog::load(&open()?)?;
    assert_eq!(
        AppearanceIndex::load(&open()?, &catalog).err(),
        Some(AssetError::HashMismatch { file: appearances })
    );

    flip_first_byte(&dir.join("catalog-content.json"))?;
    assert_eq!(
        Catalog::load(&open()?).err(),
        Some(AssetError::HashMismatch {
            file: "catalog-content.json".into()
        })
    );
    fs::remove_dir_all(&dir)?;
    Ok(())
}

#[test]
fn a_hash_token_name_does_not_replace_the_manifest_check() -> TestResult {
    let dir = std::env::temp_dir().join(format!("oteryn-assets-{}-token", std::process::id()));
    fs::create_dir_all(&dir)?;
    // The file name carries the hash of the altered bytes; the manifest pins different bytes.
    let altered = b"altered sheet bytes";
    let token = {
        use std::fmt::Write as _;
        // sha256 via the pinned manifest is not needed: any 64-hex token shows the point.
        let mut text = String::new();
        for byte in altered.iter().cycle().take(32) {
            write!(text, "{byte:02x}")?;
        }
        text
    };
    let name = format!("sprites-{token}.bmp.lzma");
    fs::write(dir.join(&name), altered)?;
    let manifest_path = dir.join("manifest.json");
    fs::write(
        &manifest_path,
        format!(
            "{{\"files\":[{{\"name\":\"{name}\",\"sha256\":\"{}\"}}]}}",
            "0".repeat(64)
        ),
    )?;
    let store = AssetStore::open(&dir, &manifest_path)?;
    assert_eq!(
        store.read_verified(&name, 1024),
        Err(AssetError::HashMismatch { file: name })
    );
    assert_eq!(
        store.read_verified("absent.bmp.lzma", 1024),
        Err(AssetError::NotInManifest {
            file: "absent.bmp.lzma".into()
        })
    );
    fs::write(dir.join("unlisted.bin"), b"x")?;
    assert_eq!(
        store.read_verified("unlisted.bin", 1024),
        Err(AssetError::NotInManifest {
            file: "unlisted.bin".into()
        })
    );
    fs::remove_dir_all(&dir)?;
    Ok(())
}

#[test]
fn depth_patterns_follow_the_floor() -> TestResult {
    let (index, sheets) = load()?;
    let appearance = index.get(290).ok_or("appearance 290")?;
    assert_eq!(appearance.pattern_depth, 2);
    let ground = index.resolve(&sheets, 290, Placement::at(0, 0, 0))?;
    let seven = index.resolve(&sheets, 290, Placement::at(0, 0, 7))?;
    assert_ne!(ground.cells, seven.cells);
    let expected_ground = appearance.sprite_ids[0];
    let expected_seven = appearance.sprite_ids[(appearance.layers) as usize
        * (appearance.pattern_width * appearance.pattern_height) as usize];
    assert_eq!(ground.cells[0].sprite_id, expected_ground);
    assert_eq!(seven.cells[0].sprite_id, expected_seven);
    Ok(())
}

#[test]
fn ground_pattern_follows_position() -> TestResult {
    let (index, sheets) = load()?;
    let appearance = index.get(106).ok_or("appearance 106")?;
    assert_eq!(
        (appearance.pattern_width, appearance.pattern_height),
        (4, 4)
    );
    let a = index.resolve(&sheets, 106, Placement::at(0, 0, 0))?;
    let b = index.resolve(&sheets, 106, Placement::at(1, 0, 0))?;
    assert_ne!(a.cells, b.cells);
    // Negative coordinates wrap rather than index below zero.
    let wrapped = index.resolve(&sheets, 106, Placement::at(-1, 0, 0))?;
    let direct = index.resolve(&sheets, 106, Placement::at(3, 0, 0))?;
    assert_eq!(wrapped.cells, direct.cells);
    Ok(())
}

#[test]
fn stackable_count_selects_the_pattern() -> TestResult {
    let (index, sheets) = load()?;
    let one = index.resolve(&sheets, 130, Placement::at(0, 0, 0))?;
    let five = index.resolve(
        &sheets,
        130,
        Placement {
            count: 5,
            ..Placement::at(0, 0, 0)
        },
    )?;
    let hundred = index.resolve(
        &sheets,
        130,
        Placement {
            count: 100,
            ..Placement::at(0, 0, 0)
        },
    )?;
    assert_ne!(one.cells, five.cells);
    assert_ne!(five.cells, hundred.cells);
    assert_ne!(one.cells, hundred.cells);
    Ok(())
}

#[test]
fn a_64x64_object_resolves_to_four_offset_cells() -> TestResult {
    let (index, sheets) = load()?;
    let appearance = index.get(230).ok_or("appearance 230")?;
    let entry = index.resolve(&sheets, 230, Placement::at(0, 0, 0))?;
    assert_eq!(
        sheets.layout(appearance.sprite_ids[0])?,
        SpriteLayout::Size64x64
    );
    assert_eq!(entry.cells.len(), 4);
    let (dx, dy) = (
        appearance.displacement_x as i32,
        appearance.displacement_y as i32,
    );
    let mut offsets: Vec<(i32, i32)> = entry
        .cells
        .iter()
        .map(|cell| (cell.offset_x, cell.offset_y))
        .collect();
    offsets.sort_unstable();
    assert_eq!(
        offsets,
        vec![
            (-32 - dx, -32 - dy),
            (-32 - dx, -dy),
            (-dx, -32 - dy),
            (-dx, -dy)
        ]
    );
    Ok(())
}

#[test]
fn appearance_104_is_a_sixteen_pattern_ground() -> TestResult {
    let (index, sheets) = load()?;
    let appearance = index.get(104).ok_or("appearance 104")?;
    // Sixteen position patterns of one 32x32 cell each; one pattern is drawn per tile.
    assert_eq!(appearance.pattern_width * appearance.pattern_height, 16);
    assert!(appearance.ground);
    let mut distinct = std::collections::BTreeSet::new();
    for y in 0..4 {
        for x in 0..4 {
            let entry = index.resolve(&sheets, 104, Placement::at(x, y, 0))?;
            assert_eq!(entry.cells.len(), 1);
            distinct.insert(entry.cells[0].sprite_id);
        }
    }
    assert_eq!(distinct.len(), 16);
    Ok(())
}

#[test]
fn bad_ids_are_errors() -> TestResult {
    let (index, sheets) = load()?;
    assert_eq!(
        index.resolve(&sheets, 0, Placement::at(0, 0, 0)),
        Err(AssetError::InvalidAppearanceId { id: 0 })
    );
    assert_eq!(
        index.resolve(&sheets, 65_536, Placement::at(0, 0, 0)),
        Err(AssetError::InvalidAppearanceId { id: 65_536 })
    );
    assert_eq!(MAX_APPEARANCE_ID, 65_535);
    let unknown = (1..=MAX_APPEARANCE_ID)
        .find(|id| index.get(*id).is_none())
        .ok_or("every id is known")?;
    assert_eq!(
        index.resolve(&sheets, unknown, Placement::at(0, 0, 0)),
        Err(AssetError::UnknownAppearance { id: unknown })
    );
    assert_eq!(
        index.resolve(&sheets, 104, Placement::at(0, 0, -1)),
        Err(AssetError::InvalidFloor { floor: -1 })
    );
    Ok(())
}

#[test]
fn the_sheet_cache_evicts_the_least_recently_used() -> TestResult {
    let store = AssetStore::open_pinned(&assets(), &manifest(), MANIFEST_SHA256)?;
    let catalog = Catalog::load(&store)?;
    let mut sheets = SpriteSheets::new(store, catalog);
    let mut per_sheet: Vec<(String, u32)> = Vec::new();
    let mut id = 1_u32;
    while per_sheet.len() < MAX_RESIDENT_SHEETS + 1 {
        if let Some(descriptor) = sheets.sheet_of(id)
            && per_sheet.last().map(|(file, _)| file) != Some(&descriptor.file)
        {
            per_sheet.push((descriptor.file.clone(), id));
        }
        id += 1;
        assert!(id < 1_000_000, "not enough sheets");
    }
    for (_, sprite) in per_sheet.iter().take(MAX_RESIDENT_SHEETS) {
        sheets.cell_rgba(*sprite, 0, 0)?;
    }
    assert_eq!(sheets.resident_sheets(), MAX_RESIDENT_SHEETS);
    // Touch the first sheet so the second becomes the least recently used.
    sheets.cell_rgba(per_sheet[0].1, 0, 0)?;
    sheets.cell_rgba(per_sheet[MAX_RESIDENT_SHEETS].1, 0, 0)?;
    assert_eq!(sheets.resident_sheets(), MAX_RESIDENT_SHEETS);
    assert!(sheets.is_resident(&per_sheet[0].0));
    assert!(!sheets.is_resident(&per_sheet[1].0));
    assert!(sheets.is_resident(&per_sheet[MAX_RESIDENT_SHEETS].0));
    Ok(())
}

#[test]
fn a_sheet_decodes_within_the_bound() -> TestResult {
    let (index, mut sheets) = load()?;
    let sprite = index.get(106).ok_or("appearance 106")?.sprite_ids[0];
    let start = std::time::Instant::now();
    let cell = sheets.cell_rgba(sprite, 0, 0)?;
    let elapsed = start.elapsed();
    assert_eq!(cell.len(), 32 * 32 * 4);
    println!("sheet decode (verify + lzma + bmp): {elapsed:?}");
    // Measured about 0.1 s in release; the bound leaves room for an unoptimised test build.
    assert!(elapsed < std::time::Duration::from_secs(10), "{elapsed:?}");
    Ok(())
}

#[test]
fn no_pinned_appearance_exceeds_the_cell_cap() -> TestResult {
    let (index, sheets) = load()?;
    let mut widest = 0;
    for appearance in index.iter() {
        let (cells_per_pattern, patterns) = (
            appearance.layers as usize,
            (appearance.pattern_width * appearance.pattern_height * appearance.pattern_depth)
                as usize,
        );
        for pattern in 0..patterns {
            let mut cells = 0;
            for layer in 0..cells_per_pattern {
                let sprite = appearance.sprite_ids[pattern * cells_per_pattern + layer];
                if sprite != 0 {
                    let (x, y) = sheets.layout(sprite)?.cells();
                    cells += (x * y) as usize;
                }
            }
            widest = widest.max(cells);
        }
    }
    println!("widest pinned entry: {widest} cells; cap {MAX_ENTRY_CELLS}");
    assert!(widest <= MAX_ENTRY_CELLS);
    Ok(())
}

#[test]
fn the_default_outfit_resolves_facing_each_direction() -> TestResult {
    let (index, mut sheets) = load()?;
    let outfit = index.outfit(128).ok_or("look type 128 missing")?;
    assert!(outfit.pattern_width >= 4);
    let mut seen = Vec::new();
    for direction in 0..4 {
        let entry = index.resolve_outfit(&sheets, 128, direction)?;
        assert!(!entry.cells.is_empty());
        for cell in &entry.cells {
            assert_eq!(
                sheets
                    .cell_rgba(cell.sprite_id, cell.cell_x, cell.cell_y)?
                    .len(),
                32 * 32 * 4
            );
        }
        seen.push(entry.cells[0].sprite_id);
    }
    seen.dedup();
    assert_eq!(seen.len(), 4, "each direction has its own sprite");
    assert!(matches!(
        index.resolve_outfit(&sheets, 0, 2),
        Err(AssetError::UnknownAppearance { id: 0 })
    ));
    Ok(())
}

#[test]
fn captured_items_resolve_with_visible_sprites() -> TestResult {
    let capture: serde_json::Value = serde_json::from_slice(&fs::read(
        root().join("docs/reference/content-prep/client-items-20261225/appearances.json"),
    )?)?;
    let items = capture["items"].as_object().ok_or("missing items")?;
    assert_eq!(items.len(), 73);
    let (index, mut sheets) = load()?;

    let mut sprites = std::collections::BTreeSet::new();
    for key in items.keys() {
        let id = key.parse()?;
        let frames = index.resolve_frames(&sheets, id, Placement::at(0, 0, 7))?;
        assert!(!frames.is_empty() && frames.iter().all(|frame| !frame.cells.is_empty()));
        let appearance = index.get(id).ok_or("missing captured item")?;
        assert!(!appearance.sprite_ids.is_empty());
        for &sprite in &appearance.sprite_ids {
            sprites.insert(sprite);
            let rgba = sheets.cell_rgba(sprite, 0, 0)?;
            assert!(
                rgba.as_chunks::<4>().0.iter().any(|pixel| pixel[3] != 0),
                "item {id}, sprite {sprite}"
            );
        }
    }

    assert_eq!(sprites.len(), 129);
    Ok(())
}

#[test]
fn supplement_manifest_and_every_file_are_required_and_verified() -> TestResult {
    let (dir, _, _) = scratch_copy("supplement", 106)?;
    let path = dir.join("manifest.json");
    fs::copy(manifest(), &path)?;
    let extra = dir.join(ITEM_SUPPLEMENT_MANIFEST);
    let read = || {
        let store = AssetStore::open_pinned(&dir, &path, MANIFEST_SHA256)?;
        AppearanceIndex::load(&store, &Catalog::load(&store)?)
    };
    fs::copy(manifest().with_file_name(ITEM_SUPPLEMENT_MANIFEST), &extra)?;
    read()?;
    let mut files = supplement_names()?;
    assert_eq!(files.len(), 6);
    files.push(ITEM_SUPPLEMENT_MANIFEST.into());
    for name in files {
        let file = dir.join(&name);
        let label = if file == extra {
            file.display().to_string()
        } else {
            name
        };
        flip_first_byte(&file)?;
        assert_eq!(
            read().err(),
            Some(AssetError::HashMismatch {
                file: label.clone()
            })
        );
        flip_first_byte(&file)?;
        let hidden = dir.join("hidden");
        fs::rename(&file, &hidden)?;
        assert!(matches!(read(), Err(AssetError::Io { file, .. }) if file == label));
        fs::rename(hidden, file)?;
    }
    fs::remove_dir_all(dir)?;
    Ok(())
}

#[test]
fn item_supplement_cannot_shadow_objects_or_sprite_ranges() -> TestResult {
    use serde_json::json;
    let (dir, _, _) = scratch_copy("duplicate", 106)?;
    let catalog_path = dir.join("catalog-content.json");
    fs::copy(
        manifest().with_file_name(ITEM_SUPPLEMENT_MANIFEST),
        dir.join(ITEM_SUPPLEMENT_MANIFEST),
    )?;
    // Pin each test catalogue independently, retaining the real appearance hashes.
    let fixture = |rows: serde_json::Value| -> Result<AssetStore, Box<dyn Error>> {
        let bytes = serde_json::to_vec(&rows)?;
        fs::write(&catalog_path, &bytes)?;
        let mut inventory: serde_json::Value = serde_json::from_slice(&fs::read(manifest())?)?;
        let entry = inventory["files"]
            .as_array_mut()
            .ok_or("missing files")?
            .iter_mut()
            .find(|file| file["name"] == "catalog-content.json")
            .ok_or("missing catalogue")?;
        entry["sha256"] = oteryn_client_assets::text_sha256(&bytes).into();
        entry["bytes"] = bytes.len().into();
        let path = dir.join("manifest.json");
        fs::write(&path, serde_json::to_vec(&inventory)?)?;
        Ok(AssetStore::open(&dir, &path)?)
    };
    let primary = json!({"type":"appearances", "file":"item-appearances-20261225.dat"});
    let store = fixture(json!([primary]))?;
    assert!(matches!(
        AppearanceIndex::load(&store, &Catalog::load(&store)?),
        Err(AssetError::Malformed { reason, .. }) if reason == "duplicate appearance id 55131"
    ));
    let overlap = json!({"type":"sprite", "file":"overlap.bmp.lzma", "spritetype":0,
        "firstspriteid":246621, "lastspriteid":246622});
    assert!(matches!(
        Catalog::load(&fixture(json!([primary, overlap]))?),
        Err(AssetError::Malformed { reason, .. }) if reason.contains("overlapping sprite ranges")
    ));
    fs::remove_dir_all(dir)?;
    Ok(())
}

#[test]
fn captured_items_resolve_with_visible_sprites() -> TestResult {
    let capture: serde_json::Value = serde_json::from_slice(&fs::read(
        root().join("docs/reference/content-prep/client-items-20261225/appearances.json"),
    )?)?;
    let items = capture["items"].as_object().ok_or("missing items")?;
    assert_eq!(items.len(), 73);
    let (index, mut sheets) = load()?;

    let mut sprites = std::collections::BTreeSet::new();
    for key in items.keys() {
        let id = key.parse()?;
        let frames = index.resolve_frames(&sheets, id, Placement::at(0, 0, 7))?;
        assert!(!frames.is_empty() && frames.iter().all(|frame| !frame.cells.is_empty()));
        let appearance = index.get(id).ok_or("missing captured item")?;
        assert!(!appearance.sprite_ids.is_empty());
        for &sprite in &appearance.sprite_ids {
            sprites.insert(sprite);
            let rgba = sheets.cell_rgba(sprite, 0, 0)?;
            assert!(
                rgba.chunks_exact(4).any(|pixel| pixel[3] != 0),
                "item {id}, sprite {sprite}"
            );
        }
    }

    assert_eq!(sprites.len(), 129);
    Ok(())
}

#[test]
fn supplement_manifest_and_every_file_are_required_and_verified() -> TestResult {
    let (dir, _, _) = scratch_copy("supplement", 106)?;
    let path = dir.join("manifest.json");
    fs::copy(manifest(), &path)?;
    let extra = dir.join(ITEM_SUPPLEMENT_MANIFEST);
    let read = || {
        let store = AssetStore::open_pinned(&dir, &path, MANIFEST_SHA256)?;
        AppearanceIndex::load(&store, &Catalog::load(&store)?)
    };
    fs::copy(manifest().with_file_name(ITEM_SUPPLEMENT_MANIFEST), &extra)?;
    read()?;
    let mut files = supplement_names()?;
    assert_eq!(files.len(), 6);
    files.push(ITEM_SUPPLEMENT_MANIFEST.into());
    for name in files {
        let file = dir.join(&name);
        let label = if file == extra {
            file.display().to_string()
        } else {
            name
        };
        flip_first_byte(&file)?;
        assert_eq!(
            read().err(),
            Some(AssetError::HashMismatch {
                file: label.clone()
            })
        );
        flip_first_byte(&file)?;
        let hidden = dir.join("hidden");
        fs::rename(&file, &hidden)?;
        assert!(matches!(read(), Err(AssetError::Io { file, .. }) if file == label));
        fs::rename(hidden, file)?;
    }
    fs::remove_dir_all(dir)?;
    Ok(())
}

#[test]
fn item_supplement_cannot_shadow_objects_or_sprite_ranges() -> TestResult {
    use serde_json::json;
    let (dir, _, _) = scratch_copy("duplicate", 106)?;
    let catalog_path = dir.join("catalog-content.json");
    fs::copy(
        manifest().with_file_name(ITEM_SUPPLEMENT_MANIFEST),
        dir.join(ITEM_SUPPLEMENT_MANIFEST),
    )?;
    // Pin each test catalogue independently, retaining the real appearance hashes.
    let fixture = |rows: serde_json::Value| -> Result<AssetStore, Box<dyn Error>> {
        let bytes = serde_json::to_vec(&rows)?;
        fs::write(&catalog_path, &bytes)?;
        let mut inventory: serde_json::Value = serde_json::from_slice(&fs::read(manifest())?)?;
        let entry = inventory["files"]
            .as_array_mut()
            .ok_or("missing files")?
            .iter_mut()
            .find(|file| file["name"] == "catalog-content.json")
            .ok_or("missing catalogue")?;
        entry["sha256"] = oteryn_client_assets::text_sha256(&bytes).into();
        entry["bytes"] = bytes.len().into();
        let path = dir.join("manifest.json");
        fs::write(&path, serde_json::to_vec(&inventory)?)?;
        Ok(AssetStore::open(&dir, &path)?)
    };
    let primary = json!({"type":"appearances", "file":"item-appearances-20261225.dat"});
    let store = fixture(json!([primary]))?;
    assert!(matches!(
        AppearanceIndex::load(&store, &Catalog::load(&store)?),
        Err(AssetError::Malformed { reason, .. }) if reason == "duplicate appearance id 55131"
    ));
    let overlap = json!({"type":"sprite", "file":"overlap.bmp.lzma", "spritetype":0,
        "firstspriteid":246621, "lastspriteid":246622});
    assert!(matches!(
        Catalog::load(&fixture(json!([primary, overlap]))?),
        Err(AssetError::Malformed { reason, .. }) if reason.contains("overlapping sprite ranges")
    ));
    fs::remove_dir_all(dir)?;
    Ok(())
}
