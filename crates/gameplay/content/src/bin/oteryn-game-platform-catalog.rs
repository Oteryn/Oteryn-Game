//! Offline catalogue adapter; producer.py owns validation, canonicalization and digests.
use oteryn_gameplay_content::content::{
    capture_world_project, npc_catalogue_preproduction_limits, public_content_view_with_spells,
    with_town_capability,
};
use std::{io::Write, path::Path};

/// The town list of the World map and the committed links to its Areas.
const WORLD_TOWNS: &[u8] = include_bytes!(
    "../../../../../tools/content-schema/area-authoring/samples/crystal-world-towns-00ce02a5.json"
);
const TOWN_LINKS: &[u8] =
    include_bytes!("../../../../../tools/game-platform-catalog/world-towns.json");

/// The City, region and subregion Area files of the captured project, in name order.
fn area_files(root: &Path) -> std::io::Result<Vec<Vec<u8>>> {
    let mut paths = Vec::new();
    for directory in ["areas/cities", "areas/regions"] {
        for entry in std::fs::read_dir(root.join(directory))? {
            let path = entry?.path();
            if path
                .file_name()
                .and_then(|name| name.to_str())
                .is_some_and(|name| name.starts_with("areas-") && name.ends_with(".json"))
            {
                paths.push(path);
            }
        }
    }
    paths.sort();
    paths.into_iter().map(std::fs::read).collect()
}

fn run() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<_> = std::env::args().skip(1).collect();
    // `town` is an optional ninth capability of the populated modes, off unless asked for.
    let (args, towns) = match args.as_slice() {
        [args @ .., flag] if args.len() == 4 && flag == "--towns" => (args, true),
        args => (args, false),
    };
    let (root, revision, generated_at, mode) = match args {
        [root, revision, generated_at] => (root, revision, generated_at, None),
        [root, revision, generated_at, flag]
            if flag == "--preproduction" || flag == "--testing" =>
        {
            (root, revision, generated_at, Some(flag.as_str()))
        }
        _ => return Err("usage: oteryn-game-platform-catalog <project-root> <source-revision|--inventory> <generated-at> [--preproduction|--testing [--towns]]".into()),
    };
    let root = Path::new(root);
    let parent = root
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let basename = root.file_name().ok_or("project root basename absent")?;
    let project = capture_world_project(parent, basename, npc_catalogue_preproduction_limits())?;
    let spells = parent.join("abilities/definitions");
    let view = public_content_view_with_spells(
        &project,
        &std::fs::read(spells.join("player-spells.json"))?,
        &std::fs::read(spells.join("player-spell-selection.json"))?,
    )?;
    let value = if revision == "--inventory" {
        serde_json::to_value(view.field_fingerprints())?
    } else {
        match mode {
            Some("--testing") => view.testing_input(revision, generated_at),
            Some(_) => view.preproduction_input(revision, generated_at),
            None => view.native_input(revision, generated_at),
        }
    };
    let value = if towns {
        with_town_capability(value, WORLD_TOWNS, TOWN_LINKS, &area_files(root)?)?
    } else {
        value
    };
    let mut out = std::io::stdout().lock();
    serde_json::to_writer(&mut out, &value)?;
    out.write_all(b"\n")?;
    Ok(())
}

fn main() -> std::process::ExitCode {
    match run() {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(error) => {
            eprintln!(
                "catalogue adapter refused: {}",
                error.to_string().chars().take(512).collect::<String>()
            );
            std::process::ExitCode::FAILURE
        }
    }
}
