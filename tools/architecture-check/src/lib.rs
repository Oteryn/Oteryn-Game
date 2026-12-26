//! Machine validation for workspace membership, roles and internal edges.

mod client_fragments;
pub mod client_layering;
pub mod client_structure;
mod dispatch_packages;
mod gameplay;
pub mod logging;
mod qualification;
mod sources;

use gameplay::GameplayPolicy;
use serde_json::Value;
use sources::collect_rust_sources;
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Component, Path};
use std::process::Command;

#[derive(Debug)]
struct Policy {
    members: BTreeSet<String>,
    paths: BTreeSet<String>,
    member_paths: BTreeMap<String, String>,
    production: BTreeSet<String>,
    production_roots: BTreeSet<String>,
    synthetic: BTreeSet<String>,
    test: BTreeSet<String>,
    tool: BTreeSet<String>,
    forbidden_fragments: Vec<String>,
    /// Normal and build internal dependency edges: walked by `validate_acyclic` and
    /// `validate_production_closure`.
    edges: BTreeMap<String, BTreeSet<String>>,
    /// Dev-only internal dependency edges (`[dev-dependencies]` with a workspace `path`):
    /// checked for exact equality against `cargo metadata`, like `edges`, but never walked by
    /// `validate_production_closure` — a dev/qualification-only member reachable only through a
    /// dev edge is not part of the shipped production closure. Unlisted members default to no
    /// dev edges.
    dev_edges: BTreeMap<String, BTreeSet<String>>,
    gameplay: GameplayPolicy,
}

/// One workspace member's internal dependency edges, split by `cargo metadata` dependency
/// `kind`: `normal` covers `kind: null` (an ordinary `[dependencies]` entry) and `kind: "build"`
/// (`[build-dependencies]`); `dev` covers `kind: "dev"` (`[dev-dependencies]`) only.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
struct MemberEdges {
    normal: BTreeSet<String>,
    dev: BTreeSet<String>,
}

struct MemberPathMapping {
    members: BTreeSet<String>,
    paths: BTreeSet<String>,
    mapping: BTreeMap<String, String>,
}

pub fn validate_workspace(root: &Path) -> Result<(), String> {
    let policy = parse_policy(&root.join("workspace-boundaries.toml"))?;
    validate_policy_shape(&policy)?;
    let metadata = cargo_metadata(root)?;
    let actual = validate_workspace_package_paths(&policy, &metadata)?;
    let actual_edges = internal_edges(&metadata, &actual)?;
    validate_declared_edges(&policy, &actual_edges)?;
    validate_acyclic(&policy.edges)?;
    validate_production_closure(&policy)?;
    gameplay::validate(root, &policy, &metadata)?;
    validate_restricted_calls(root)?;
    if policy.paths.contains("apps/client") && policy.paths.contains("apps/game-server") {
        qualification::validate(root)?;
    }
    client_layering::validate(root, &metadata)?;
    if root.join("docs/contracts/logging/events").is_dir() {
        logging::validate(root, false)?;
    }
    if root.join("crates/client-ui").is_dir() {
        client_structure::validate(root)?;
    }
    for member in &policy.members {
        if policy
            .forbidden_fragments
            .iter()
            .any(|fragment| member.contains(fragment))
        {
            return Err(format!(
                "forbidden package name entered workspace: {member}"
            ));
        }
    }
    Ok(())
}

fn validate_workspace_package_paths(
    policy: &Policy,
    metadata: &Value,
) -> Result<BTreeSet<String>, String> {
    let actual_paths = workspace_package_paths(metadata)?;
    let actual = actual_paths.keys().cloned().collect::<BTreeSet<_>>();
    if actual != policy.members {
        return Err(format!(
            "workspace members differ: expected {:?}, actual {:?}",
            policy.members, actual
        ));
    }
    if actual_paths != policy.member_paths {
        return Err(format!(
            "workspace package paths differ: expected {:?}, actual {:?}",
            policy.member_paths, actual_paths
        ));
    }
    Ok(actual)
}

