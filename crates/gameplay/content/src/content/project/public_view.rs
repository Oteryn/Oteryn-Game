//! Read-only public projection of the exact graph admitted by the server's CONTENT loader.
//! No donor documents, migration shards or display names are parsed as native authority.
use super::*;
use crate::content::spell_data::{ManaCost, executable_catalog};
use crate::content::{
    REFERENCE_ITEM_MAX_NAME_BYTES, REFERENCE_LOOT_PROBABILITY_PPM_SCALE, ReferenceItemField,
};
use serde_json::{Value, json};

pub const CATALOG_CAPABILITIES: [&str; 8] = [
    "achievement",
    "creature",
    "creature_loot",
    "item",
    "npc",
    "npc_shop",
    "quest",
    "spell",
];

const WIRE_MAX_STRING_BYTES: usize = 2_048;
const WIRE_MAX_ARRAY_ENTRIES: usize = 200_000;
const WIRE_MAX_RELATIONS: usize = 1_000_000;
const WIRE_MAX_FILE_BYTES: usize = 256 * 1024 * 1024;
// Each capability gets a work limit independent of the shared wire row/byte
// limits. Shared definitions can fan out even if no candidate makes a row.
const MAX_RELATION_CANDIDATES_PER_CAPABILITY: usize = 2 * WIRE_MAX_RELATIONS;
// Covers the fixed v1 preproduction envelope, manifests, digests and final newline.
const WIRE_ENVELOPE_BYTES: usize = 2_048;

// These are the v1 carrier bounds enforced by the producer. The native graph
// can admit wider values and stays intact when the public view omits them.
fn wire_key(key: &str) -> bool {
    fn segment(value: &str) -> bool {
        value.as_bytes().first().is_some_and(u8::is_ascii_lowercase)
            && value.bytes().all(|byte| {
                byte.is_ascii_lowercase() || byte.is_ascii_digit() || b"_.-".contains(&byte)
            })
    }
    key.len() <= WIRE_MAX_STRING_BYTES
        && key
            .split_once(':')
            .is_some_and(|(namespace, local)| segment(namespace) && segment(local))
}

fn wire_revision(revision: &str) -> bool {
    let lower = revision.to_ascii_lowercase();
    !revision.is_empty()
        && revision.len() <= 512
        && revision.bytes().all(|byte| byte.is_ascii_graphic())
        && !["fixture", "synthetic", "evidence", "test-only"]
            .iter()
            .any(|marker| lower.contains(marker))
        && !lower
            .split([':', '.', '/', '_', '-'])
            .any(|part| part == "test")
}

fn wire_source_text(text: &str) -> bool {
    !text.is_empty()
        && text.len() <= WIRE_MAX_STRING_BYTES
        && text.trim() == text
        && !text.chars().any(char::is_control)
}

fn project_creature_fields(profile: &ProjectV2CreatureAuthoring, data: &mut Value) -> bool {
    let mut complete = true;
    // The v1 creature payload exposes the display name. The authored plural is unsupported.
    if let Some(ProjectV2CreatureDetails { display_name, .. }) = profile.details.as_deref() {
        if wire_source_text(display_name) {
            data["name"] = json!(display_name);
        } else {
            complete = false;
        }
    }
    for (field, value) in [
        ("health", profile.health),
        ("experience", profile.experience),
        ("speed", profile.speed.map(u64::from)),
        ("armor", profile.armor.map(u64::from)),
    ] {
        if let Some(value) = value {
            if let Ok(value) = i64::try_from(value) {
                data[field] = json!(value);
            } else {
                complete = false;
            }
        }
    }
    // Preserve a list only when every member can be represented exactly.
    if !profile.resistances.is_empty() {
        if profile.resistances.len() <= WIRE_MAX_ARRAY_ENTRIES
            && profile.resistances.iter().all(|entry| {
                wire_source_text(&entry.damage_type)
                    && i64::try_from(entry.percent.denominator).is_ok()
            })
        {
            data["resistances"] = json!(profile.resistances);
        } else {
            complete = false;
        }
    }
    if !profile.immunities.is_empty() {
        if profile.immunities.len() <= WIRE_MAX_ARRAY_ENTRIES
            && profile.immunities.iter().all(|text| wire_source_text(text))
        {
            data["immunities"] = json!(profile.immunities);
        } else {
            complete = false;
        }
    }
    complete
}

/// Public projection and private coverage evidence from one admitted WorldProject.
#[derive(Debug, Serialize)]
pub struct PublicContentView {
    pub entities: Vec<Value>,
    pub relations: Vec<Value>,
    /// Local coverage evidence, never included in the Platform artifact (may name hidden keys).
    #[serde(skip)]
    pub coverage: Vec<PublicContentCoverage>,
    #[serde(skip)]
    pub field_inventory: BTreeSet<String>,
    #[serde(skip)]
    incomplete: BTreeSet<&'static str>,
}

#[derive(Debug)]
pub struct PublicContentCoverage {
    pub key: String,
    pub category: String,
    pub disposition: &'static str,
    pub reason: &'static str,
}

impl PublicContentView {
    /// Compact review fixture: any populated new field or category changes its fingerprint.
    /// Values are excluded except extensible candidate field names, which need review too.
    pub fn field_fingerprints(&self) -> BTreeMap<String, String> {
        use sha2::{Digest, Sha256};
        let mut groups = BTreeMap::<String, Sha256>::new();
        for path in &self.field_inventory {
            let group = if path.starts_with("item_authoring.") {
                "item_authoring".to_owned()
            } else {
                path.split('.').take(2).collect::<Vec<_>>().join(".")
            };
            let digest = groups.entry(group).or_default();
            digest.update(path.as_bytes());
            digest.update(b"\n");
        }
        groups
            .into_iter()
            .map(|(group, digest)| {
                (
                    group,
                    digest
                        .finalize()
                        .iter()
                        .map(|byte| format!("{byte:02x}"))
                        .collect(),
                )
            })
            .collect()
    }
    /// Emit the locked v1 artifact, with capabilities gated on Platform validation.
    pub fn native_input(&self, source_revision: &str, generated_at: &str) -> Value {
        self.catalog_input(source_revision, generated_at, false)
    }

    /// Emit the opt-in profile for offline compatibility under export contract §16.
    pub fn preproduction_input(&self, source_revision: &str, generated_at: &str) -> Value {
        self.catalog_input(source_revision, generated_at, true)
    }

    /// Emit the opt-in profile's records under the epoch which consumers may activate
    /// outside production.
    pub fn testing_input(&self, source_revision: &str, generated_at: &str) -> Value {
        let mut input = self.preproduction_input(source_revision, generated_at);
        input["authority_epoch"] = json!("testing-1");
        input
    }

    fn catalog_input(
        &self,
        source_revision: &str,
        generated_at: &str,
        preproduction: bool,
    ) -> Value {
        let entities: Vec<_> = self
            .entities
            .iter()
            .filter(|row| preproduction && is_catalogue_entity(row))
            .collect();
        let relations = if preproduction {
            self.relations.as_slice()
        } else {
            &[]
        };
        let supported: BTreeSet<_> = entities
            .iter()
            .copied()
            .chain(relations)
            .filter_map(|row| row["capability_id"].as_str())
            .collect();
        json!({
            "authority_epoch": "preproduction-unallocated",
            "source_revision": source_revision,
            "generated_at": generated_at,
            "ruleset_id": "oteryn:ruleset.public-catalog-candidate",
            "content_profile_id": "oteryn:profile.public-content-view-v1",
            "required_capabilities": [],
            "capability_manifest": CATALOG_CAPABILITIES.map(|id| json!({
                "capability_id":id,"support":if supported.contains(id) { "supported" } else { "unsupported" }
            })),
            "completeness_manifest": CATALOG_CAPABILITIES.map(|id| json!({
                "capability_id":id,"state":if !supported.contains(id) { "unknown" }
                    else if self.incomplete.contains(id) { "partial" } else { "complete" }
            })),
            "entities": entities, "relations": relations, "tombstones": []
        })
    }
}

