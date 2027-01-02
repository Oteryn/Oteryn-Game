//! Parses the large embedded content before the node is ready.
//!
//! The content is compiled in, and each owner keeps it behind a `LazyLock`. Without this step the
//! first player action that needs a large document would parse it under the runtime lock or
//! inside an open transaction.

type Preload = (&'static str, fn());

/// One entry per owner of an embedded document of at least [`tests::LARGE`] bytes.
const PRELOADS: [Preload; 16] = [
    ("preload-map-facts", crate::map::facts::preload_content),
    ("preload-rope-spots", crate::map::floor::preload_content),
    (
        "preload-primal-pool",
        oteryn_gameplay_content::content::bosses::primal_closure::preload_content,
    ),
    (
        "preload-callback-areas",
        oteryn_gameplay_content::content::native_monster_callbacks::preload_content,
    ),
    (
        "preload-daily-layers",
        oteryn_gameplay_world_change::daily::preload_content,
    ),
    ("preload-world-changes", || {
        assert!(
            !oteryn_gameplay_world_change::owner::encounters::definitions().is_empty(),
            "invalid embedded world changes"
        );
    }),
    (
        "preload-ice-seals",
        oteryn_gameplay_quests::quest::ice_islands_seals::callbacks::preload_content,
    ),
    (
        "preload-area-heals",
        oteryn_gameplay_combat::creature_area_heal::preload_content,
    ),
    (
        "preload-imbuements",
        oteryn_gameplay_items::imbuement::preload_content,
    ),
    (
        "preload-look-names",
        oteryn_gameplay_items::look_names::preload_content,
    ),
    (
        "preload-tentacle-health",
        oteryn_gameplay_encounters::bosses::tentacles::native_death::preload_content,
    ),
    (
        "preload-taint-zones",
        oteryn_gameplay_encounters::soul_war_taint_teleport::preload_content,
    ),
    (
        "preload-creature-source-items",
        oteryn_gameplay_durability::durability::creature_source_items::preload_content,
    ),
    (
        "preload-dispatch",
        oteryn_gameplay_dispatch::gameplay_transport::preload_content,
    ),
    ("preload-timed-npcs", super::bundle_npcs::preload_content),
    (
        "preload-raids",
        super::super::raid_scheduler::preload_content,
    ),
];

/// The running parses. Boot continues meanwhile and joins them before the Channel starts.
pub(super) struct Running(Vec<std::io::Result<std::thread::JoinHandle<()>>>);

pub(super) fn start() -> Running {
    Running(
        PRELOADS
            .iter()
            .map(|&(name, load)| {
                oteryn_task_supervisor::spawn_thread_supervised(name, 8 * 1024 * 1024, load)
            })
            .collect(),
    )
}

impl Running {
    /// Content that does not parse refuses the boot instead of a later player action.
    pub(super) fn finish(self) -> Result<(), super::BootError> {
        // Join every thread, also after a failure.
        let mut loaded = true;
        for thread in self.0 {
            loaded &= thread.is_ok_and(|thread| thread.join().is_ok());
        }
        if loaded {
            Ok(())
        } else {
            Err(super::BootError::Readiness("embedded content"))
        }
    }
}

#[cfg(test)]
mod tests {
    use std::path::{Path, PathBuf};

    /// A smaller document parses in well under a millisecond.
    pub(super) const LARGE: u64 = 64 * 1024;

    /// Large statics that need no preload, with the reason.
    const EXEMPT: [(&str, &str); 7] = [
        // Read by the preloaded values of the same module.
        ("daily.rs", "MAP"),
        ("bundle_npcs.rs", "CELLS"),
        ("phosphorus.rs", "JOURNEY"),
        // Forced through `definitions()`.
        ("encounters.rs", "SOURCE"),
        // Read while the Channel admits its NPCs, before readiness.
        ("conditional.rs", "PLACEMENTS"),
        // An offline import tool, not part of the node.
        ("cw2_b1_import.rs", "NATIVE_ITEM_BATCH"),
        ("cw2_b1_import.rs", "PRODUCT"),
    ];

    #[test]
    fn embedded_content_preloads() {
        assert!(super::start().finish().is_ok());
    }

    fn sources(directory: &Path, found: &mut Vec<PathBuf>) -> std::io::Result<()> {
        for entry in std::fs::read_dir(directory)? {
            let path = entry?.path();
            let name = path.file_name().unwrap_or_default().to_string_lossy();
            if path.is_dir() {
                if !name.contains("tests") && name != "target" {
                    sources(&path, found)?;
                }
            } else if name.ends_with(".rs") && !name.ends_with("tests.rs") {
                found.push(path);
            }
        }
        Ok(())
    }

    /// The size of the documents that one static's text includes.
    fn included(text: &str, file: &Path) -> u64 {
        text.split("include_str!(")
            .skip(1)
            .chain(text.split("include_bytes!(").skip(1))
            .filter_map(|rest| {
                let path = rest.trim_start().strip_prefix('"')?.split('"').next()?;
                Some(std::fs::metadata(file.parent()?.join(path)).ok()?.len())
            })
            .sum()
    }

    /// The braces of the code; a quoted brace character opens and closes nothing.
    fn braces(text: &str, brace: char) -> usize {
        text.matches(brace).count() - text.matches(format!("'{brace}'").as_str()).count()
    }

    /// A new large embedded document needs an entry here or a recorded reason.
    #[test]
    fn every_large_embedded_document_is_preloaded() -> std::io::Result<()> {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let mut files = Vec::new();
        sources(&root.join("crates/gameplay"), &mut files)?;
        sources(&root.join("apps/game-server/src"), &mut files)?;
        let files = files
            .into_iter()
            .map(|file| std::fs::read_to_string(&file).map(|source| (file, source)))
            .collect::<std::io::Result<Vec<_>>>()?;
        let (mut large, mut missing) = (0, Vec::new());
        for (file, source) in &files {
            // A preload function that nothing calls would leave its content to a player action.
            if source.contains("fn preload_content() {\n") {
                let names = [file.file_stem(), file.parent().and_then(Path::file_name)];
                let called = names.into_iter().flatten().any(|name| {
                    let call = format!("{}::preload_content", name.to_string_lossy());
                    files
                        .iter()
                        .any(|(other, text)| other != file && text.contains(&call))
                });
                if !called {
                    missing.push(format!("{}: preload_content is not called", file.display()));
                }
            }
            let mut rest = source.as_str();
            while let Some(at) = rest.find("static ") {
                let indent = rest[..at].len() - rest[..at].trim_end_matches([' ', '\t']).len();
                rest = &rest[at + "static ".len()..];
                let name = rest.split(':').next().unwrap_or_default();
                if name.is_empty()
                    || !name
                        .bytes()
                        .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit() || b == b'_')
                {
                    continue;
                }
                // The item ends at the first line of its own indentation that ends with `;`.
                let end = rest
                    .match_indices(";\n")
                    .map(|(end, _)| end)
                    .find(|end| {
                        let line = rest[..*end]
                            .rfind('\n')
                            .map_or("", |start| &rest[start + 1..*end]);
                        line.len() - line.trim_start().len() <= indent + 4
                            && braces(&rest[..*end], '{') == braces(&rest[..*end], '}')
                    })
                    .unwrap_or(rest.len());
                let item = &rest[..end];
                if !item.contains("LazyLock") || included(item, file) < LARGE {
                    continue;
                }
                large += 1;
                let short = file.file_name().unwrap_or_default().to_string_lossy();
                let forced = [format!("LazyLock::force(&{name});"), format!("{name}.is_")]
                    .iter()
                    .any(|read| source.contains(read))
                    && source.contains("fn preload_content()");
                if !forced && !EXEMPT.contains(&(&short, name)) {
                    missing.push(format!("{}: {name}", file.display()));
                }
            }
        }
        assert!(large >= 15, "the scan found only {large} large documents");
        assert!(missing.is_empty(), "no preload for {missing:#?}");
        Ok(())
    }
}
