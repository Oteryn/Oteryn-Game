use super::build_mechanics::emit_cargo_directive;
use std::collections::{BTreeMap, BTreeSet};
use std::error::Error;
use std::fs;
use std::path::{Path, PathBuf};

const SHARD_ENV: &str = "OTERYN_DISPATCH_PG_SHARD";
const UNITS_ENV: &str = "OTERYN_DISPATCH_PG_UNITS";

pub fn configure(root: &Path, out: &Path) -> Result<(), Box<dyn Error>> {
    emit_cargo_directive("rerun-if-env-changed", SHARD_ENV);
    emit_cargo_directive("rerun-if-env-changed", UNITS_ENV);
    emit_cargo_directive("rustc-check-cfg", "cfg(oteryn_pg_shard_primary)");
    emit_cargo_directive("rustc-check-cfg", "cfg(oteryn_pg_shard_secondary)");

    let separate_units = match std::env::var(UNITS_ENV) {
        Err(std::env::VarError::NotPresent) => false,
        value => match value?.as_str() {
            "separate" => true,
            mode => return Err(format!("{UNITS_ENV}={mode:?} must be separate").into()),
        },
    };
    let (shard, count) = match std::env::var(SHARD_ENV) {
        Err(std::env::VarError::NotPresent) => {
            if separate_units {
                return Err(
                    format!("{UNITS_ENV}=separate requires {SHARD_ENV}=k/n with n >= 2").into(),
                );
            }
            emit_cargo_directive("rustc-cfg", "oteryn_pg_shard_primary");
            return Ok(());
        }
        value => {
            let spec = value?;
            spec.split_once('/')
                .and_then(|(k, n)| Some((k.parse::<usize>().ok()?, n.parse::<usize>().ok()?)))
                .filter(|&(k, n)| (1..=n).contains(&k))
                .ok_or_else(|| format!("{SHARD_ENV}={spec:?} must be k/n with 1 <= k <= n"))?
        }
    };
    if separate_units && count < 2 {
        return Err(format!("{UNITS_ENV}=separate requires {SHARD_ENV}=k/n with n >= 2").into());
    }
    if shard == 1 {
        emit_cargo_directive("rustc-cfg", "oteryn_pg_shard_primary");
    } else {
        emit_cargo_directive("rustc-cfg", "oteryn_pg_shard_secondary");
    }

    let static_owner = root.join("src/gameplay_transport/monk_save_postgres_tests.rs");
    emit_cargo_directive("rerun-if-changed", static_owner.display());
    let mounts = out.join("postgres_tests_mounts.rs");
    if separate_units && shard == 1 {
        fs::write(mounts, "")?;
        let support_mounts = out.join("postgres_test_support_mounts.rs");
        let support = fs::read_to_string(&support_mounts)?;
        fs::write(
            support_mounts,
            primary_support_mounts(&static_owner, &support)?,
        )?;
        return Ok(());
    }
    let first_family_shard = if separate_units { 2 } else { 1 };
    let source = fs::read_to_string(&mounts)?;
    let mut groups = Vec::new();
    let mut reward_claim_group = Vec::new();
    let mut reward_claim_bytes = 0;
    // The dragon essence case runs through the all-charms outgoing scenario.
    let mut outgoing_charm_group = Vec::new();
    let mut outgoing_charm_bytes = 0;
    let mut lines = source.lines();
    while let Some(path_line) = lines.next() {
        let module = lines.next().ok_or("expected a module after #[path]")?;
        let (path, _) = path_attribute(path_line).ok_or("expected a mount path")?;
        let bytes = source_bytes(Path::new(path))?;
        // The reward USE proof pins qready1_reward_claims.rs. Keep its callers
        // in the same shard so that the proof-bearing source stays intact.
        // The Skull of Ratha coverage case also calls the shared M35 scenario.
        // Train 4 C01 calls the same fixture through its Pits of Inferno case.
        if matches!(
            module,
            "mod bear_room_beggar_battle_axe;"
                | "mod m35_claim_sets;"
                | "mod qa_global_reward_corrections;"
                | "mod qc_chests;"
                | "mod qready1_reward_claims;"
        ) || module.starts_with("mod r4_c01_")
        {
            reward_claim_group.push((path_line, module));
            reward_claim_bytes += bytes;
        } else if matches!(
            module,
            "mod all_charms_dragon_essence;" | "mod all_charms_outgoing;"
        ) {
            outgoing_charm_group.push((path_line, module));
            outgoing_charm_bytes += bytes;
        } else {
            groups.push((bytes, vec![(path_line, module)]));
        }
    }
    if !reward_claim_group.is_empty() {
        groups.push((reward_claim_bytes, reward_claim_group));
    }
    if !outgoing_charm_group.is_empty() {
        groups.push((outgoing_charm_bytes, outgoing_charm_group));
    }
    groups.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1[0].1.cmp(b.1[0].1)));

    // Reserve room for the explicit test mounts in the primary shard. Common support is
    // the same size in every shard and does not affect assignment.
    let mut sizes = vec![0; count - first_family_shard + 1];
    if !separate_units {
        sizes[0] = source_bytes(&static_owner)?;
    }
    let mut kept = Vec::new();
    for (bytes, group) in groups {
        let lightest = (0..sizes.len())
            .min_by_key(|&i| (sizes[i], i))
            .ok_or("expected at least one shard")?;
        sizes[lightest] += bytes;
        if lightest + first_family_shard == shard {
            kept.extend(group);
        }
    }
    kept.sort_unstable();
    let mounts_text: String = kept
        .into_iter()
        .map(|(path, module)| format!("{path}\n{module}\n"))
        .collect();
    fs::write(mounts, mounts_text)?;
    Ok(())
}