/// The committed links from a World map town to its catalogue slug and Area.
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct TownLinks {
    schema: String,
    definition_revision: String,
    #[serde(rename = "notes")]
    _notes: String,
    towns: Vec<TownLink>,
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct TownLink {
    town_id: u16,
    name: String,
    slug: String,
    area: Option<TownArea>,
    #[serde(rename = "evidence")]
    _evidence: String,
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct TownArea {
    key: String,
    source_id: u64,
}

/// Add the optional ninth capability, `town`, to a populated export (export contract §16).
///
/// `world_towns` is the town list of the World map, `links` the committed table
/// `tools/game-platform-catalog/world-towns.json` and `areas` the City, region and subregion
/// Area files. The table must name exactly the towns of the map, and every linked Area must
/// exist. Nothing calls this without an explicit switch.
pub fn with_town_capability(
    mut input: Value,
    world_towns: &[u8],
    links: &[u8],
    areas: &[Vec<u8>],
) -> Result<Value, ProjectError> {
    const REFUSED: ProjectError = ProjectError::InvalidProject("public view world towns refused");
    const MAX_NAME_BYTES: usize = 256;
    const MAX_KEY_BYTES: usize = 512;

    // Area key -> its level, client source id and the engine town it records, if any.
    let mut known = BTreeMap::new();
    for document in areas {
        let document: Value = serde_json::from_slice(document).map_err(|_| REFUSED)?;
        if document["schema"] != "OTERYN_AREA_AUTHORING/candidate-1" {
            return Err(REFUSED);
        }
        for area in document["areas"].as_array().ok_or(REFUSED)? {
            let key = area["identity"]["key"].as_str().ok_or(REFUSED)?;
            let level = area["kind"].as_str().ok_or(REFUSED)?;
            let source = &area["provenance"];
            let engine_town = source["hometown"]["engine_town"]["town_id"].as_u64();
            let facts = (level.to_owned(), source["source_id"].as_u64(), engine_town);
            if known.insert(key.to_owned(), facts).is_some() {
                return Err(REFUSED);
            }
        }
    }

    let world: Value = serde_json::from_slice(world_towns).map_err(|_| REFUSED)?;
    let mut expected = BTreeMap::new();
    for town in world["towns"].as_array().ok_or(REFUSED)? {
        let id = town["town_id"].as_u64().ok_or(REFUSED)?;
        let name = town["name"].as_str().ok_or(REFUSED)?;
        if expected.insert(id, name).is_some() {
            return Err(REFUSED);
        }
    }

    let links: TownLinks = serde_json::from_slice(links).map_err(|_| REFUSED)?;
    if links.schema != "OTERYN_CATALOG_WORLD_TOWNS/v1"
        || !wire_revision(&links.definition_revision)
        || links.towns.is_empty()
    {
        return Err(REFUSED);
    }
    let (mut keys, mut names, mut used) = (BTreeSet::new(), BTreeSet::new(), BTreeSet::new());
    let mut rows = Vec::new();
    for link in &links.towns {
        let key = format!("oteryn:town.{}", link.slug);
        if expected.remove(&u64::from(link.town_id)) != Some(link.name.as_str())
            || link.slug.is_empty()
            || !wire_key(&key)
            || key.len() > MAX_KEY_BYTES
            || !wire_source_text(&link.name)
            || link.name.len() > MAX_NAME_BYTES
            || !names.insert(link.name.as_str())
        {
            return Err(REFUSED);
        }
        let mut data = json!({
            "payload_revision":1,"definition_revision":links.definition_revision,
            "town_id":link.town_id,"name":link.name,
        });
        if let Some(area) = &link.area {
            let (level, source_id, engine_town) = known.get(&area.key).ok_or(REFUSED)?;
            let slug = area
                .key
                .strip_prefix("oteryn:content.area.")
                .and_then(|rest| rest.strip_prefix(level.as_str()))
                .and_then(|rest| rest.strip_prefix('.'))
                .ok_or(REFUSED)?;
            if !matches!(level.as_str(), "city" | "region" | "subregion")
                || slug.is_empty()
                || !slug
                    .bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
                || area.key.len() > MAX_KEY_BYTES
                || *source_id != Some(area.source_id)
                || engine_town.is_some_and(|id| id != u64::from(link.town_id))
                || !used.insert(area.key.as_str())
            {
                return Err(REFUSED);
            }
            data["area_key"] = json!(area.key);
        }
        if !keys.insert(key.clone()) {
            return Err(REFUSED);
        }
        rows.push(json!({"type":"town","content_key":key,"capability_id":"town","data":data}));
    }
    // A town of the map without a row would make the export incomplete.
    if !expected.is_empty() {
        return Err(REFUSED);
    }
    for (field, added) in [
        (
            "capability_manifest",
            vec![json!({"capability_id":"town","support":"supported"})],
        ),
        (
            "completeness_manifest",
            vec![json!({"capability_id":"town","state":"complete"})],
        ),
        ("entities", rows),
    ] {
        input[field].as_array_mut().ok_or(REFUSED)?.extend(added);
    }
    Ok(input)
}

fn is_catalogue_entity(row: &Value) -> bool {
    matches!(
        row["capability_id"].as_str(),
        Some("item" | "creature" | "npc" | "spell")
    )
}

/// `candidate:spell/rune/x` is published as `oteryn:spell.rune.x`; the v1 key has no `/`.
fn spell_wire_key(key: &str) -> Option<String> {
    let slug = key.strip_prefix("candidate:spell/")?;
    Some(format!("oteryn:spell.{}", slug.replace('/', "."))).filter(|key| wire_key(key))
}

/// The spells a player can cast, as the server's cast book admits them (export contract §16).
/// An identity whose words select another spell is not castable and is not a source record.
/// The flag reports a castable spell which v1 cannot carry.
fn public_spell_rows(catalog: &[u8], selection: &[u8]) -> Result<(Vec<Value>, bool), ProjectError> {
    use sha2::{Digest, Sha256};
    const REFUSED: ProjectError =
        ProjectError::InvalidProject("public view player spell catalogue refused");
    let hex = |bytes: &[u8]| -> String {
        Sha256::digest(bytes)
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect()
    };
    let catalog = executable_catalog::compile(catalog, &hex(catalog)).map_err(|_| REFUSED)?;
    let selections =
        executable_catalog::compile_source_selection(selection, &hex(selection), &catalog)
            .map_err(|_| REFUSED)?;
    let book = catalog
        .clone()
        .into_spell_book_with_selections(&selections)
        .map_err(|_| REFUSED)?;
    let headers: BTreeMap<_, _> = catalog
        .entries
        .iter()
        .map(|entry| (entry.header.identity.key.as_str(), &entry.header))
        .collect();
    let mut rows = Vec::new();
    let mut omitted = false;
    for (index, spell) in book.spells.iter().enumerate() {
        if book.inactive_aliases.contains(&index) {
            continue;
        }
        let header = *headers.get(spell.key.as_str()).ok_or(REFUSED)?;
        let Some(key) = spell_wire_key(&spell.key).filter(|_| {
            wire_revision(&header.identity.revision)
                && wire_source_text(&header.name)
                && header.words.as_deref().is_none_or(wire_source_text)
                && header
                    .groups
                    .iter()
                    .all(|group| wire_source_text(&group.group))
        }) else {
            omitted = true;
            continue;
        };
        let mut vocations = header.requirements.vocations.clone();
        vocations.sort();
        vocations.dedup();
        let groups: Vec<_> = header
            .groups
            .iter()
            .map(|group| json!({"group":group.group,"cooldown_ms":group.cooldown_ms}))
            .collect();
        let mut data = json!({
            "payload_revision":1,"definition_revision":header.identity.revision,
            "name":header.name,"carrier":header.carrier,"vocations":vocations,
            "level":spell.level,"premium":spell.premium,
            "wheel_unlock":header.requirements.wheel_unlock == Some(true),
            "soul":spell.soul,"cooldown_ms":header.cooldown_ms,"groups":groups,
        });
        match &spell.carrier {
            crate::content::spell_data::Carrier::Instant { words, .. } => {
                data["words"] = json!(words);
            }
            crate::content::spell_data::Carrier::Rune { magic_level, .. } => {
                data["magic_level"] = json!(magic_level);
            }
        }
        // A cost taken from the summoned or convinced creature has no single public value.
        let creature_priced = header
            .execution
            .native_behavior
            .as_ref()
            .is_some_and(|behavior| {
                behavior.parameters["mana"]["source"] == "creature_type_mana_cost"
            });
        if !creature_priced {
            // A percentage cost is not in this payload revision.
            let ManaCost::Fixed(mana) = spell.mana else {
                omitted = true;
                continue;
            };
            data["mana"] = json!(mana);
        }
        rows.push(json!({"type":"spell","content_key":key,"capability_id":"spell","data":data}));
    }
    Ok((rows, omitted))
}

fn wire_row_bytes(row: &Value) -> Result<usize, ProjectError> {
    // Charge one byte per row for its array separator.
    serde_json::to_vec(row)
        .map(|bytes| bytes.len() + 1)
        .map_err(|error| ProjectError::InvalidJson(error.to_string()))
}

fn push_relation(
    relations: &mut Vec<Value>,
    remaining_bytes: &mut usize,
    row: Value,
) -> Result<bool, ProjectError> {
    let bytes = wire_row_bytes(&row)?;
    if relations.len() == WIRE_MAX_RELATIONS || bytes > *remaining_bytes {
        return Ok(false);
    }
    *remaining_bytes -= bytes;
    relations.push(row);
    Ok(true)
}

fn inventory(value: &Value, path: &str, output: &mut BTreeSet<String>) {
    match value {
        Value::Object(fields) => {
            for (key, value) in fields {
                let next = format!("{path}.{key}");
                output.insert(next.clone());
                if key == "field_path" {
                    output.insert(format!("{next}={value}"));
                }
                inventory(value, &next, output);
            }
        }
        Value::Array(values) => {
            for value in values {
                inventory(value, &format!("{path}[]"), output);
            }
        }
        _ => {}
    }
}

fn project_json<T: Serialize>(value: &T) -> Result<Value, ProjectError> {
    serde_json::to_value(value).map_err(|error| ProjectError::InvalidJson(error.to_string()))
}

fn entity(kind: &str, key: &str, revision: &str, source: &Value, fields: &[&str]) -> Value {
    let mut data = serde_json::Map::new();
    data.insert("payload_revision".into(), json!(1));
    data.insert("definition_revision".into(), json!(revision));
    for field in fields {
        if let Some(value) = source.get(field) {
            data.insert((*field).into(), value.clone());
        }
    }
    json!({"type":kind,"content_key":key,"capability_id":kind,"data":data})
}

// The wire identity is shared across capabilities. Omit every claimant of an
// ambiguous key so downstream relations cannot bind to an arbitrary definition.
fn omit_ambiguous_rows(
    rows: &mut Vec<Value>,
    key_field: &str,
    incomplete: &mut BTreeSet<&'static str>,
) -> BTreeSet<String> {
    let mut observed = BTreeSet::new();
    let mut ambiguous = BTreeSet::new();
    for row in rows.iter() {
        if let Some(key) = row[key_field].as_str()
            && !observed.insert(key)
        {
            ambiguous.insert(key.to_owned());
        }
    }
    rows.retain(|row| {
        if row[key_field]
            .as_str()
            .is_some_and(|key| ambiguous.contains(key))
        {
            if let Some(cap) = CATALOG_CAPABILITIES
                .into_iter()
                .find(|cap| row["capability_id"] == *cap)
            {
                incomplete.insert(cap);
            }
            return false;
        }
        true
    });
    ambiguous
}

/// Consume an already validated immutable WorldProject. The server and tools share
/// capture_world_project / ProjectSnapshot::parse; there is deliberately no JSON input here.
pub fn public_content_view(project: &WorldProject) -> Result<PublicContentView, ProjectError> {
    project_view(project, Vec::new(), false)
}

/// [`public_content_view`] plus the player spells, which are admitted outside the WorldProject
/// by the executable spell catalogue compiler and its pinned source selection.
pub fn public_content_view_with_spells(
    project: &WorldProject,
    catalog: &[u8],
    selection: &[u8],
) -> Result<PublicContentView, ProjectError> {
    let (spells, omitted) = public_spell_rows(catalog, selection)?;
    project_view(project, spells, omitted)
}

fn project_view(
    project: &WorldProject,
    spells: Vec<Value>,
    spells_omitted: bool,
) -> Result<PublicContentView, ProjectError> {
    let mut view = PublicContentView {
        entities: Vec::new(),
        relations: Vec::new(),
        coverage: Vec::new(),
        field_inventory: BTreeSet::new(),
        incomplete: BTreeSet::new(),
    };
    let state = project
        .v2
        .as_ref()
        .ok_or(ProjectError::InvalidProject("public view requires v2"))?;
    let profiles: BTreeMap<_, _> = state
        .authoring_profiles
        .iter()
        .map(|profile| {
            let target = &profile.target;
            (
                (target.family, target.key.as_str(), target.revision.as_str()),
                &profile.data,
            )
        })
        .collect();
    let mut loot = BTreeMap::new();
    for record in &project.reference.records {
        let raw = project_json(record)?;
        let identity = record.identity();
        let profile_key = (
            ProjectV2Family::from_reference(&identity.family)?,
            identity.key.as_str(),
            identity.revision.as_str(),
        );
        inventory(
            &raw,
            &format!("reference.{}", identity.family),
            &mut view.field_inventory,
        );
        let kind = match record {
            ProjectReferenceRecord::Item {
                client_projection: ProjectionDocument::ClientSafe,
                ..
            } => Some("item"),
            ProjectReferenceRecord::Creature {
                client_projection: ProjectionDocument::ClientSafe,
                ..
            } => Some("creature"),
            ProjectReferenceRecord::Item { .. } => {
                view.incomplete.insert("item");
                None
            }
            ProjectReferenceRecord::Creature { .. } => {
                view.incomplete.insert("creature");
                None
            }
            ProjectReferenceRecord::Ability { .. } => match profiles.get(&profile_key) {
                Some(ProjectV2AuthoringProfileData::Ability(profile))
                    if profile.incantation.is_some() =>
                {
                    Some("spell")
                }
                _ => None,
            },
            ProjectReferenceRecord::Loot {
                algorithm, entries, ..
            } => {
                let conditional = matches!(
                    profiles.get(&profile_key),
                    Some(ProjectV2AuthoringProfileData::Loot(profile))
                        if profile.entries.iter().any(|entry| entry.skip_later_same_item_after_success)
                );
                let wire_eligible =
                    matches!(algorithm, LootAlgorithmDocument::IndependentBernoulliPpm)
                        && !conditional
                        && entries.iter().all(|entry| {
                            entry.children.is_empty()
                                && !entry.unique
                                && entry.subtype.is_none()
                                && entry.probability_ppm.is_some()
                        });
                loot.insert(
                    (identity.key.as_str(), identity.revision.as_str()),
                    (algorithm, entries, wire_eligible),
                );
                None
            }
            _ => None,
        };
        if let Some(kind) = kind {
            let mut projected = entity(
                kind,
                &identity.key,
                &identity.revision,
                &raw,
                if kind == "item" {
                    &["materializable", "stack_class"]
                } else {
                    &[]
                },
            );
            if let ProjectReferenceRecord::Item { semantics, .. } = record
                && let ReferenceItemField::Known(presentation) = &semantics.presentation
                && let ReferenceItemField::Known(name) = &presentation.name
            {
                if name.is_empty() || name.len() > REFERENCE_ITEM_MAX_NAME_BYTES {
                    view.incomplete.insert("item");
                } else {
                    projected["data"]["name"] = json!(name);
                }
            }
            if let Some(profile) = profiles.get(&profile_key) {
                if let ProjectV2AuthoringProfileData::Creature(profile) = profile {
                    if !project_creature_fields(profile, &mut projected["data"]) {
                        view.incomplete.insert("creature");
                    }
                } else if kind == "spell" {
                    let profile = project_json(profile)?;
                    for field in [
                        "incantation",
                        "vocations",
                        "required_level",
                        "premium",
                        "mana_cost",
                        "cooldown_ms",
                        "group_cooldown_ms",
                        "range",
                    ] {
                        if let Some(value) = profile["profile"].get(field) {
                            projected["data"][field] = value.clone();
                        }
                    }
                }
            }
            view.entities.push(projected);
        }
        view.coverage.push(PublicContentCoverage {
            key: identity.key.clone(),
            category: identity.family.clone(),
            disposition: if kind.is_some() {
                "projected"
            } else {
                "unsupported"
            },
            reason: if kind.is_some() {
                "admitted public projection"
            } else {
                "not a proven public capability payload; retained in server graph"
            },
        });
    }
    let mut npcs = Vec::new();
    let mut shop_services = BTreeMap::new();
    for declaration in &state.declarations {
        let raw = project_json(declaration)?;
        let identity = declaration.identity();
        inventory(
            &raw,
            &format!("declaration.{:?}", declaration.family()),
            &mut view.field_inventory,
        );
        let hidden = !declaration.public_visibility().is_public()
            || matches!(
                declaration,
                ProjectV2Declaration::Achievement {
                    secret: Some(true),
                    ..
                }
            );
        match declaration {
            ProjectV2Declaration::Npc { services, .. } => {
                npcs.push((identity, services));
                if hidden {
                    view.incomplete.insert("npc");
                }
            }
            ProjectV2Declaration::Service { offers, .. } => {
                shop_services.insert((identity.key.as_str(), identity.revision.as_str()), offers);
            }
            _ => {}
        }
        let kind = if hidden {
            None
        } else {
            match declaration {
                ProjectV2Declaration::Npc { .. } => Some("npc"),
                ProjectV2Declaration::Quest { .. } => Some("quest"),
                ProjectV2Declaration::Achievement { .. } => Some("achievement"),
                _ => None,
            }
        };
        if let Some(kind) = kind {
            view.entities.push(entity(
                kind,
                &identity.key,
                &identity.revision,
                &raw,
                if kind == "achievement" {
                    &["degree", "points", "premium"]
                } else {
                    &[]
                },
            ));
        }
        view.coverage.push(PublicContentCoverage {
            key: identity.key.clone(),
            category: format!("{:?}", declaration.family()),
            disposition: if hidden {
                "hidden"
            } else if kind.is_some() {
                "projected"
            } else {
                "unsupported"
            },
            reason: if hidden {
                "G-2 visibility or secret achievement: never publish identity or references"
            } else if kind.is_some() {
                "admitted public projection"
            } else if matches!(declaration, ProjectV2Declaration::Service { routes, .. } if !routes.is_empty()) {
                // Premium, minimum level and required quest tracks (track, minimum, maximum)
                // are server-side travel gates. Only shop offers have a public projection below.
                "travel routes and eligibility gates are unsupported in the public view"
            } else {
                "outside the closed v1 public capability vocabulary"
            },
        });
    }
    view.entities.extend(spells);
    if spells_omitted {
        view.incomplete.insert("spell");
    }
    let ambiguous = omit_ambiguous_rows(&mut view.entities, "content_key", &mut view.incomplete);
    let mut outside_wire = BTreeSet::new();
    view.entities.retain(|row| {
        let Some((capability, key, revision)) = row["content_key"]
            .as_str()
            .zip(row["data"]["definition_revision"].as_str())
            .and_then(|(key, revision)| {
                ["item", "creature", "npc"]
                    .into_iter()
                    .find(|cap| row["capability_id"] == *cap)
                    .map(|cap| (cap, key, revision))
            })
        else {
            return true;
        };
        if wire_key(key) && wire_revision(revision) {
            return true;
        }
        view.incomplete.insert(capability);
        outside_wire.insert(key.to_owned());
        false
    });
    for row in &mut view.coverage {
        if row.disposition != "projected" {
            continue;
        }
        if ambiguous.contains(row.key.as_str()) {
            row.disposition = "unsupported";
            row.reason = "ambiguous public identity";
        } else if outside_wire.contains(row.key.as_str()) {
            row.disposition = "unsupported";
            row.reason = "public identity outside v1 wire bounds";
        }
    }
    let endpoints: BTreeMap<_, _> = view
        .entities
        .iter()
        .filter_map(|row| {
            Some((
                row["content_key"].as_str()?,
                (
                    row["type"].as_str()?,
                    row["data"]["definition_revision"].as_str()?,
                ),
            ))
        })
        .collect();
    let is_exported = |kind, key, revision| endpoints.get(key) == Some(&(kind, revision));

    let mut relation_budget = WIRE_MAX_FILE_BYTES - WIRE_ENVELOPE_BYTES;
    for row in view.entities.iter().filter(|row| is_catalogue_entity(row)) {
        relation_budget = relation_budget.saturating_sub(wire_row_bytes(row)?);
    }
    let mut remaining_bytes = relation_budget;

    // Drop an overflowing capability as a unit. Keeping a prefix could keep
    // one claimant of an ambiguous relation key whose other claimant was cut off.
    let mut shop_candidates = MAX_RELATION_CANDIDATES_PER_CAPABILITY;
    'shops: for (identity, services) in npcs {
        let npc = identity.key.as_str();
        let npc_exported = is_exported("npc", npc, &identity.revision);
        let mut seen = BTreeSet::new();
        for service in services {
            if !seen.insert(service) {
                continue;
            }
            let Some(offers) =
                shop_services.get(&(service.key.as_str(), service.revision.as_str()))
            else {
                view.incomplete.insert("npc_shop");
                continue;
            };
            if !npc_exported && !offers.is_empty() {
                view.incomplete.insert("npc_shop");
                continue;
            }
            let Some(remaining_candidates) = shop_candidates.checked_sub(offers.len()) else {
                view.relations.clear();
                remaining_bytes = relation_budget;
                view.incomplete.insert("npc_shop");
                break 'shops;
            };
            shop_candidates = remaining_candidates;
            for (ordinal, offer) in offers.iter().enumerate() {
                if offer.parity_pending
                    || i64::try_from(offer.unit_price).is_err()
                    || !is_exported(
                        "item",
                        offer.item.key.as_str(),
                        offer.item.revision.as_str(),
                    )
                    || offer.currency.as_ref().is_some_and(|currency| {
                        !is_exported("item", currency.key.as_str(), currency.revision.as_str())
                    })
                {
                    view.incomplete.insert("npc_shop");
                    continue;
                }
                let relation_key =
                    format!("{npc}.shop.{}.row.{ordinal}", service.key.replace(':', "."));
                if !wire_key(&relation_key) {
                    view.incomplete.insert("npc_shop");
                    continue;
                }
                let row = json!({
                    "type":"npc_shop", "capability_id":"npc_shop",
                    "relation_key":relation_key,
                    "source":npc,"target":offer.item.key,
                    "data":{"payload_revision":1,"direction":project_json(&offer.direction)?,"unit_price":offer.unit_price,
                        "count":offer.count,"sub_type":offer.sub_type,
                        "currency":offer.currency.as_ref().map(|currency| &currency.key)}
                });
                if !push_relation(&mut view.relations, &mut remaining_bytes, row)? {
                    view.relations.clear();
                    remaining_bytes = relation_budget;
                    view.incomplete.insert("npc_shop");
                    break 'shops;
                }
            }
        }
    }
    let shop_rows = view.relations.len();
    let mut loot_candidates = MAX_RELATION_CANDIDATES_PER_CAPABILITY;
    'loot: for record in &project.reference.records {
        let ProjectReferenceRecord::Creature {
            identity,
            loot: Some(table),
            ..
        } = record
        else {
            continue;
        };
        let Some((algorithm, entries, wire_eligible)) =
            loot.get(&(table.key.as_str(), table.revision.as_str()))
        else {
            view.incomplete.insert("creature_loot");
            continue;
        };
        if entries.is_empty() {
            continue;
        }
        if !is_exported(
            "creature",
            identity.key.as_str(),
            identity.revision.as_str(),
        ) || !wire_eligible
        {
            view.incomplete.insert("creature_loot");
            continue;
        }
        let Some(remaining_candidates) = loot_candidates.checked_sub(entries.len()) else {
            view.relations.truncate(shop_rows);
            view.incomplete.insert("creature_loot");
            break 'loot;
        };
        loot_candidates = remaining_candidates;
        for (ordinal, entry) in entries.iter().enumerate() {
            let relation_key = format!("{}.loot.{ordinal}", identity.key);
            if !wire_key(&relation_key)
                || entry.min_count == 0
                || entry.min_count > entry.max_count
                || entry
                    .probability_ppm
                    .is_some_and(|probability| probability > REFERENCE_LOOT_PROBABILITY_PPM_SCALE)
                || !is_exported(
                    "item",
                    entry.item.key.as_str(),
                    entry.item.revision.as_str(),
                )
            {
                view.incomplete.insert("creature_loot");
                continue;
            }
            let row = json!({"type":"creature_loot","capability_id":"creature_loot",
                "relation_key":relation_key,
                "source":identity.key,"target":entry.item.key,
                "data":{"payload_revision":1,"algorithm":algorithm,"min_count":entry.min_count,
                    "max_count":entry.max_count,"probability_ppm":entry.probability_ppm}});
            if !push_relation(&mut view.relations, &mut remaining_bytes, row)? {
                view.relations.truncate(shop_rows);
                view.incomplete.insert("creature_loot");
                break 'loot;
            }
        }
    }
    omit_ambiguous_rows(&mut view.relations, "relation_key", &mut view.incomplete);
    for profile in &state.authoring_profiles {
        inventory(
            &project_json(&profile.data)?,
            &format!("profile.{:?}", profile.target.family),
            &mut view.field_inventory,
        );
    }
    for item in &state.item_authoring {
        inventory(
            &project_json(item)?,
            "item_authoring",
            &mut view.field_inventory,
        );
    }
    view.entities
        .sort_by(|a, b| a["content_key"].as_str().cmp(&b["content_key"].as_str()));
    view.relations
        .sort_by(|a, b| a["relation_key"].as_str().cmp(&b["relation_key"].as_str()));
    Ok(view)
}

