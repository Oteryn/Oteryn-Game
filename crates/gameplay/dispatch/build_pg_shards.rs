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
    let support_mounts = out.join("postgres_test_support_mounts.rs");
    let support_source = fs::read_to_string(&support_mounts)?;
    let support = Support::load(&support_source)?;
    let owner_needs = support.needs(&static_owner)?;
    if separate_units && shard == 1 {
        fs::write(mounts, "")?;
        fs::write(support_mounts, support.mounts(&owner_needs))?;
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
    // Ornamented Shield uses the Six Rubies Destroy Field journey helpers.
    let mut field_group = Vec::new();
    let mut field_bytes = 0;
    // The QCX scenario calls the full Threatened Dreams tool interaction.
    let mut dreams_group = Vec::new();
    let mut dreams_bytes = 0;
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
        } else if matches!(
            module,
            "mod quest_full_six_rubies_quest;" | "mod quest_full_ornamented_shield_quest;"
        ) {
            field_group.push((path_line, module));
            field_bytes += bytes;
        } else if matches!(
            module,
            "mod qcx_threatened_dreams;" | "mod quest_full_threatened_dreams_quest;"
        ) {
            dreams_group.push((path_line, module));
            dreams_bytes += bytes;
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
    if !field_group.is_empty() {
        groups.push((field_bytes, field_group));
    }
    if !dreams_group.is_empty() {
        groups.push((dreams_bytes, dreams_group));
    }
    let mut families = Vec::new();
    for (bytes, mounts) in groups {
        let mut needs = owner_needs.clone();
        for (path_line, _) in &mounts {
            let (path, _) = path_attribute(path_line).ok_or("expected a mount path")?;
            needs.extend(support.needs(Path::new(path))?);
        }
        families.push(Family {
            bytes,
            support_bytes: support.bytes(&needs),
            needs,
            mounts,
        });
    }
    // Reserve room for the explicit test mounts in the primary shard.
    let mut reserved = vec![0; count - first_family_shard + 1];
    if !separate_units {
        reserved[0] = source_bytes(&static_owner)?;
    }
    let kept = assign_families(&support, families, &reserved)?
        .into_iter()
        .nth(shard - first_family_shard)
        .ok_or("expected at least one shard")?;
    let mut needs = owner_needs;
    let mut kept_mounts = Vec::new();
    for family in kept {
        needs.extend(family.needs);
        kept_mounts.extend(family.mounts);
    }
    kept_mounts.sort_unstable();
    let mounts_text: String = kept_mounts
        .into_iter()
        .map(|(path, module)| format!("{path}\n{module}\n"))
        .collect();
    fs::write(mounts, mounts_text)?;
    fs::write(support_mounts, support.mounts(&needs))?;
    Ok(())
}

/// Test entries that must compile together, with every support module they reach.
struct Family<'a> {
    bytes: u64,
    support_bytes: u64,
    needs: BTreeSet<&'a str>,
    mounts: Vec<(&'a str, &'a str)>,
}

#[derive(Default)]
struct Shard<'a> {
    bytes: u64,
    needs: BTreeSet<&'a str>,
    families: Vec<usize>,
}

/// Assign families by the source each shard compiles: its tests and the support they reach.
///
/// About half of the families reach one large connected group of support modules. Spreading
/// them over every shard compiles that group in each of them, so try each number of shards
/// for those families and keep the split whose largest shard is the smallest.
fn assign_families<'a>(
    support: &Support<'a>,
    mut families: Vec<Family<'a>>,
    reserved: &[u64],
) -> Result<Vec<Vec<Family<'a>>>, Box<dyn Error>> {
    let half = support
        .modules
        .values()
        .map(|module| module.bytes)
        .sum::<u64>()
        / 2;
    families.sort_by(|a, b| {
        (b.support_bytes > half)
            .cmp(&(a.support_bytes > half))
            .then_with(|| b.bytes.cmp(&a.bytes))
            .then_with(|| a.mounts[0].1.cmp(b.mounts[0].1))
    });
    let mut best: Option<(u64, Vec<Shard<'a>>)> = None;
    for heavy_shards in 1..=reserved.len() {
        let mut shards: Vec<Shard<'a>> = reserved
            .iter()
            .map(|&bytes| Shard {
                bytes,
                ..Shard::default()
            })
            .collect();
        for (index, family) in families.iter().enumerate() {
            let candidates = if family.support_bytes > half {
                heavy_shards
            } else {
                shards.len()
            };
            let (total, target) = (0..candidates)
                .map(|i| {
                    let added: u64 = family
                        .needs
                        .difference(&shards[i].needs)
                        .map(|name| support.modules[name].bytes)
                        .sum();
                    (shards[i].bytes + family.bytes + added, i)
                })
                .min()
                .ok_or("expected at least one shard")?;
            shards[target].bytes = total;
            shards[target].needs.extend(&family.needs);
            shards[target].families.push(index);
        }
        let largest = shards.iter().map(|shard| shard.bytes).max().unwrap_or(0);
        if best.as_ref().is_none_or(|(bytes, _)| largest < *bytes) {
            best = Some((largest, shards));
        }
    }
    let (_, mut shards) = best.ok_or("expected at least one shard")?;
    rebalance(support, &families, &mut shards);
    let mut families: Vec<Option<Family<'a>>> = families.into_iter().map(Some).collect();
    Ok(shards
        .into_iter()
        .map(|shard| {
            shard
                .families
                .into_iter()
                .filter_map(|index| families[index].take())
                .collect()
        })
        .collect())
}

