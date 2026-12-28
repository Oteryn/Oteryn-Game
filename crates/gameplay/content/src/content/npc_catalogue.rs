//! Read-only import of existing NPC authoring data. This catalogue does not create actors,
//! execute dialogue/services, or modify the active world's Content generation.

/// The source-bound Dawnport vocation-choice NPC.
pub use service_bindings::DAWNPORT_CHOICE_NPC;

// Pinned Oressa BR revid 417244 names these four choices. Monk is a real vocation,
// but its acquisition through this NPC needs its own qualified Reference evidence.
pub use service_bindings::BASE_VOCATIONS;

use super::{
    ProjectError, ProjectEvidenceLimits, ProjectFilesystemError, ProjectFilesystemLimits,
    ProjectV2AuthoringProfile, ProjectV2Declaration, ProjectV2DefinitionRef, ProjectV2Family,
    ProjectV2Source, ProjectV2SourceIdentityBinding, WorldProject, capture_world_project,
};
pub mod grizzly_shop;
pub mod healing;
pub mod premium_services;
pub mod quest_access;
pub mod quest_shops;
pub mod replies;
pub mod rotem_valos;
mod s10_nonquest;
pub mod service;
pub mod shop_hours;
pub mod subtype_trades;
pub mod travel;
pub mod walk_terrain;
#[allow(
    unused_imports,
    reason = "read by NPC talk (NPC-TALK-1), which has no boot caller yet"
)]
pub use replies::{NpcGeneratedReplies, NpcReplyLine, NpcReplyTemplate};
#[allow(
    unused_imports,
    reason = "read by NPC talk (NPC-TALK-1), which has no boot caller yet"
)]
pub use service::{NpcEntry, NpcServiceModel};

use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet},
    ffi::OsStr,
    path::Path,
};

/// Existing repository qualification budgets, for bounded preproduction data import only.
/// They do not establish production maxima or NPC gameplay readiness.
pub fn npc_catalogue_preproduction_limits() -> ProjectFilesystemLimits {
    ProjectFilesystemLimits {
        project: ProjectEvidenceLimits {
            max_documents: 11,
            max_document_bytes: 64_000_000,
            max_total_bytes: 160_000_000,
            max_json_depth: 24,
            max_decoded_fields: 2_120_000,
            max_string_bytes: 43_000_000,
            max_locator_bytes: 160,
            max_locator_segments: 8,
            // Generated source-cohort bounds: regenerate_content.py measures the
            // already admitted normal World package; limit+1 remains rejected.
            max_reference_records: 64_955,
            max_import_records: 36,
            // #1807 adds 4 reimport states to g4-creature-crystal-1530-r1: 404, measured.
            max_reimport_states: 104 + 296 + 4,
        },
        max_entries_per_directory_scan: 32,
        // Same measured budget as the repository capture (content_world_project_repository.rs):
        // the `spawns/` family adds 4 (#1759) and the spell imports 2 more (#1534).
        // The reviewed World pins (`pins/`, WORLD-BUNDLE-CI-1) add one sibling to the package root, seen by
        // each of the 11 locator lookups: 11 more, measured.
        // Combined with #1940 NPC placement content the scan exceeded 218: one more package-root sibling seen by each of the 11 locator lookups, +11 (measured).
        // LOOP-MAP-1 (#2152) adds the `content/cyclopedia/` sibling of `world` under `content/`: +1 (measured, 230).
        // WEATHER-1 adds the `content/weather/` sibling of `world` under `content/`: +1 (measured, 231).
        // CRAFT-CONTENT-1 adds content/craft/: +1 (measured, 232).
        // QMINT3 moves the generated activity registry under content/world/ so
        // Rust and Python agree on World inputs: one sibling per11 lookups.
        max_total_directory_entries_scanned: 144 + 56 + 1 + 4 + 2 + 11 + 11 + 1 + 1 + 1 + 11,
    }
}