#[cfg(test)]
mod tests {
    use super::*;

    type TestResult = Result<(), Box<dyn std::error::Error + Send + Sync>>;

    fn project_for_projection_test()
    -> Result<WorldProject, Box<dyn std::error::Error + Send + Sync>> {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../content/world");
        let limits = crate::content::npc_catalogue_preproduction_limits().project;
        let locators = [
            "project.json",
            "manifest.json",
            "content.lock.json",
            "assets/catalog.json",
            "definitions/declarations.json",
            "definitions/reference.json",
            "editor/author.json",
            "presentations/bindings.json",
            "provenance/imports.json",
            "provenance/sources.json",
            "worlds/world.json",
        ];
        let documents = locators
            .into_iter()
            .map(|locator| Ok((locator.to_owned(), std::fs::read(root.join(locator))?)))
            .collect::<Result<Vec<_>, std::io::Error>>()?;
        Ok(ProjectSnapshot::new(documents, limits)?.parse(limits)?)
    }

    fn project_mutation(
        edit: impl FnOnce(&mut ProjectV2Draft) -> TestResult + Send + 'static,
        check: impl FnOnce(PublicContentView) -> TestResult + Send + 'static,
    ) -> TestResult {
        std::thread::Builder::new()
            .stack_size(64 << 20)
            .spawn(move || {
                let mut draft = project_for_projection_test()?.migrate_to_v2();
                edit(&mut draft)?;
                let mut limits = crate::content::npc_catalogue_preproduction_limits().project;
                limits.max_reference_records += 2;
                let project = CanonicalProjectDocuments::from_v2_draft(draft, limits)?
                    .into_snapshot(limits)?
                    .parse(limits)?;
                check(public_content_view(&project)?)
            })?
            .join()
            .map_err(|_| "projection test thread panicked")?
    }