/// Every member's declared `[edges]` (normal + build) and `[dev_edges]` (dev-only) must exactly
/// equal what `cargo metadata` observes. A member absent from `[dev_edges]` is expected to have
/// no dev-only internal edges.
fn validate_declared_edges(
    policy: &Policy,
    actual_edges: &BTreeMap<String, MemberEdges>,
) -> Result<(), String> {
    for member in &policy.members {
        let expected = policy
            .edges
            .get(member)
            .ok_or_else(|| format!("missing edge declaration for {member}"))?;
        let observed = actual_edges
            .get(member)
            .map(|edges| &edges.normal)
            .cloned()
            .unwrap_or_default();
        if &observed != expected {
            return Err(format!(
                "internal edges differ for {member}: expected {expected:?}, actual {observed:?}"
            ));
        }
        let expected_dev = policy.dev_edges.get(member).cloned().unwrap_or_default();
        let observed_dev = actual_edges
            .get(member)
            .map(|edges| &edges.dev)
            .cloned()
            .unwrap_or_default();
        if observed_dev != expected_dev {
            return Err(format!(
                "internal dev edges differ for {member}: expected {expected_dev:?}, actual {observed_dev:?}"
            ));
        }
    }
    Ok(())
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Section {
    None,
    Edges,
    DevEdges,
    GameplayLayers,
    GameplaySameLayerEdges,
    GameplayRules,
}

fn parse_policy(path: &Path) -> Result<Policy, String> {
    let content = fs::read_to_string(path)
        .map_err(|error| format!("cannot read {}: {error}", path.display()))?;
    let mut arrays: BTreeMap<String, Vec<String>> = BTreeMap::new();
    let mut forbidden_fragments = Vec::new();
    let mut edges = BTreeMap::new();
    let mut dev_edges = BTreeMap::new();
    let mut gameplay = GameplayPolicy::default();
    let mut section = Section::None;
    for raw_line in content.lines() {
        let line = raw_line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if line == "[edges]" {
            section = Section::Edges;
            continue;
        }
        if line == "[dev_edges]" {
            section = Section::DevEdges;
            continue;
        }
        if line == "[gameplay_layers]" {
            section = Section::GameplayLayers;
            continue;
        }
        if line == "[gameplay_same_layer_edges]" {
            section = Section::GameplaySameLayerEdges;
            continue;
        }
        if line == "[gameplay_rules]" {
            section = Section::GameplayRules;
            continue;
        }
        if line.starts_with('[') {
            return Err(format!("unknown workspace boundary section {line}"));
        }
        let Some((key, value)) = line.split_once(" = ") else {
            continue;
        };
        if key == "schema_version" {
            if value != "1" {
                return Err("unsupported workspace boundary schema".to_owned());
            }
            continue;
        }
        if section == Section::GameplayRules && key == "boss_identifier_mode" {
            gameplay.boss_identifier_mode = serde_json::from_str(value)
                .map_err(|error| format!("invalid boss identifier mode: {error}"))?;
            continue;
        }
        let parsed: Vec<String> = serde_json::from_str(value)
            .map_err(|error| format!("invalid array for {key}: {error}"))?;
        match section {
            Section::GameplayLayers => gameplay.add_layer(key, parsed)?,
            Section::GameplaySameLayerEdges => {
                gameplay
                    .same_layer_edges
                    .insert(key.to_owned(), parsed.into_iter().collect());
            }
            Section::GameplayRules => gameplay.set_rule(key, parsed)?,
            Section::Edges => {
                edges.insert(key.to_owned(), parsed.into_iter().collect());
            }
            Section::DevEdges => {
                dev_edges.insert(key.to_owned(), parsed.into_iter().collect());
            }
            Section::None if key == "forbidden_package_fragments" => {
                forbidden_fragments = parsed;
            }
            Section::None => {
                arrays.insert(key.to_owned(), parsed);
            }
        }
    }
    let take = |key: &str| {
        arrays
            .get(key)
            .cloned()
            .ok_or_else(|| format!("missing policy array {key}"))
    };
    let members = take("members")?;
    let paths = take("paths")?;
    let member_paths = member_path_mapping(&members, &paths)?;
    let take_set = |key: &str| take(key).map(|values| values.into_iter().collect());
    Ok(Policy {
        members: member_paths.members,
        paths: member_paths.paths,
        member_paths: member_paths.mapping,
        production: take_set("production")?,
        production_roots: take_set("production_roots")?,
        synthetic: take_set("synthetic")?,
        test: take_set("test")?,
        tool: take_set("tool")?,
        forbidden_fragments,
        edges,
        dev_edges,
        gameplay,
    })
}

fn member_path_mapping(members: &[String], paths: &[String]) -> Result<MemberPathMapping, String> {
    if members.len() != paths.len() {
        return Err(format!(
            "workspace policy member/path cardinality differs: {} members, {} paths",
            members.len(),
            paths.len()
        ));
    }

    let member_set = members.iter().cloned().collect::<BTreeSet<_>>();
    if member_set.len() != members.len() {
        return Err("workspace policy contains a duplicate package name".to_owned());
    }
    let path_set = paths.iter().cloned().collect::<BTreeSet<_>>();
    if path_set.len() != paths.len() {
        return Err("workspace policy contains a duplicate package path".to_owned());
    }

    let mapping = members.iter().cloned().zip(paths.iter().cloned()).collect();
    Ok(MemberPathMapping {
        members: member_set,
        paths: path_set,
        mapping,
    })
}

fn validate_policy_shape(policy: &Policy) -> Result<(), String> {
    if policy.members.is_empty() {
        return Err("workspace policy must contain at least one member".to_owned());
    }
    if policy.paths.len() != policy.members.len() {
        return Err(format!(
            "workspace policy member/path cardinality differs: {} members, {} paths",
            policy.members.len(),
            policy.paths.len()
        ));
    }
    if policy.member_paths.keys().cloned().collect::<BTreeSet<_>>() != policy.members
        || policy
            .member_paths
            .values()
            .cloned()
            .collect::<BTreeSet<_>>()
            != policy.paths
    {
        return Err("workspace policy package/path mapping is ambiguous".to_owned());
    }
    if policy.production_roots.is_empty() {
        return Err("workspace policy must declare at least one production root".to_owned());
    }
    if !policy.production_roots.is_subset(&policy.production) {
        return Err("every production root must have the production release role".to_owned());
    }

    let role_sets = [
        &policy.production,
        &policy.synthetic,
        &policy.test,
        &policy.tool,
    ];
    let mut union = BTreeSet::new();
    for role in role_sets {
        for member in role {
            if !union.insert(member.clone()) {
                return Err(format!(
                    "package appears in multiple release roles: {member}"
                ));
            }
        }
    }
    if union != policy.members {
        return Err("release roles do not partition the workspace members".to_owned());
    }
    if policy.edges.keys().cloned().collect::<BTreeSet<_>>() != policy.members {
        return Err("edge declarations do not cover every workspace member".to_owned());
    }
    // [dev_edges] is sparse (a member with no dev-only internal edge is simply absent), but
    // every key and target it does name must still be a real workspace member.
    for (member, targets) in &policy.dev_edges {
        if !policy.members.contains(member) {
            return Err(format!(
                "dev edge declaration names unknown workspace member {member}"
            ));
        }
        for target in targets {
            if !policy.members.contains(target) {
                return Err(format!(
                    "dev edge from {member} names unknown workspace member {target}"
                ));
            }
        }
    }
    Ok(())
}

fn cargo_metadata(root: &Path) -> Result<Value, String> {
    let output = Command::new("cargo")
        .current_dir(root)
        .args([
            "metadata",
            "--offline",
            "--no-deps",
            "--format-version",
            "1",
            "--manifest-path",
            "Cargo.toml",
        ])
        .output()
        .map_err(|error| format!("cannot execute cargo metadata: {error}"))?;
    if !output.status.success() {
        return Err(format!(
            "cargo metadata failed: {}",
            String::from_utf8_lossy(&output.stderr)
        ));
    }
    serde_json::from_slice(&output.stdout)
        .map_err(|error| format!("cargo metadata JSON is invalid: {error}"))
}

fn workspace_package_paths(metadata: &Value) -> Result<BTreeMap<String, String>, String> {
    let member_ids = metadata
        .get("workspace_members")
        .and_then(Value::as_array)
        .ok_or_else(|| "metadata lacks workspace_members".to_owned())?
        .iter()
        .filter_map(Value::as_str)
        .collect::<BTreeSet<_>>();
    let packages = metadata
        .get("packages")
        .and_then(Value::as_array)
        .ok_or_else(|| "metadata lacks packages".to_owned())?;
    let workspace_root = metadata
        .get("workspace_root")
        .and_then(Value::as_str)
        .ok_or_else(|| "metadata lacks workspace_root".to_owned())?;
    let workspace_root = Path::new(workspace_root);
    let mut paths = BTreeMap::new();
    let mut observed_ids = BTreeSet::new();
    for package in packages {
        let id = package
            .get("id")
            .and_then(Value::as_str)
            .ok_or_else(|| "package lacks id".to_owned())?;
        if member_ids.contains(id) {
            observed_ids.insert(id);
            let name = package
                .get("name")
                .and_then(Value::as_str)
                .ok_or_else(|| "package lacks name".to_owned())?;
            let manifest_path = package
                .get("manifest_path")
                .and_then(Value::as_str)
                .ok_or_else(|| format!("workspace package {name} lacks manifest_path"))?;
            let manifest_directory = Path::new(manifest_path)
                .parent()
                .ok_or_else(|| format!("workspace package {name} has invalid manifest_path"))?
                .strip_prefix(workspace_root)
                .map_err(|_| {
                    format!(
                        "workspace package {name} manifest is outside workspace root: {manifest_path}"
                    )
                })?;
            let manifest_directory = portable_relative_path(manifest_directory)?;
            if paths.insert(name.to_owned(), manifest_directory).is_some() {
                return Err(format!(
                    "workspace metadata contains duplicate package name {name}"
                ));
            }
        }
    }
    if observed_ids.len() != member_ids.len() {
        return Err("metadata does not describe every workspace member".to_owned());
    }
    Ok(paths)
}

fn portable_relative_path(path: &Path) -> Result<String, String> {
    let mut parts = Vec::new();
    for component in path.components() {
        match component {
            Component::Normal(part) => parts.push(
                part.to_str()
                    .ok_or_else(|| "workspace manifest path is not UTF-8".to_owned())?,
            ),
            Component::CurDir => {}
            Component::ParentDir | Component::RootDir | Component::Prefix(_) => {
                return Err("workspace manifest path is not a relative directory".to_owned());
            }
        }
    }
    if parts.is_empty() {
        return Err("workspace package manifest cannot be at workspace root".to_owned());
    }
    Ok(parts.join("/"))
}

/// Every workspace member's internal (`path`-based) dependency edges, split into `normal`
/// (`kind: null` or `"build"`) and `dev` (`kind: "dev"`) by `cargo metadata`'s own dependency
/// `kind`. A member's edge only ever needs the strongest kind it is declared at: a name that
/// appears as both a normal and a dev-only internal dependency of the same member is folded into
/// `normal`, since the normal edge already carries it through every closure walk.
fn internal_edges(
    metadata: &Value,
    members: &BTreeSet<String>,
) -> Result<BTreeMap<String, MemberEdges>, String> {
    let packages = metadata
        .get("packages")
        .and_then(Value::as_array)
        .ok_or_else(|| "metadata lacks packages".to_owned())?;
    let mut edges = BTreeMap::new();
    for package in packages {
        let name = package
            .get("name")
            .and_then(Value::as_str)
            .ok_or_else(|| "package lacks name".to_owned())?;
        if !members.contains(name) {
            continue;
        }
        let mut member_edges = MemberEdges::default();
        for dependency in package
            .get("dependencies")
            .and_then(Value::as_array)
            .ok_or_else(|| format!("package {name} lacks dependencies"))?
        {
            if dependency.get("path").is_some_and(|value| !value.is_null()) {
                let dependency_name = dependency
                    .get("name")
                    .and_then(Value::as_str)
                    .ok_or_else(|| format!("dependency in {name} lacks name"))?;
                if !members.contains(dependency_name) {
                    continue;
                }
                let is_dev = dependency.get("kind").and_then(Value::as_str) == Some("dev");
                if is_dev {
                    member_edges.dev.insert(dependency_name.to_owned());
                } else {
                    member_edges.normal.insert(dependency_name.to_owned());
                }
            }
        }
        // A normal (or build) edge to the same target already carries it through every walk;
        // do not also report it as a dev edge.
        for target in &member_edges.normal {
            member_edges.dev.remove(target);
        }
        edges.insert(name.to_owned(), member_edges);
    }
    Ok(edges)
}

fn validate_acyclic(edges: &BTreeMap<String, BTreeSet<String>>) -> Result<(), String> {
    fn visit(
        node: &str,
        edges: &BTreeMap<String, BTreeSet<String>>,
        active: &mut BTreeSet<String>,
        complete: &mut BTreeSet<String>,
    ) -> Result<(), String> {
        if complete.contains(node) {
            return Ok(());
        }
        if !active.insert(node.to_owned()) {
            return Err(format!("internal dependency cycle reaches {node}"));
        }
        if let Some(children) = edges.get(node) {
            for child in children {
                visit(child, edges, active, complete)?;
            }
        }
        active.remove(node);
        complete.insert(node.to_owned());
        Ok(())
    }

    let mut active = BTreeSet::new();
    let mut complete = BTreeSet::new();
    for node in edges.keys() {
        visit(node, edges, &mut active, &mut complete)?;
    }
    Ok(())
}

fn validate_production_closure(policy: &Policy) -> Result<(), String> {
    let mut pending = policy.production_roots.iter().cloned().collect::<Vec<_>>();
    let mut visited = BTreeSet::new();
    while let Some(package) = pending.pop() {
        if !visited.insert(package.clone()) {
            continue;
        }
        if !policy.production.contains(&package) {
            return Err(format!(
                "production closure reaches non-production package {package}"
            ));
        }
        if let Some(dependencies) = policy.edges.get(&package) {
            pending.extend(dependencies.iter().cloned());
        }
    }
    Ok(())
}

/// Gameplay methods that only named files may name (PREM-WIRE-1): the Premium latch read that
/// runs a pre-delivery bypass is the Premium gate's own entry, so only its definition, the
/// coordinator's `settle` and the latch's PostgreSQL qualification may name it. The empty-latch
/// witness is minted only by that read once it holds the shared lock: since the witness type
/// lives in the domain crate, its constructor is public, so only its definition and the latch
/// read may name it.
const RESTRICTED_CALLS: &[(&str, &[&str])] = &[
    (
        "read_premium_activation_with",
        &[
            "crates/gameplay/durability/src/durability/premium_activation_latch.rs",
            "crates/gameplay/dispatch-core/src/gameplay_transport/spell_premium_coordinator.rs",
            "apps/game-server/tests/support/premium_activation_latch_postgres_cases.rs",
        ],
    ),
    (
        "EmptyLatchHeld::inside_gate",
        &[
            "crates/gameplay/domain/src/domain/premium.rs",
            "crates/gameplay/durability/src/durability/premium_activation_latch.rs",
        ],
    ),
];

/// The game-server and gameplay source trees scanned for [`RESTRICTED_CALLS`].
const RESTRICTED_CALL_ROOTS: &[&str] = &[
    "apps/game-server/src",
    "apps/game-server/tests",
    "crates/gameplay",
];

fn validate_restricted_calls(root: &Path) -> Result<(), String> {
    let mut files = Vec::new();
    for tree in RESTRICTED_CALL_ROOTS {
        collect_rust_sources(root, &root.join(tree), &mut files)?;
    }
    let violations = restricted_call_violations(&files);
    if violations.is_empty() {
        Ok(())
    } else {
        Err(format!(
            "restricted gameplay calls outside their allowed files: {}",
            violations.join(", ")
        ))
    }
}

/// `file: symbol` for every restricted symbol named in a file outside its allowed list.
fn restricted_call_violations(files: &[(String, String)]) -> Vec<String> {
    let mut violations = Vec::new();
    for (path, contents) in files {
        for (symbol, allowed) in RESTRICTED_CALLS {
            if contents.contains(symbol) && !allowed.contains(&path.as_str()) {
                violations.push(format!("{path}: {symbol}"));
            }
        }
    }
    violations.sort();
    violations
}

#[cfg(test)]
mod tests {
    use super::*;

    fn structural_policy() -> Policy {
        Policy {
            members: BTreeSet::from(["app".to_owned(), "foundation".to_owned()]),
            paths: BTreeSet::from(["apps/app".to_owned(), "crates/foundation".to_owned()]),
            member_paths: BTreeMap::from([
                ("app".to_owned(), "apps/app".to_owned()),
                ("foundation".to_owned(), "crates/foundation".to_owned()),
            ]),
            production: BTreeSet::from(["app".to_owned(), "foundation".to_owned()]),
            production_roots: BTreeSet::from(["app".to_owned()]),
            synthetic: BTreeSet::new(),
            test: BTreeSet::new(),
            tool: BTreeSet::new(),
            forbidden_fragments: vec!["canary".to_owned()],
            edges: BTreeMap::from([
                ("app".to_owned(), BTreeSet::from(["foundation".to_owned()])),
                ("foundation".to_owned(), BTreeSet::new()),
            ]),
            dev_edges: BTreeMap::new(),
            gameplay: GameplayPolicy::default(),
        }
    }

    fn metadata_with_paths(app_path: &str, foundation_path: &str) -> Value {
        serde_json::json!({
            "workspace_root": "/workspace",
            "workspace_members": ["app-id", "foundation-id"],
            "packages": [
                {
                    "id": "app-id",
                    "name": "app",
                    "manifest_path": format!("/workspace/{app_path}/Cargo.toml")
                },
                {
                    "id": "foundation-id",
                    "name": "foundation",
                    "manifest_path": format!("/workspace/{foundation_path}/Cargo.toml")
                }
            ]
        })
    }

    /// `structural_policy()`'s two members, plus a third `tool` package `app` may reach only
    /// through an internal dependency of the given `kind` (`None` for a plain `[dependencies]`
    /// entry, `Some("dev")` for `[dev-dependencies]`).
    fn metadata_with_tool_dependency(kind: Option<&str>) -> Value {
        serde_json::json!({
            "workspace_root": "/workspace",
            "workspace_members": ["app-id", "foundation-id", "tool-id"],
            "packages": [
                {
                    "id": "app-id",
                    "name": "app",
                    "manifest_path": "/workspace/apps/app/Cargo.toml",
                    "dependencies": [
                        {
                            "name": "foundation",
                            "path": "/workspace/crates/foundation",
                            "kind": Value::Null
                        },
                        {
                            "name": "tool",
                            "path": "/workspace/tools/tool",
                            "kind": kind
                        }
                    ]
                },
                {
                    "id": "foundation-id",
                    "name": "foundation",
                    "manifest_path": "/workspace/crates/foundation/Cargo.toml",
                    "dependencies": []
                },
                {
                    "id": "tool-id",
                    "name": "tool",
                    "manifest_path": "/workspace/tools/tool/Cargo.toml",
                    "dependencies": []
                }
            ]
        })
    }

    fn structural_policy_with_tool() -> Policy {
        let mut policy = structural_policy();
        policy.members.insert("tool".to_owned());
        policy.paths.insert("tools/tool".to_owned());
        policy
            .member_paths
            .insert("tool".to_owned(), "tools/tool".to_owned());
        policy.tool.insert("tool".to_owned());
        policy.edges.insert("tool".to_owned(), BTreeSet::new());
        policy
    }

    fn checked_in_policy() -> Result<Policy, String> {
        let root = Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .and_then(Path::parent)
            .ok_or_else(|| "cannot resolve workspace root".to_owned())?;
        parse_policy(&root.join("workspace-boundaries.toml"))
    }

    #[test]
    fn client_closure_admits_session_tcp_and_its_session_crates() -> Result<(), String> {
        let policy = checked_in_policy()?;
        validate_policy_shape(&policy)?;
        validate_production_closure(&policy)?;
        assert!(policy.edges["oteryn-client"].contains("oteryn-session-tcp"));
        assert!(policy.edges["oteryn-session-tcp"].contains("oteryn-session"));
        assert!(policy.edges["oteryn-session"].contains("oteryn-protocol-oteryn"));
        assert!(
            !policy
                .forbidden_fragments
                .iter()
                .any(|fragment| "oteryn-session-tcp".contains(fragment.as_str()))
        );
        Ok(())
    }

    #[test]
    fn client_edge_to_canary_synthetic_tool_or_dev_client_still_fails_closure() -> Result<(), String>
    {
        let policy = checked_in_policy()?;
        assert!(policy.production.contains("oteryn-client-simulation"));
        assert!(policy.edges["oteryn-client"].contains("oteryn-client-simulation"));
        assert!(policy.production.contains("oteryn-client-domain"));
        assert!(policy.edges["oteryn-client"].contains("oteryn-client-domain"));
        for target in [
            "oteryn-synthetic-assets",
            "oteryn-dev-client",
            "oteryn-synthetic-client-harness",
            "oteryn-client-simulation",
            "oteryn-architecture-check",
            "oteryn-test-support",
        ] {
            let mut policy = checked_in_policy()?;
            assert!(policy.members.contains(target), "{target} missing");
            // Simulation now has a production caller. Retain the negative fixture for
            // a synthetic simulation package rather than rejecting its real owner.
            if target == "oteryn-client-simulation" {
                policy.production.remove(target);
                policy.synthetic.insert(target.to_owned());
            }
            if let Some(edges) = policy.edges.get_mut("oteryn-client") {
                edges.insert(target.to_owned());
            }
            assert!(
                validate_production_closure(&policy).is_err(),
                "closure accepted client -> {target}"
            );
        }
        Ok(())
    }

    #[test]
    fn session_tcp_edge_to_dev_client_still_fails_closure() -> Result<(), String> {
        let mut policy = checked_in_policy()?;
        if let Some(edges) = policy.edges.get_mut("oteryn-session-tcp") {
            edges.insert("oteryn-dev-client".to_owned());
        }
        assert!(validate_production_closure(&policy).is_err());
        Ok(())
    }

    #[test]
    fn checked_in_policy_is_structurally_valid() -> Result<(), String> {
        let root = Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .and_then(Path::parent)
            .ok_or_else(|| "cannot resolve workspace root".to_owned())?;
        let policy = parse_policy(&root.join("workspace-boundaries.toml"))?;
        validate_policy_shape(&policy)
    }

    #[test]
    fn checked_in_workspace_metadata_matches_declared_paths() -> Result<(), String> {
        let root = Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .and_then(Path::parent)
            .ok_or_else(|| "cannot resolve workspace root".to_owned())?;
        let policy = parse_policy(&root.join("workspace-boundaries.toml"))?;
        let metadata = cargo_metadata(root)?;
        validate_workspace_package_paths(&policy, &metadata)?;
        Ok(())
    }

    #[test]
    fn same_cardinality_wrong_manifest_path_fails() {
        let metadata = metadata_with_paths("apps/wrong", "crates/foundation");
        assert!(validate_workspace_package_paths(&structural_policy(), &metadata).is_err());
    }

    #[test]
    fn same_path_set_paired_to_wrong_packages_fails() {
        let metadata = metadata_with_paths("crates/foundation", "apps/app");
        assert!(validate_workspace_package_paths(&structural_policy(), &metadata).is_err());
    }

    #[test]
    fn duplicate_policy_package_or_path_fails_closed() {
        let members = vec!["app".to_owned(), "app".to_owned()];
        let paths = vec!["apps/app".to_owned(), "apps/other".to_owned()];
        assert!(member_path_mapping(&members, &paths).is_err());

        let members = vec!["app".to_owned(), "foundation".to_owned()];
        let paths = vec!["apps/app".to_owned(), "apps/app".to_owned()];
        assert!(member_path_mapping(&members, &paths).is_err());
    }

    #[test]
    fn duplicate_metadata_package_name_fails_closed() {
        let mut metadata = metadata_with_paths("apps/app", "crates/foundation");
        metadata["packages"][1]["name"] = Value::String("app".to_owned());
        assert!(workspace_package_paths(&metadata).is_err());
    }

    #[test]
    fn structural_policy_does_not_freeze_member_count() -> Result<(), String> {
        validate_policy_shape(&structural_policy())
    }

    #[test]
    fn production_root_cannot_reach_synthetic_member() {
        let mut policy = structural_policy();
        policy.members.insert("fixture".to_owned());
        policy.paths.insert("crates/fixture".to_owned());
        policy
            .member_paths
            .insert("fixture".to_owned(), "crates/fixture".to_owned());
        policy.synthetic.insert("fixture".to_owned());
        policy.edges.insert("fixture".to_owned(), BTreeSet::new());
        if let Some(dependencies) = policy.edges.get_mut("app") {
            dependencies.insert("fixture".to_owned());
        }

        assert!(validate_policy_shape(&policy).is_ok());
        assert!(validate_production_closure(&policy).is_err());
    }

    #[test]
    fn production_root_must_have_production_role() {
        let mut policy = structural_policy();
        policy.production_roots = BTreeSet::from(["fixture".to_owned()]);
        assert!(validate_policy_shape(&policy).is_err());
    }

    #[test]
    fn internal_edges_splits_normal_build_and_dev_by_kind() -> Result<(), String> {
        let members =
            BTreeSet::from(["app".to_owned(), "foundation".to_owned(), "tool".to_owned()]);
        for (kind, expect_dev) in [(None, false), (Some("build"), false), (Some("dev"), true)] {
            let metadata = metadata_with_tool_dependency(kind);
            let edges = internal_edges(&metadata, &members)?;
            let app = edges.get("app").cloned().unwrap_or_default();
            assert!(app.normal.contains("foundation"), "{kind:?}");
            assert_eq!(app.normal.contains("tool"), !expect_dev, "{kind:?}");
            assert_eq!(app.dev.contains("tool"), expect_dev, "{kind:?}");
        }
        Ok(())
    }

    /// A dev edge from a production root to a `tool` package is declared in `[dev_edges]` and
    /// never walked by `validate_production_closure`, so it passes.
    #[test]
    fn declared_dev_edge_from_production_root_to_tool_passes_closure() -> Result<(), String> {
        let metadata = metadata_with_tool_dependency(Some("dev"));
        let members =
            BTreeSet::from(["app".to_owned(), "foundation".to_owned(), "tool".to_owned()]);
        let actual_edges = internal_edges(&metadata, &members)?;

        let mut policy = structural_policy_with_tool();
        policy
            .dev_edges
            .insert("app".to_owned(), BTreeSet::from(["tool".to_owned()]));

        validate_declared_edges(&policy, &actual_edges)?;
        assert!(validate_production_closure(&policy).is_ok());
        Ok(())
    }

    /// The same dev edge, left undeclared in `[dev_edges]`, fails the exact-equality check
    /// before closure is even considered.
    #[test]
    fn undeclared_dev_edge_fails() -> Result<(), String> {
        let metadata = metadata_with_tool_dependency(Some("dev"));
        let members =
            BTreeSet::from(["app".to_owned(), "foundation".to_owned(), "tool".to_owned()]);
        let actual_edges = internal_edges(&metadata, &members)?;

        let policy = structural_policy_with_tool();
        assert!(!policy.dev_edges.contains_key("app"));
        assert!(validate_declared_edges(&policy, &actual_edges).is_err());
        Ok(())
    }

    /// The same dependency as a *normal* (non-dev) edge from a production root to a `tool`
    /// package still fails `validate_production_closure`, exactly as before this change: only
    /// `[dev_edges]` is exempt, `[edges]` semantics are unchanged.
    #[test]
    fn normal_edge_from_production_root_to_tool_still_fails_closure() -> Result<(), String> {
        let metadata = metadata_with_tool_dependency(None);
        let members =
            BTreeSet::from(["app".to_owned(), "foundation".to_owned(), "tool".to_owned()]);
        let actual_edges = internal_edges(&metadata, &members)?;

        let mut policy = structural_policy_with_tool();
        if let Some(dependencies) = policy.edges.get_mut("app") {
            dependencies.insert("tool".to_owned());
        }

        validate_declared_edges(&policy, &actual_edges)?;
        assert!(validate_production_closure(&policy).is_err());
        Ok(())
    }

    #[test]
    fn dev_edge_naming_unknown_member_fails_shape() {
        let mut policy = structural_policy();
        policy
            .dev_edges
            .insert("app".to_owned(), BTreeSet::from(["ghost".to_owned()]));
        assert!(validate_policy_shape(&policy).is_err());
    }

    #[test]
    fn the_premium_bypass_read_is_named_only_by_the_gate_and_its_qualification() {
        let call = "root.read_premium_activation_with(&mut slot).await";
        let allowed = [
            "crates/gameplay/durability/src/durability/premium_activation_latch.rs",
            "crates/gameplay/dispatch-core/src/gameplay_transport/spell_premium_coordinator.rs",
            "apps/game-server/tests/support/premium_activation_latch_postgres_cases.rs",
        ];
        let files: Vec<(String, String)> = allowed
            .iter()
            .map(|path| ((*path).to_owned(), call.to_owned()))
            .collect();
        assert!(restricted_call_violations(&files).is_empty());

        let sibling = vec![(
            "crates/gameplay/dispatch/src/gameplay_transport/guild_daily.rs".to_owned(),
            call.to_owned(),
        )];
        assert_eq!(
            restricted_call_violations(&sibling),
            vec![
                "crates/gameplay/dispatch/src/gameplay_transport/guild_daily.rs: \
                 read_premium_activation_with"
                    .to_owned()
            ]
        );
        let unrelated = vec![(
            "crates/gameplay/dispatch/src/gameplay_transport/guild_daily.rs".to_owned(),
            "root.read_premium_activation().await".to_owned(),
        )];
        assert!(restricted_call_violations(&unrelated).is_empty());
    }

    #[test]
    fn the_empty_latch_witness_is_minted_only_by_the_latch_read() {
        let mint = "let held = EmptyLatchHeld::inside_gate();";
        let allowed = vec![(
            "crates/gameplay/durability/src/durability/premium_activation_latch.rs".to_owned(),
            mint.to_owned(),
        )];
        assert!(restricted_call_violations(&allowed).is_empty());

        let forged = vec![(
            "crates/gameplay/dispatch/src/gameplay_transport/spell_premium_coordinator.rs"
                .to_owned(),
            mint.to_owned(),
        )];
        assert_eq!(
            restricted_call_violations(&forged),
            vec![
                "crates/gameplay/dispatch/src/gameplay_transport/spell_premium_coordinator.rs: \
                 EmptyLatchHeld::inside_gate"
                    .to_owned()
            ]
        );
        let lent = vec![(
            "crates/gameplay/dispatch/src/gameplay_transport/spell_premium_coordinator.rs"
                .to_owned(),
            "PremiumStatus::NotActivated(PreDelivery::inside_gate(held))".to_owned(),
        )];
        assert!(restricted_call_violations(&lent).is_empty());
    }

    #[test]
    fn checked_in_game_server_names_restricted_calls_only_where_allowed() -> Result<(), String> {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        validate_restricted_calls(&root)
    }
}