/// Keep the transitive support closure of the static primary test owner.
fn primary_support_mounts(owner: &Path, support: &str) -> Result<String, Box<dyn Error>> {
    let mut modules = BTreeMap::new();
    let mut lines = support.lines();
    while let Some(attribute) = lines.next() {
        let (path, _) = path_attribute(attribute).ok_or("expected a support mount path")?;
        let module = lines
            .next()
            .ok_or("expected a support module after #[path]")?;
        let name = module
            .strip_prefix("mod ")
            .and_then(|name| name.strip_suffix(';'))
            .ok_or("expected a support module declaration")?;
        modules.insert(name, (Path::new(path), attribute, module));
    }

    let mut scanned = BTreeSet::new();
    let mut kept = BTreeSet::new();
    let mut pending = vec![owner.to_owned()];
    while let Some(path) = pending.pop() {
        let path = path.canonicalize()?;
        if !scanned.insert(path.clone()) {
            continue;
        }
        let source = fs::read_to_string(&path)?;
        let dir = path.parent().ok_or("test source must have a parent")?;
        primary_children(&path, dir, &source, &mut pending)?;

        for name in support_references(&source) {
            if let Some((&name, &(path, _, _))) = modules.get_key_value(name)
                && kept.insert(name)
            {
                pending.push(path.to_owned());
            }
        }
    }
    for path in scanned {
        if path != owner {
            emit_cargo_directive("rerun-if-changed", path.display());
        }
    }
    Ok(modules
        .into_iter()
        .filter(|(name, _)| kept.contains(*name))
        .map(|(_, (_, path, module))| format!("{path}\n{module}\n"))
        .collect())
}

/// A module may be imported under an alias or at the end of a grouped use
/// tree, so retain those references in addition to qualified paths.
fn support_references(source: &str) -> impl Iterator<Item = &str> {
    fn is_identifier(c: char) -> bool {
        c.is_alphanumeric() || c == '_'
    }
    let qualified = source.split_inclusive("::").filter_map(|part| {
        part.strip_suffix("::")?
            .trim_end()
            .rsplit(|c| !is_identifier(c))
            .next()
    });
    let imports = source.match_indices("use").filter_map(|(offset, token)| {
        let before = &source[..offset];
        let after = &source[offset + token.len()..];
        if before.ends_with(is_identifier) || !after.starts_with(char::is_whitespace) {
            return None;
        }
        after.split_once(';').map(|(tree, _)| tree)
    });
    qualified.chain(imports.flat_map(|tree| tree.split(|c| !is_identifier(c))))
}