    const CLEDWYN: &str = "oteryn:npc.cledwyn";
    const ABYSSADOR: &str = "oteryn:creature.abyssador";
    const ABYSSADOR_LOOT: &str = "oteryn:loot.creature.abyssador";

    fn cledwyn_services(draft: &mut ProjectV2Draft) -> Option<&mut Vec<ProjectV2DefinitionRef>> {
        draft
            .state
            .declarations
            .iter_mut()
            .find_map(|row| match row {
                ProjectV2Declaration::Npc {
                    identity, services, ..
                } if identity.key == CLEDWYN => Some(services),
                _ => None,
            })
    }

    #[test]
    fn admitted_shared_service_stays_within_catalogue_limits() -> TestResult {
        shared_service_projection(false)
    }

    #[test]
    fn rejected_shared_offers_spend_projection_budget() -> TestResult {
        shared_service_projection(true)
    }

    fn shared_service_projection(reject_rows: bool) -> TestResult {
        project_mutation(
            move |draft| {
                let npc = draft
                    .state
                    .declarations
                    .iter()
                    .find(|row| row.identity().key == CLEDWYN)
                    .ok_or("Cledwyn NPC missing")?
                    .clone();
                let service = cledwyn_services(draft)
                    .and_then(|refs| refs.first())
                    .ok_or("Cledwyn service link missing")?
                    .clone();
                let offers = draft
                    .state
                    .declarations
                    .iter_mut()
                    .find_map(|row| match row {
                        ProjectV2Declaration::Service {
                            identity, offers, ..
                        } if identity.key == service.key => Some(offers),
                        _ => None,
                    })
                    .ok_or("Cledwyn service missing")?;
                let template = offers.first().ok_or("Cledwyn offer missing")?.clone();
                let offer_count = if reject_rows { 2_100 } else { 1_000 };
                *offers = (1..=offer_count)
                    .map(|count| ProjectV2ServiceOffer {
                        count: Some(count),
                        parity_pending: reject_rows,
                        ..template.clone()
                    })
                    .collect();
                for index in 0..1_001 {
                    let mut npc = npc.clone();
                    let ProjectV2Declaration::Npc {
                        identity, services, ..
                    } = &mut npc
                    else {
                        return Err("expected NPC declaration".into());
                    };
                    identity.key = format!("{CLEDWYN}.catalogue-bound-{index:04}");
                    services.clear();
                    services.push(service.clone());
                    draft.state.declarations.push(npc);
                }
                Ok(())
            },
            |view| assert_bounded_catalogue(view, "npc_shop", "creature_loot"),
        )
    }