/// Bounded opt-in import pinned to an explicitly supplied canonical source-tree digest.
pub fn load_data_only_npc_catalogue(
    project_root: &Path,
    expected_tree_sha256: &str,
) -> Result<NpcDataCatalogue, ProjectFilesystemError> {
    if expected_tree_sha256.len() != 64
        || !expected_tree_sha256
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
    {
        return Err(ProjectError::InvalidProject(
            "NPC source-tree SHA256 must be lowercase hexadecimal",
        )
        .into());
    }
    let parent = project_root
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    let basename = project_root
        .file_name()
        .ok_or(ProjectError::InvalidProject(
            "NPC project root must name one directory",
        ))?;
    let catalogue = NpcDataCatalogue::load(parent, basename, npc_catalogue_preproduction_limits())?;
    if catalogue.source_tree_digest() != expected_tree_sha256 {
        return Err(
            ProjectError::InvalidProject("NPC catalogue source-tree digest mismatch").into(),
        );
    }
    Ok(catalogue)
}

/// Owns the validated source project and immutable indices into it. Authoring fields,
/// uncertain/defaulted classifications and provenance are retained without reinterpretation.
#[derive(Debug)]
pub struct NpcDataCatalogue {
    project: WorldProject,
    declarations: BTreeMap<ProjectV2DefinitionRef, usize>,
    profiles: BTreeMap<ProjectV2DefinitionRef, usize>,
    canonical_tree_sha256: String,
}
impl NpcDataCatalogue {
    pub fn load(
        parent: &Path,
        basename: &OsStr,
        limits: ProjectFilesystemLimits,
    ) -> Result<Self, ProjectFilesystemError> {
        let project = capture_world_project(parent, basename, limits)?;
        Ok(Self::from_project(project, limits.project)?)
    }

    /// Accept only a WorldProject already admitted by the existing parser. Canonical bytes
    /// are hashed from that same validated value, avoiding a second filesystem read/race.
    /// The digest identifies the canonical source tree, not arbitrary original whitespace.
    pub fn from_project(
        project: WorldProject,
        limits: ProjectEvidenceLimits,
    ) -> Result<Self, ProjectError> {
        let state = project.v2().ok_or(ProjectError::InvalidProject(
            "NPC catalogue requires WorldProject/v2",
        ))?;
        let mut declarations = BTreeMap::new();
        let mut referenced_profiles = BTreeSet::new();
        let mut referenced_records = BTreeSet::new();
        for declaration in &state.declarations {
            if let ProjectV2Declaration::Npc {
                dialogue, services, ..
            } = declaration
            {
                referenced_records.extend(dialogue.iter().cloned());
                referenced_records.extend(services.iter().cloned());
            }
        }
        for (index, declaration) in state.declarations.iter().enumerate() {
            let (identity, family) = match declaration {
                ProjectV2Declaration::Npc {
                    identity,
                    presentation,
                    behavior,
                    ..
                } => {
                    referenced_profiles.extend(presentation.iter().cloned());
                    referenced_profiles.extend(behavior.iter().cloned());
                    (identity, ProjectV2Family::Npc)
                }
                ProjectV2Declaration::Dialogue { identity, .. } => {
                    (identity, ProjectV2Family::Dialogue)
                }
                ProjectV2Declaration::Service { identity, .. } => {
                    (identity, ProjectV2Family::Service)
                }
                _ => continue,
            };
            let reference = ProjectV2DefinitionRef {
                family,
                key: identity.key.clone(),
                revision: identity.revision.clone(),
            };
            if family == ProjectV2Family::Npc || referenced_records.contains(&reference) {
                declarations.insert(reference, index);
            }
        }
        let profiles = state
            .authoring_profiles
            .iter()
            .enumerate()
            .filter(|(_, profile)| referenced_profiles.contains(&profile.target))
            .map(|(index, profile)| (profile.target.clone(), index))
            .collect();
        let documents = project.canonical_documents(limits)?;
        let mut digest = Sha256::new();
        for (locator, bytes) in documents.documents() {
            digest.update((locator.len() as u64).to_be_bytes());
            digest.update(locator.as_bytes());
            digest.update((bytes.len() as u64).to_be_bytes());
            digest.update(bytes);
        }
        let canonical_tree_sha256 = digest
            .finalize()
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect();
        Ok(Self {
            project,
            declarations,
            profiles,
            canonical_tree_sha256,
        })
    }
    pub fn project_revision(&self) -> &str {
        self.project.project_revision()
    }
    pub fn source_tree_digest(&self) -> &str {
        &self.canonical_tree_sha256
    }
    pub fn declaration(&self, reference: &ProjectV2DefinitionRef) -> Option<&ProjectV2Declaration> {
        self.project
            .v2()?
            .declarations
            .get(*self.declarations.get(reference)?)
    }
    pub fn profile(
        &self,
        reference: &ProjectV2DefinitionRef,
    ) -> Option<&ProjectV2AuthoringProfile> {
        self.project
            .v2()?
            .authoring_profiles
            .get(*self.profiles.get(reference)?)
    }
    pub fn records(
        &self,
    ) -> impl Iterator<Item = (&ProjectV2DefinitionRef, &ProjectV2Declaration)> {
        self.declarations.keys().filter_map(|reference| {
            self.declaration(reference)
                .map(|declaration| (reference, declaration))
        })
    }
    pub fn npc_count(&self) -> usize {
        self.count(ProjectV2Family::Npc)
    }
    pub fn dialogue_count(&self) -> usize {
        self.count(ProjectV2Family::Dialogue)
    }
    pub fn service_count(&self) -> usize {
        self.count(ProjectV2Family::Service)
    }
    pub fn profile_count(&self) -> usize {
        self.profiles.len()
    }
    fn count(&self, family: ProjectV2Family) -> usize {
        self.declarations
            .keys()
            .filter(|reference| reference.family == family)
            .count()
    }
    pub fn sources(&self) -> &[ProjectV2Source] {
        self.project
            .v2()
            .map_or(&[], |state| state.sources.as_slice())
    }
    pub fn source_identity_bindings(&self) -> &[ProjectV2SourceIdentityBinding] {
        self.project
            .v2()
            .map_or(&[], |state| state.source_identity_bindings.as_slice())
    }
}