fn primary_children(
    path: &Path,
    dir: &Path,
    source: &str,
    pending: &mut Vec<PathBuf>,
) -> Result<(), Box<dyn Error>> {
    let mut override_path = None;
    for line in source.lines().map(str::trim) {
        let line = if let Some((child, rest)) = path_attribute(line) {
            override_path = Some(child);
            rest
        } else {
            line
        };
        if let Some(child) = line
            .strip_prefix("include!(\"")
            .and_then(|line| line.strip_suffix("\");"))
        {
            pending.push(dir.join(child));
        } else if let Some(name) = line
            .rsplit_once("mod ")
            .and_then(|(_, end)| end.strip_suffix(';'))
            .filter(|name| {
                !name.is_empty() && name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
            })
        {
            if let Some(child) = override_path
                .take()
                .map(|child| dir.join(child))
                .or_else(|| default_module_path(path, dir, name))
            {
                pending.push(child);
            }
        } else if !line.starts_with("#[") && !line.starts_with("//") && !line.is_empty() {
            override_path = None;
        }
    }

    let mut directories = vec![path.with_extension("")];
    while let Some(directory) = directories.pop() {
        if directory == path || !directory.is_dir() {
            continue;
        }
        for entry in fs::read_dir(directory)? {
            let entry = entry?;
            let kind = entry.file_type()?;
            if kind.is_dir() {
                directories.push(entry.path());
            } else if entry.path().extension().is_some_and(|ext| ext == "rs") {
                pending.push(entry.path());
            }
        }
    }
    Ok(())
}

fn path_attribute(line: &str) -> Option<(&str, &str)> {
    let quoted = line
        .strip_prefix("#[path")?
        .trim_start()
        .strip_prefix('=')?
        .trim_start()
        .strip_prefix('"')?;
    let (path, rest) = quoted.split_once('"')?;
    Some((path, rest.trim_start().strip_prefix(']')?.trim_start()))
}

/// Count an entry and its out-of-line Rust modules, including named `#[path]` mounts
/// outside the module's own directory. Inline modules are already in the file size.
fn source_bytes(path: &Path) -> Result<u64, Box<dyn Error>> {
    let source = fs::read_to_string(path)?;
    let dir = path.parent().ok_or("test source must have a parent")?;
    let mut size = source.len() as u64;
    let mut override_path = None;
    for line in source.lines().map(str::trim) {
        let line = if let Some((child, rest)) = path_attribute(line) {
            override_path = Some(child);
            rest
        } else {
            line
        };
        if let Some(child) = line
            .strip_prefix("include!(\"")
            .and_then(|line| line.strip_suffix("\");"))
        {
            size += source_bytes(&dir.join(child))?;
        } else if let Some(name) = line
            .rsplit_once("mod ")
            .and_then(|(_, end)| end.strip_suffix(';'))
            .filter(|name| {
                !name.is_empty() && name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
            })
        {
            let child = if let Some(child) = override_path.take() {
                Some(dir.join(child))
            } else {
                default_module_path(path, dir, name)
            };
            if let Some(child) = child {
                size += source_bytes(&child)?;
            }
        } else if !line.starts_with("#[") && !line.starts_with("//") && !line.is_empty() {
            override_path = None;
        }
    }
    Ok(size)
}

fn default_module_path(path: &Path, dir: &Path, name: &str) -> Option<PathBuf> {
    let stem = path.file_stem()?;
    [dir.join(stem), dir.to_owned()]
        .into_iter()
        .flat_map(|parent| {
            [
                parent.join(format!("{name}.rs")),
                parent.join(name).join("mod.rs"),
            ]
        })
        .find(|candidate| candidate.is_file())
}