    #[test]
    fn admitted_shared_loot_stays_within_catalogue_limits() -> TestResult {
        shared_loot_projection(false)
    }

    #[test]
    fn rejected_shared_loot_entries_spend_projection_budget() -> TestResult {
        shared_loot_projection(true)
    }

    fn shared_loot_projection(reject_rows: bool) -> TestResult {
        project_mutation(
            move |draft| {
                let table = draft
                    .core
                    .records
                    .iter()
                    .find(|row| row.identity().key == ABYSSADOR_LOOT)
                    .ok_or("Abyssador loot table missing")?;
                let ProjectReferenceRecord::Loot {
                    identity,
                    algorithm,
                    entries,
                } = table
                else {
                    return Err("expected Loot record".into());
                };
                let mut identity = identity.clone();
                identity.key.push_str(".catalogue-bound");
                let shared = DefinitionReferenceDocument {
                    family: identity.family.clone(),
                    key: identity.key.clone(),
                    revision: identity.revision.clone(),
                };
                let mut entry = entries
                    .first()
                    .ok_or("Abyssador loot entry missing")?
                    .clone();
                let mut item = draft
                    .core
                    .records
                    .iter()
                    .find(|row| row.identity().key == entry.item.key)
                    .ok_or("loot item missing")?
                    .clone();
                let ProjectReferenceRecord::Item {
                    identity: item_id,
                    client_projection,
                    ..
                } = &mut item
                else {
                    return Err("expected Item record".into());
                };
                if reject_rows {
                    *client_projection = ProjectionDocument::ServerOnly;
                }
                item_id.key.push_str(&"x".repeat(450));
                entry.item.key.clone_from(&item_id.key);
                let table = ProjectReferenceRecord::Loot {
                    identity,
                    algorithm: *algorithm,
                    entries: vec![entry; if reject_rows { 3_500 } else { 1_000 }],
                };
                for loot in draft
                    .core
                    .records
                    .iter_mut()
                    .filter_map(|row| match row {
                        ProjectReferenceRecord::Creature {
                            client_projection: ProjectionDocument::ClientSafe,
                            loot,
                            ..
                        } => Some(loot),
                        _ => None,
                    })
                    .take(600)
                {
                    *loot = Some(shared.clone());
                }
                draft.core.records.extend([item, table]);
                Ok(())
            },
            |view| assert_bounded_catalogue(view, "creature_loot", "npc_shop"),
        )
    }

    fn assert_bounded_catalogue(
        view: PublicContentView,
        oversized: &str,
        unaffected: &str,
    ) -> TestResult {
        let rows = view.relations.len();
        assert!(
            rows <= 1_000_000,
            "projection emitted {rows} rows above the v1 limit"
        );
        let input = view.preproduction_input(
            "0123456789abcdef0123456789abcdef01234567",
            "2026-01-01T00:00:00Z",
        );
        let mut testing = view.testing_input(
            "0123456789abcdef0123456789abcdef01234567",
            "2026-01-01T00:00:00Z",
        );
        assert_eq!(testing["authority_epoch"], "testing-1");
        testing["authority_epoch"] = json!("preproduction-unallocated");
        assert_eq!(testing, input, "only the epoch differs");
        let bytes = serde_json::to_vec(&input)?.len();
        assert!(
            bytes < 256 * 1024 * 1024,
            "projection emitted {bytes} bytes above the v1 file limit"
        );
        let manifest = input["capability_manifest"]
            .as_array()
            .ok_or("manifest missing")?;
        assert!(
            manifest
                .iter()
                .any(|row| row["capability_id"] == oversized && row["support"] == "unsupported")
        );
        assert!(view.relations.iter().any(|row| row["type"] == unaffected));
        Ok(())
    }

