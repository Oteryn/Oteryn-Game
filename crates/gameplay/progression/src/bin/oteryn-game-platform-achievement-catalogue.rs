//! Offline adapter for the private G-4 Game Catalog artifact.
use oteryn_error_codes::{Level, Line, emit};
use oteryn_gameplay_progression::achievement_catalogue::VersionedCatalogue;
use serde::Serialize;
use std::io::{self, Write};

#[derive(Serialize)]
struct Achievement<'a> {
    achievement_id: &'a str,
    name: &'a str,
    version: &'a str,
    featureable: bool,
}

#[derive(Serialize)]
struct Artifact<'a> {
    contract_version: u8,
    source_revision: &'a str,
    catalogue_revision: &'a str,
    achievements: Vec<Achievement<'a>>,
}

fn catalogue_artifact<'a>(catalogue: &'a VersionedCatalogue, source: &'a str) -> Artifact<'a> {
    let achievements = catalogue
        .entries
        .iter()
        .map(|(id, entry)| Achievement {
            achievement_id: id,
            name: &entry.name,
            version: &entry.revision,
            featureable: entry.is_public_active(),
        })
        .collect();
    Artifact {
        contract_version: 1,
        source_revision: source,
        catalogue_revision: &catalogue.revision,
        achievements,
    }
}

fn run() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<_> = std::env::args().skip(1).collect();
    let [source] = args.as_slice() else {
        return Err("usage: oteryn-game-platform-achievement-catalogue <source-revision>".into());
    };
    let catalogue = VersionedCatalogue::embedded().map_err(|error| format!("{error:?}"))?;
    let mut output = io::stdout().lock();
    serde_json::to_writer(&mut output, &catalogue_artifact(&catalogue, source))?;
    output.write_all(b"\n")?;
    Ok(())
}

fn main() -> std::process::ExitCode {
    match run() {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(error) => {
            let detail = error.to_string();
            let line = Line::new(Level::Error, "progression", "achievement_catalogue_refused")
                .detail(&detail);
            emit("oteryn-game-platform-achievement-catalogue", &line);
            std::process::ExitCode::FAILURE
        }
    }
}