pub const VOICE_INTERVAL: &str = "oteryn:source.npc.voice_interval_ms";
pub const VOICE_CHANCE: &str = "oteryn:source.npc.voice_chance_percent";
pub const VOICE_LINES: &str = "oteryn:source.npc.voice_lines";

pub mod weekday {
    oteryn_gameplay_domain::content_profile!(
        include_str!("../../../../../content/npcs/weekday-destinations.json"),
        rashid: [(Key, u16, u16, i8); 7],
        rashid_key: Key,
    );
    pub const RASHID: [(&str, u16, u16, i8); 7] = PROFILE.rashid;
    pub const RASHID_KEY: &str = PROFILE.rashid_key;
}
#[test]
fn weekday_destinations_loads() {
    assert!(
        weekday::RASHID
            .iter()
            .all(|(name, _, _, z)| !name.is_empty() && (0..=15).contains(z))
    );
}

pub mod service_bindings {
    oteryn_gameplay_domain::content_profile!(
        include_str!("../../../../../content/npcs/service-bindings.json"),
        dawnport_choice_npc: Key,
        base_vocations: [Key; 4],
        postman_tour_track: Key,
        targuna_cash_fare: u64,
        phoenix_preparation: Key,
        phoenix_service: Key,
        phoenix_storage: Key,
        npc: Key,
        promotion_service: Key,
        transfer_service: Key,
        transfer_route: Key,
        substring_service: Key,
    );
    pub const DAWNPORT_CHOICE_NPC: &str = PROFILE.dawnport_choice_npc;
    pub const BASE_VOCATIONS: [&str; 4] = PROFILE.base_vocations;
    pub const POSTMAN_TOUR_TRACK: &str = PROFILE.postman_tour_track;
    pub const TARGUNA_CASH_FARE: u64 = PROFILE.targuna_cash_fare;
    pub const PHOENIX_PREPARATION: &str = PROFILE.phoenix_preparation;
    pub const PHOENIX_SERVICE: &str = PROFILE.phoenix_service;
    pub const PHOENIX_STORAGE: &str = PROFILE.phoenix_storage;
    pub const NPC: &str = PROFILE.npc;
    pub const PROMOTION_SERVICE: &str = PROFILE.promotion_service;
    pub const TRANSFER_SERVICE: &str = PROFILE.transfer_service;
    pub const TRANSFER_ROUTE: &str = PROFILE.transfer_route;
    pub const SUBSTRING_SERVICE: &str = PROFILE.substring_service;
}
#[test]
fn service_bindings_loads() {
    assert!(BASE_VOCATIONS.iter().all(|v| !v.is_empty()));
    const { assert!(service_bindings::TARGUNA_CASH_FARE > 0) };
}