    #[test]
    fn native_values_outside_wire_bounds_preserve_representable_rows() -> TestResult {
        const PRICE: u64 = 1 << 63;
        const ITEM: &str = "oteryn:item.tibia.i1000";
        project_mutation(
            |draft| {
                let original = cledwyn_services(draft)
                    .and_then(|refs| refs.first().cloned())
                    .ok_or("Cledwyn service missing")?;
                let service = draft
                    .state
                    .declarations
                    .iter_mut()
                    .find(|row| row.identity().key == original.key)
                    .ok_or("Cledwyn service definition missing")?;
                let ProjectV2Declaration::Service { offers, .. } = service else {
                    return Err("expected a Service".into());
                };
                offers
                    .first_mut()
                    .ok_or("Cledwyn offer missing")?
                    .unit_price = PRICE;
                let mut slash_service = service.clone();
                let ProjectV2Declaration::Service { identity, .. } = &mut slash_service else {
                    return Err("expected a Service".into());
                };
                identity.key = identity.key.replace('.', "/");
                let mut reference = original;
                reference.key.clone_from(&identity.key);
                draft.state.declarations.push(slash_service);
                cledwyn_services(draft)
                    .ok_or("Cledwyn NPC missing")?
                    .push(reference);
                let mut slash_npc = draft
                    .state
                    .declarations
                    .iter()
                    .find(|row| row.identity().key == CLEDWYN)
                    .ok_or("Cledwyn NPC missing")?
                    .clone();
                let ProjectV2Declaration::Npc { identity, .. } = &mut slash_npc else {
                    return Err("expected an NPC".into());
                };
                identity.key = identity.key.replace('.', "/");
                draft.state.declarations.push(slash_npc);

                let profile = draft
                    .state
                    .authoring_profiles
                    .iter_mut()
                    .find(|row| row.target.key == ABYSSADOR)
                    .ok_or("Abyssador profile missing")?;
                let ProjectV2AuthoringProfileData::Creature(creature) = &mut profile.data else {
                    return Err("expected a Creature profile".into());
                };
                creature.health = Some(PRICE);
                creature.experience = Some(PRICE);
                creature.resistances = vec![ProjectV2Resistance {
                    damage_type: "x".repeat(2049),
                    percent: ProjectV2ExactRatio {
                        numerator: 1,
                        denominator: PRICE,
                    },
                }];
                creature.immunities = vec!["x".repeat(2049)];

                let item = draft
                    .core
                    .records
                    .iter_mut()
                    .find(|row| row.identity().key == ITEM)
                    .ok_or("Item missing")?;
                let ProjectReferenceRecord::Item { semantics, .. } = item else {
                    return Err("expected an Item".into());
                };
                let ReferenceItemField::Known(presentation) = &mut semantics.presentation else {
                    return Err("item presentation missing".into());
                };
                presentation.name = ReferenceItemField::Known(String::new());
                Ok(())
            },
            |view| {
                let shop: Vec<_> = view
                    .relations
                    .iter()
                    .filter(|row| row["type"] == "npc_shop")
                    .filter_map(|row| row["relation_key"].as_str())
                    .collect();
                assert!(shop.iter().all(|key| !key.contains('/')));
                assert!(
                    !shop
                        .iter()
                        .any(|key| { key.starts_with(CLEDWYN) && key.ends_with(".row.0") })
                );
                assert!(
                    shop.iter()
                        .any(|key| { key.starts_with(CLEDWYN) && key.ends_with(".row.1") })
                );
                assert!(
                    !view
                        .entities
                        .iter()
                        .any(|row| row["content_key"] == CLEDWYN.replace('.', "/"))
                );
                let data = |key| {
                    view.entities
                        .iter()
                        .find(|row| row["content_key"] == key)
                        .map(|row| &row["data"])
                };
                let creature = data(ABYSSADOR).ok_or("Abyssador missing")?;
                for field in ["health", "experience", "resistances", "immunities"] {
                    assert!(creature.get(field).is_none(), "{field} exceeds wire bounds");
                }
                assert!(data(ITEM).ok_or("Item missing")?.get("name").is_none());
                for capability in ["item", "creature", "npc", "npc_shop"] {
                    assert!(view.incomplete.contains(capability));
                }
                Ok(())
            },
        )
    }

    #[test]
    fn admitted_payload_bounds_preserve_representable_catalogue_rows() -> TestResult {
        const ITEM: &str = "oteryn:item.tibia.i1000";
        project_mutation(
            |draft| {
                let item = draft
                    .core
                    .records
                    .iter_mut()
                    .find_map(|row| match row {
                        ProjectReferenceRecord::Item {
                            identity,
                            semantics,
                            ..
                        } if identity.key == ITEM => Some(semantics),
                        _ => None,
                    })
                    .ok_or("Item missing")?;
                let ReferenceItemField::Known(presentation) = &mut item.presentation else {
                    return Err("Item presentation missing".into());
                };
                presentation.name = ReferenceItemField::Known(format!("{}x", "é".repeat(23)));

                let profile = draft
                    .state
                    .authoring_profiles
                    .iter_mut()
                    .find(|row| row.target.key == ABYSSADOR)
                    .ok_or("Abyssador profile missing")?;
                let ProjectV2AuthoringProfileData::Creature(creature) = &mut profile.data else {
                    return Err("expected a Creature profile".into());
                };
                creature.immunities = (0..=200_000).map(|index| format!("i{index:06}")).collect();

                let entries = draft
                    .core
                    .records
                    .iter_mut()
                    .find_map(|row| match row {
                        ProjectReferenceRecord::Loot {
                            identity, entries, ..
                        } if identity.key == ABYSSADOR_LOOT => Some(entries),
                        _ => None,
                    })
                    .ok_or("Abyssador loot definition missing")?;
                let [zero, inverted, probability, ..] = entries.as_mut_slice() else {
                    return Err("expected at least three loot rows".into());
                };
                zero.min_count = 0;
                inverted.min_count = inverted.max_count + 1;
                probability.probability_ppm = Some(1_000_001);
                Ok(())
            },
            |view| {
                let input = view.preproduction_input(
                    "0123456789abcdef0123456789abcdef01234567",
                    "2026-01-01T00:00:00Z",
                );
                let entities = input["entities"].as_array().ok_or("entities missing")?;
                let relations = input["relations"].as_array().ok_or("relations missing")?;
                let mut leaked = Vec::new();
                for (key, field) in [(ITEM, "name"), (ABYSSADOR, "immunities")] {
                    let entity = entities
                        .iter()
                        .find(|row| row["content_key"] == key)
                        .ok_or("expected projected entity")?;
                    if entity["data"].get(field).is_some() {
                        leaked.push(field.to_owned());
                    }
                }
                for ordinal in 0..3 {
                    let key = format!("{ABYSSADOR}.loot.{ordinal}");
                    if relations.iter().any(|row| row["relation_key"] == key) {
                        leaked.push(key);
                    }
                }
                assert!(
                    leaked.is_empty(),
                    "native values outside wire bounds: {leaked:?}"
                );
                assert!(
                    relations
                        .iter()
                        .any(|row| row["relation_key"] == format!("{ABYSSADOR}.loot.3"))
                );
                for capability in ["item", "creature", "creature_loot"] {
                    assert!(view.incomplete.contains(capability));
                }
                Ok(())
            },
        )
    }

    #[test]
    fn repeated_service_links_preserve_one_copy_of_each_offer() -> TestResult {
        project_mutation(
            |draft| {
                let services = cledwyn_services(draft).ok_or("Cledwyn NPC missing")?;
                services.push(services.first().ok_or("Cledwyn service missing")?.clone());
                Ok(())
            },
            |view| {
                let mut keys = BTreeSet::new();
                for row in view.relations.iter().filter(|row| row["source"] == CLEDWYN) {
                    assert!(
                        keys.insert(row["relation_key"].as_str().ok_or("relation key missing")?)
                    );
                }
                assert!(
                    keys.contains("oteryn:npc.cledwyn.shop.oteryn.service.trade.cledwyn.row.0")
                );
                Ok(())
            },
        )
    }