/// Move single families out of the largest shard while that makes it smaller and leaves the
/// receiving shard below its old size. The first pass places large families before it knows
/// which support they will share, so a few late moves drop support one shard no longer needs.
fn rebalance<'a>(support: &Support<'a>, families: &[Family<'a>], shards: &mut [Shard<'a>]) {
    const MAX_MOVES: usize = 64;
    for _ in 0..MAX_MOVES {
        let Some(from) = (0..shards.len()).max_by_key(|&i| shards[i].bytes) else {
            return;
        };
        let mut users: BTreeMap<&str, u32> = BTreeMap::new();
        for &family in &shards[from].families {
            for &name in &families[family].needs {
                *users.entry(name).or_default() += 1;
            }
        }
        let mut best: Option<(u64, u64, u64, usize, usize)> = None;
        for (slot, &index) in shards[from].families.iter().enumerate() {
            let family = &families[index];
            let released: u64 = family
                .needs
                .iter()
                .filter(|name| users[*name] == 1)
                .map(|name| support.modules[name].bytes)
                .sum();
            let left = shards[from].bytes - family.bytes - released;
            for (to, target) in shards.iter().enumerate().filter(|&(to, _)| to != from) {
                let added: u64 = family
                    .needs
                    .difference(&target.needs)
                    .map(|name| support.modules[name].bytes)
                    .sum();
                let grown = target.bytes + family.bytes + added;
                let candidate = (left.max(grown), left, grown, slot, to);
                if best.is_none_or(|current| candidate < current) {
                    best = Some(candidate);
                }
            }
        }
        let Some((largest, left, grown, slot, to)) = best else {
            return;
        };
        if largest >= shards[from].bytes {
            return;
        }
        let index = shards[from].families.remove(slot);
        shards[from].bytes = left;
        shards[from].needs = shards[from]
            .families
            .iter()
            .flat_map(|&family| families[family].needs.iter().copied())
            .collect();
        shards[to].bytes = grown;
        shards[to].needs.extend(&families[index].needs);
        shards[to].families.push(index);
    }
}

struct SupportModule<'a> {
    attribute: &'a str,
    declaration: &'a str,
    bytes: u64,
    references: BTreeSet<&'a str>,
}

/// The generated support mounts and the support modules each of them refers to.
struct Support<'a> {
    modules: BTreeMap<&'a str, SupportModule<'a>>,
}

impl<'a> Support<'a> {
    fn load(mounts: &'a str) -> Result<Self, Box<dyn Error>> {
        let mut paths = BTreeMap::new();
        let mut lines = mounts.lines();
        while let Some(attribute) = lines.next() {
            let (path, _) = path_attribute(attribute).ok_or("expected a support mount path")?;
            let declaration = lines
                .next()
                .ok_or("expected a support module after #[path]")?;
            let name = declaration
                .strip_prefix("mod ")
                .and_then(|name| name.strip_suffix(';'))
                .ok_or("expected a support module declaration")?;
            paths.insert(name, (Path::new(path), attribute, declaration));
        }
        let names: BTreeSet<&'a str> = paths.keys().copied().collect();
        let mut modules = BTreeMap::new();
        for (name, (path, attribute, declaration)) in paths {
            modules.insert(
                name,
                SupportModule {
                    attribute,
                    declaration,
                    bytes: source_bytes(path)?,
                    references: referenced_support(path, &names)?,
                },
            );
        }
        Ok(Self { modules })
    }

    /// The transitive support closure of one test owner.
    fn needs(&self, owner: &Path) -> Result<BTreeSet<&'a str>, Box<dyn Error>> {
        let names = self.modules.keys().copied().collect();
        let mut pending: Vec<&'a str> = referenced_support(owner, &names)?.into_iter().collect();
        let mut needs = BTreeSet::new();
        while let Some(name) = pending.pop() {
            if needs.insert(name) {
                pending.extend(&self.modules[name].references);
            }
        }
        Ok(needs)
    }

    fn bytes(&self, names: &BTreeSet<&str>) -> u64 {
        names.iter().map(|name| self.modules[name].bytes).sum()
    }

    fn mounts(&self, names: &BTreeSet<&str>) -> String {
        self.modules
            .iter()
            .filter(|(name, _)| names.contains(*name))
            .map(|(_, module)| format!("{}\n{}\n", module.attribute, module.declaration))
            .collect()
    }
}

/// Support modules named by one source file or by any of its child modules.
fn referenced_support<'a>(
    path: &Path,
    names: &BTreeSet<&'a str>,
) -> Result<BTreeSet<&'a str>, Box<dyn Error>> {
    let mut scanned = BTreeSet::new();
    let mut references = BTreeSet::new();
    let mut pending = vec![path.to_owned()];
    while let Some(path) = pending.pop() {
        let path = path.canonicalize()?;
        if !scanned.insert(path.clone()) {
            continue;
        }
        let source = fs::read_to_string(&path)?;
        let dir = path.parent().ok_or("test source must have a parent")?;
        child_sources(&path, dir, &source, &mut pending)?;
        references.extend(support_references(&source).filter_map(|name| names.get(name).copied()));
        emit_cargo_directive("rerun-if-changed", path.display());
    }
    Ok(references)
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

fn child_sources(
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