    #[test]
    fn colliding_service_keys_omit_ambiguous_offers() -> TestResult {
        project_mutation(
            |draft| {
                let original = cledwyn_services(draft)
                    .and_then(|refs| refs.first().cloned())
                    .ok_or("Cledwyn service missing")?;
                let service = draft
                    .state
                    .declarations
                    .iter()
                    .find(|row| row.identity().key == original.key)
                    .ok_or("Cledwyn service definition missing")?
                    .clone();
                for key in ["a:b.c", "a.b:c"] {
                    let mut declaration = service.clone();
                    let ProjectV2Declaration::Service { identity, .. } = &mut declaration else {
                        return Err("expected a Service".into());
                    };
                    identity.key = key.to_owned();
                    draft.state.declarations.push(declaration);
                    let mut reference = original.clone();
                    reference.key = key.to_owned();
                    cledwyn_services(draft)
                        .ok_or("Cledwyn NPC missing")?
                        .push(reference);
                }
                Ok(())
            },
            |view| {
                assert!(!view.relations.iter().any(|row| {
                    row["relation_key"]
                        .as_str()
                        .is_some_and(|key| key.starts_with("oteryn:npc.cledwyn.shop.a.b.c.row."))
                }));
                assert!(view.relations.iter().any(|row| row["relation_key"]
                    == "oteryn:npc.cledwyn.shop.oteryn.service.trade.cledwyn.row.0"));
                assert!(view.incomplete.contains("npc_shop"));
                Ok(())
            },
        )
    }

    #[test]
    fn colliding_entity_keys_omit_ambiguous_endpoints() -> TestResult {
        project_mutation(
            |draft| {
                let mut npc = draft
                    .state
                    .declarations
                    .iter()
                    .find(|row| row.identity().key == CLEDWYN)
                    .ok_or("Cledwyn NPC missing")?
                    .clone();
                let ProjectV2Declaration::Npc { identity, .. } = &mut npc else {
                    return Err("expected NPC".into());
                };
                identity.key = ABYSSADOR.to_owned();
                draft.state.declarations.push(npc);
                Ok(())
            },
            |view| {
                assert!(
                    !view
                        .entities
                        .iter()
                        .any(|row| row["content_key"] == ABYSSADOR)
                );
                assert!(!view.relations.iter().any(|row| row["source"] == ABYSSADOR));
                for capability in ["creature", "npc", "creature_loot", "npc_shop"] {
                    assert!(view.incomplete.contains(capability));
                }
                Ok(())
            },
        )
    }

    #[test]
    fn stale_loot_table_revision_emits_no_rows() -> TestResult {
        project_mutation(
            |draft| {
                let table = draft
                    .core
                    .records
                    .iter_mut()
                    .find_map(|row| match row {
                        ProjectReferenceRecord::Creature { identity, loot, .. }
                            if identity.key == ABYSSADOR =>
                        {
                            loot.as_mut()
                        }
                        _ => None,
                    })
                    .ok_or("Abyssador loot ref missing")?;
                table.revision = "definition-r0".to_owned();
                Ok(())
            },
            |view| {
                assert!(!view.relations.iter().any(|row| row["source"] == ABYSSADOR));
                assert!(view.incomplete.contains("creature_loot"));
                Ok(())
            },
        )
    }

    #[test]
    fn stale_loot_item_revision_omits_only_the_affected_row() -> TestResult {
        project_mutation(
            |draft| {
                let entries = draft
                    .core
                    .records
                    .iter_mut()
                    .find_map(|row| match row {
                        ProjectReferenceRecord::Loot {
                            identity, entries, ..
                        } if identity.key == ABYSSADOR_LOOT => Some(entries),
                        _ => None,
                    })
                    .ok_or("Abyssador loot definition missing")?;
                entries
                    .first_mut()
                    .ok_or("loot entry missing")?
                    .item
                    .revision = "definition-r0".to_owned();
                Ok(())
            },
            |view| {
                assert!(
                    !view
                        .relations
                        .iter()
                        .any(|row| row["relation_key"] == "oteryn:creature.abyssador.loot.0")
                );
                assert!(
                    view.relations
                        .iter()
                        .any(|row| row["relation_key"] == "oteryn:creature.abyssador.loot.1")
                );
                assert!(view.incomplete.contains("creature_loot"));
                Ok(())
            },
        )
    }

    #[test]
    fn same_key_behavior_keeps_conditional_loot_suppressed() -> TestResult {
        project_mutation(
            |draft| {
                const ANOMALY_LOOT: &str = "oteryn:loot.creature.anomaly";
                let mut profile = draft
                    .state
                    .authoring_profiles
                    .iter()
                    .find(|row| row.target.key == "oteryn:behavior.creature.anomaly")
                    .ok_or("Anomaly Behavior profile missing")?
                    .clone();
                profile.target.key = ANOMALY_LOOT.to_owned();
                draft.core.records.push(ProjectReferenceRecord::Generic {
                    identity: DefinitionIdentityDocument {
                        family: "Behavior".to_owned(),
                        key: ANOMALY_LOOT.to_owned(),
                        revision: profile.target.revision.clone(),
                    },
                    client_projection: ProjectionDocument::ServerOnly,
                });
                draft.state.authoring_profiles.push(profile);
                Ok(())
            },
            |view| {
                assert!(
                    !view
                        .relations
                        .iter()
                        .any(|row| row["source"] == "oteryn:creature.anomaly")
                );
                assert!(view.relations.iter().any(|row| row["source"] == ABYSSADOR));
                Ok(())
            },
        )
    }

    #[test]
    fn player_spells_publish_the_castable_book_only() -> TestResult {
        std::thread::Builder::new()
            .stack_size(64 << 20)
            .spawn(|| -> TestResult {
                const CATALOG: &[u8] = include_bytes!(
                    "../../../../../../content/abilities/definitions/player-spells.json"
                );
                const SELECTION: &[u8] = include_bytes!(
                    "../../../../../../content/abilities/definitions/player-spell-selection.json"
                );
                let project = project_for_projection_test()?;
                let view = public_content_view_with_spells(&project, CATALOG, SELECTION)?;
                let input = view.preproduction_input(
                    "0123456789abcdef0123456789abcdef01234567",
                    "2026-01-01T00:00:00Z",
                );
                let spells: BTreeMap<_, _> = input["entities"]
                    .as_array()
                    .ok_or("entities")?
                    .iter()
                    .filter(|row| row["capability_id"] == "spell")
                    .filter_map(|row| Some((row["content_key"].as_str()?, &row["data"])))
                    .collect();

                // One spell for each spoken incantation and each rune.
                let source: Value = serde_json::from_slice(CATALOG)?;
                let bundles = source["bundles"].as_array().ok_or("bundles")?;
                let mut words = BTreeSet::new();
                let mut runes = 0;
                for bundle in bundles {
                    match bundle["bundle"]["spell"]["words"].as_str() {
                        Some(text) => {
                            words.insert(text.to_ascii_lowercase());
                        }
                        None => runes += 1,
                    }
                }
                assert_eq!(spells.len(), words.len() + runes);
                assert!(!spells.contains_key("oteryn:spell.summon_druid_familiar"));
                assert!(spells.contains_key("oteryn:spell.druid_familiar"));

                let rune = spells
                    .get("oteryn:spell.rune.animate_dead_rune")
                    .ok_or("rune")?;
                assert_eq!(rune["carrier"], "rune");
                assert!(rune.get("words").is_none() && rune["magic_level"].is_u64());
                let party = spells.get("oteryn:spell.heal_party").ok_or("party")?;
                assert!(party["mana"].as_u64().is_some_and(|mana| mana > 0));
                let summon = spells.get("oteryn:spell.summon_creature").ok_or("summon")?;
                assert!(summon.get("mana").is_none());

                assert!(
                    input["completeness_manifest"]
                        .as_array()
                        .ok_or("completeness")?
                        .iter()
                        .any(|row| row["capability_id"] == "spell" && row["state"] == "complete")
                );
                let production = view.native_input(
                    "0123456789abcdef0123456789abcdef01234567",
                    "2026-01-01T00:00:00Z",
                );
                assert_eq!(production["entities"], json!([]));

                // A catalogue which its source selection does not pin is refused.
                let mut altered = CATALOG.to_vec();
                altered.push(b'\n');
                assert!(public_content_view_with_spells(&project, &altered, SELECTION).is_err());
                Ok(())
            })?
            .join()
            .map_err(|_| "spell projection thread panicked")?
    }

    #[test]
    fn town_capability_exports_every_world_town_only_on_request() -> TestResult {
        let world = include_bytes!(
            "../../../../../../tools/content-schema/area-authoring/samples/crystal-world-towns-00ce02a5.json"
        );
        let links =
            include_bytes!("../../../../../../tools/game-platform-catalog/world-towns.json");
        let areas = [
            include_bytes!("../../../../../../content/world/areas/cities/areas-00000-00021.json")
                .to_vec(),
            include_bytes!("../../../../../../content/world/areas/regions/areas-00000-00442.json")
                .to_vec(),
        ];
        let base = json!({
            "capability_manifest": CATALOG_CAPABILITIES.map(|id| json!({"capability_id":id})),
            "completeness_manifest": CATALOG_CAPABILITIES.map(|id| json!({"capability_id":id})),
            "entities": [],
        });
        assert!(!CATALOG_CAPABILITIES.contains(&"town"));
        let input = with_town_capability(base.clone(), world, links, &areas)?;
        assert_eq!(
            input["capability_manifest"][8],
            json!({"capability_id":"town","support":"supported"})
        );
        assert_eq!(
            input["completeness_manifest"][8],
            json!({"capability_id":"town","state":"complete"})
        );
        let towns = input["entities"].as_array().ok_or("entities absent")?;
        assert_eq!(towns.len(), 35);
        let unique = |field: &str| {
            towns
                .iter()
                .map(|row| row["data"][field].to_string())
                .collect::<BTreeSet<_>>()
                .len()
        };
        assert_eq!((unique("town_id"), unique("name")), (35, 35));
        let level = |level: &str| {
            let prefix = format!("oteryn:content.area.{level}.");
            towns
                .iter()
                .filter_map(|row| row["data"]["area_key"].as_str())
                .filter(|key| key.starts_with(&prefix))
                .count()
        };
        assert_eq!(
            (level("city"), level("region"), level("subregion")),
            (22, 3, 6)
        );
        let without_area: Vec<_> = towns
            .iter()
            .filter(|row| row["data"].get("area_key").is_none())
            .filter_map(|row| row["data"]["name"].as_str())
            .collect();
        assert_eq!(
            without_area,
            [
                "Dawnport Tutorial",
                "Island of Destiny",
                "Gnomprona",
                "Home"
            ]
        );
        assert!(towns.contains(&json!({
            "type":"town","content_key":"oteryn:town.ab_dendriel","capability_id":"town",
            "data":{"payload_revision":1,"definition_revision":"definition-r1","town_id":5,
                "name":"Ab'Dendriel","area_key":"oteryn:content.area.city.ab_dendriel"}
        })));

        // Any disagreement between the table, the map and the Areas refuses the export.
        let refused = |change: &dyn Fn(&mut Value)| -> Result<bool, serde_json::Error> {
            let mut table: Value = serde_json::from_slice(links)?;
            change(&mut table["towns"]);
            let table = serde_json::to_vec(&table)?;
            Ok(with_town_capability(base.clone(), world, &table, &areas).is_err())
        };
        assert!(!refused(&|_| {})?);
        // Row 4 is Ab'Dendriel, row 5 Carlin and row 18 Krailos.
        assert!(refused(&|towns| {
            towns[18]["area"]["key"] = json!("oteryn:content.area.region.unknown");
        })?);
        assert!(refused(&|towns| towns[18]["area"]["source_id"] = json!(1))?);
        assert!(refused(
            &|towns| towns[4]["area"] = towns[5]["area"].clone()
        )?);
        assert!(refused(
            &|towns| towns[4]["slug"] = towns[5]["slug"].clone()
        )?);
        assert!(refused(
            &|towns| towns[4]["town_id"] = towns[5]["town_id"].clone()
        )?);
        assert!(refused(&|towns| towns[4]["name"] = json!("Elsewhere"))?);
        assert!(refused(&|towns| {
            towns.as_array_mut().map(Vec::pop);
        })?);
        assert!(with_town_capability(base.clone(), world, links, &areas[..1]).is_err());
        Ok(())
    }

    #[test]
    fn public_view_coverage_visibility_and_determinism()
    -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
        std::thread::Builder::new()
            .stack_size(64 << 20)
            .spawn(|| -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
                let mut project = project_for_projection_test()?;
                let first = public_content_view(&project)?;
                let second = public_content_view(&project)?;
                assert_eq!(serde_json::to_vec(&first)?, serde_json::to_vec(&second)?);
                // Source display-name provenance stays in the field inventory.
                assert!(first.field_inventory.contains(
                    "declaration.Npc.fields[].field_path=\"oteryn:source.npc.display_name\""));
                assert!(first.field_inventory.contains(
                    "declaration.Npc.fields[].field_path=\"oteryn:source.npc.crystal_source\""));
                assert!(
                    first
                        .field_inventory
                        .contains("profile.Creature.profile.details.plural")
                );
                let albino_dragon = first
                    .entities
                    .iter()
                    .find(|row| row["content_key"] == "oteryn:creature.albino_dragon")
                    .ok_or("Albino Dragon missing from the public projection")?;
                assert_eq!(albino_dragon["data"]["name"], "albino dragon");
                assert!(albino_dragon["data"].get("plural").is_none());
                let expected: BTreeMap<String, String> = serde_json::from_str(include_str!(
                    "../../../../../../tools/game-platform-catalog/fixtures/public-view-fields.json"
                ))?;
                assert_eq!(
                    first.field_fingerprints(),
                    expected,
                    "every new field needs an explicit public/unsupported disposition"
                );
                let state = project.v2.as_mut().ok_or("v2 absent")?;
                assert_eq!(
                    first.coverage.len(),
                    project.reference.records.len() + state.declarations.len()
                );
                assert!(first.coverage.iter().all(|row| !row.reason.is_empty()));
                let mut hidden_key = None;
                for declaration in &mut state.declarations {
                    if let ProjectV2Declaration::Npc {
                        identity,
                        visibility,
                        services,
                        ..
                    } = declaration
                        && !services.is_empty()
                    {
                        *visibility = PublicVisibility::Hidden;
                        hidden_key = Some(identity.key.clone());
                        break;
                    }
                }
                let hidden_key = hidden_key.ok_or("shop NPC absent")?;
                for kind in ["Quest", "Area"] {
                    state.declarations.push(serde_json::from_value(json!({
                        "kind":kind, "identity":{"key":format!("oteryn:test.hidden_{}", kind.to_lowercase()),"revision":"definition-r1"},
                        "fields":[], "visibility":"hidden"
                    }))?);
                }
                let candidate_quest = "oteryn:test.public_quest";
                state.declarations.push(serde_json::from_value(json!({
                    "kind":"Quest", "identity":{"key":candidate_quest,"revision":"definition-r1"},
                    "fields":[]
                }))?);
                let hidden = public_content_view(&project)?;
                assert!(
                    first
                        .entities
                        .iter()
                        .any(|row| row["content_key"] == hidden_key)
                );
                assert!(
                    first
                        .relations
                        .iter()
                        .any(|row| row["source"] == hidden_key)
                );
                assert!(!String::from_utf8(serde_json::to_vec(&hidden)?)?.contains(&hidden_key));
                for key in ["oteryn:test.hidden_quest", "oteryn:test.hidden_area"] {
                    assert!(!String::from_utf8(serde_json::to_vec(&hidden)?)?.contains(key));
                    assert!(hidden.coverage.iter().any(|row| row.key == key && row.disposition == "hidden"));
                }
                let hidden_source = hidden.preproduction_input(
                    "d34807f5bd234ee8318e57ba454ba39be0df113d",
                    "2026-11-07T00:00:00Z",
                );
                let states = |source: &Value| -> Result<BTreeMap<String, String>, serde_json::Error> {
                    let rows: Vec<BTreeMap<String, String>> =
                        serde_json::from_value(source["completeness_manifest"].clone())?;
                    Ok(rows.into_iter().filter_map(|mut row|
                        Some((row.remove("capability_id")?, row.remove("state")?))).collect())
                };
                let first_source = first.preproduction_input(
                    "d34807f5bd234ee8318e57ba454ba39be0df113d",
                    "2026-11-07T00:00:00Z",
                );
                let first_states = states(&first_source)?;
                let hidden_states = states(&hidden_source)?;
                for capability in ["npc", "npc_shop"] {
                    assert_eq!(first_states[capability], "complete");
                    assert_eq!(hidden_states[capability], "partial");
                }
                assert_eq!(hidden_states["quest"], "unknown");
                assert!(hidden.entities.iter().any(|row| row["content_key"] == candidate_quest));
                let exported = serde_json::to_string(&hidden_source)?;
                for key in [&hidden_key, candidate_quest, "oteryn:test.hidden_quest", "oteryn:test.hidden_area"] {
                    assert!(!exported.contains(key));
                }
                Ok(())
            })?
            .join()
            .map_err(|_| "public view test thread failed")?
    }
}
