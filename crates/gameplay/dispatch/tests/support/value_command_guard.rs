//! Inventory wire commands from both dispatch paths and enforce durable test coverage.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use oteryn_protocol_oteryn::{
    house_transfer::COMMAND_TYPE_HOUSE_TRANSFER,
    world_spatial::COMMAND_TYPE_WORLD_ACTOR_STEP_INTENT,
};
use syn::visit::Visit;

const REGISTRY: &str = include_str!("../value_commands.tsv");
const MOUNTS: &str = include_str!(concat!(env!("OUT_DIR"), "/postgres_tests_mounts.rs"));
const PG_TESTS: &str = "gameplay_transport::monk_save::postgres_tests::";

pub(in crate::gameplay_transport) fn value_command_guard() -> Result<(), Box<dyn std::error::Error>>
{
    // Nextest archives can run in a remapped checkout on a different machine.
    let root = [
        Path::new(env!("CARGO_MANIFEST_DIR")),
        Path::new("."),
        Path::new("crates/gameplay/dispatch"),
    ]
    .into_iter()
    .find(|root| root.join("mechanics").is_dir())
    .ok_or("dispatch mechanic manifests missing from the test checkout")?;
    let mut registered = BTreeMap::new();
    for line in REGISTRY.lines().filter(|line| !line.starts_with('#')) {
        let mut row = line.split('\t');
        let mechanic = row.next().ok_or("registry mechanic")?;
        let id: u32 = row.next().ok_or("registry command ID")?.parse()?;
        let case = row.next().ok_or("registry case")?;
        assert!(row.next().is_none(), "extra registry field: {line}");
        assert!(
            case == "pending"
                || case
                    .rsplit("::")
                    .next()
                    .is_some_and(|name| name.starts_with("antidup_")),
            "invalid case: {line}"
        );
        assert!(
            registered.insert((mechanic, id), case).is_none(),
            "duplicate row: {line}"
        );
    }

    let mut production = BTreeSet::new();
    for entry in std::fs::read_dir(root.join("mechanics"))? {
        let path = entry?.path();
        if path
            .extension()
            .is_some_and(|extension| extension == "mechanic")
        {
            let source = std::fs::read_to_string(&path)?;
            let mechanic = source
                .lines()
                .find_map(|line| line.strip_prefix("name="))
                .ok_or("mechanic name")?;
            let Some(commands) = source
                .lines()
                .take_while(|line| *line != "[route]")
                .find_map(|line| line.strip_prefix("commands="))
            else {
                // Offer-only fragments have no commands or route to inventory.
                if source.lines().any(|line| line.starts_with("offer="))
                    && !source.lines().any(|line| line == "[route]")
                {
                    continue;
                }
                return Err(format!("{}: mechanic commands", path.display()).into());
            };
            for id in commands.split(',') {
                assert!(production.insert((mechanic.to_owned(), id.parse::<u32>()?)));
            }
        }
    }

    // These routes bypass the generated mechanic table.
    let mut paths = CommandPaths::default();
    paths.visit_file(&syn::parse_file(include_str!(
        "../../src/gameplay_transport/connection/serve/command.rs"
    ))?);
    assert_eq!(
        paths.selectors,
        BTreeSet::from([
            "11".into(),
            "23".into(),
            // Busy-guard refusal payload only; no value write.
            "COMMAND_TYPE_BOSS_LEVER".into(),
            "COMMAND_TYPE_CHAT_INTENT".into(),
            "COMMAND_TYPE_FORGE_WORLD_OPEN".into(),
            "COMMAND_TYPE_HOTKEY_EQUIP".into(),
            "COMMAND_TYPE_HOUSE_TRANSFER".into(),
            "COMMAND_TYPE_IMBUEMENT".into(),
            "COMMAND_TYPE_ITEM_MOVE_INTENT".into(),
            // Runs the input guards under the logout fence; the logout route owns any write.
            "COMMAND_TYPE_LOGOUT_INTENT".into(),
            "COMMAND_TYPE_MAIL".into(),
            "COMMAND_TYPE_OFFLINE_TRAINING_CHOOSE".into(),
            "COMMAND_TYPE_USE_INTENT".into(),
            "COMMAND_TYPE_WORLD_ACTOR_STEP_INTENT".into(),
        ]),
        "review handwritten command selectors for value paths",
    );
    assert_eq!(
        paths.write_hooks,
        BTreeSet::from(["training_activity".into()]),
        "review shared pre-dispatch write hooks",
    );
    production.extend(paths.direct_routes);

    let inventory: BTreeSet<_> = registered
        .keys()
        .map(|&(name, id)| (name.to_owned(), id))
        .collect();
    let missing: Vec<_> = production.difference(&inventory).collect();
    let stale: Vec<_> = inventory.difference(&production).collect();
    assert!(
        missing.is_empty() && stale.is_empty(),
        "unclassified: {missing:?}, stale: {stale:?}"
    );

    let mounted: BTreeSet<_> = MOUNTS
        .lines()
        .filter_map(|line| line.strip_prefix("mod ")?.strip_suffix(';'))
        .collect();
    let runnable = compiled_pg_cases()?;
    let mut covered = BTreeSet::new();
    let sharded = option_env!("OTERYN_DISPATCH_PG_SHARD").is_some();
    for ((mechanic, id), case) in registered {
        if case == "pending" {
            eprintln!("ANTIDUP_PENDING mechanic={mechanic} command={id}");
            continue;
        }

        let (owner, _) = case.split_once("::").ok_or("case must name its mount")?;
        assert!(
            owner
                .bytes()
                .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'_'),
            "invalid PostgreSQL test mount: {owner}",
        );
        let (binding, _) = case.rsplit_once("::").ok_or("case must name its command")?;
        assert_eq!(
            binding.rsplit("::").next(),
            Some(format!("{mechanic}_{id}").as_str()),
            "wrong command binding for {case}"
        );
        if sharded && !mounted.contains(owner) {
            assert!(
                root.join("src/gameplay_transport/postgres_tests")
                    .join(format!("{owner}.rs"))
                    .is_file(),
                "unknown PostgreSQL test mount: {owner}",
            );
            continue; // The shard owning this module checks its compiled tests.
        }
        assert!(
            covered.insert(case),
            "duplicate coverage reference to {case}"
        );
        assert!(
            mounted.contains(owner) && runnable.contains(case),
            "missing runnable case {case} for {mechanic} {id}"
        );
    }
    for case in &runnable {
        if case
            .rsplit("::")
            .next()
            .is_some_and(|name| name.starts_with("antidup_"))
        {
            assert!(
                covered.contains(case.as_str()),
                "unregistered compiled case {case}"
            );
        }
    }
    for line in REGISTRY
        .lines()
        .skip_while(|line| *line != "# Pending suboperations on exercised wire IDs")
        .skip(1)
    {
        eprintln!("ANTIDUP_PENDING {}", line.trim_start_matches("# "));
    }
    Ok(())
}

/// Query this libtest executable with --list, so Rust decides which test
/// attributes, cfgs and nested modules are active. Listing runs no tests.
fn compiled_pg_cases() -> Result<BTreeSet<String>, Box<dyn std::error::Error>> {
    let list = |ignored| -> Result<BTreeSet<String>, Box<dyn std::error::Error>> {
        let mut command = std::process::Command::new(std::env::current_exe()?);
        command.args(["--list", "--format", "terse"]);
        if ignored {
            command.arg("--ignored");
        }
        let output = command.output()?;
        assert!(
            output.status.success(),
            "libtest listing failed: {:?}",
            output.status
        );
        Ok(String::from_utf8(output.stdout)?
            .lines()
            .filter_map(|line| line.strip_prefix(PG_TESTS)?.strip_suffix(": test"))
            .map(str::to_owned)
            .collect())
    };
    let mut runnable = list(false)?;
    for ignored in list(true)? {
        runnable.remove(&ignored);
    }
    Ok(runnable)
}

/// Flag drift in ingress selectors and the shared paths that can write before
/// a mechanic's own decoder runs. Review new selectors even on existing IDs.
#[derive(Default)]
struct CommandPaths {
    selectors: BTreeSet<String>,
    direct_routes: BTreeSet<(String, u32)>,
    write_hooks: BTreeSet<String>,
}

impl<'ast> Visit<'ast> for CommandPaths {
    fn visit_expr_call(&mut self, expr: &'ast syn::ExprCall) {
        if let syn::Expr::Path(function) = expr.func.as_ref() {
            let mut segments = function
                .path
                .segments
                .iter()
                .rev()
                .map(|segment| &segment.ident);
            match (segments.next(), segments.next()) {
                (Some(call), Some(module)) if call == "step" && module == "route" => {
                    self.direct_routes
                        .insert(("world_step".into(), COMMAND_TYPE_WORLD_ACTOR_STEP_INTENT));
                }
                (Some(call), Some(module)) if call == "execute" && module == "house_transfer" => {
                    self.direct_routes
                        .insert(("house_transfer".into(), COMMAND_TYPE_HOUSE_TRANSFER));
                }
                _ => {}
            }
        }
        syn::visit::visit_expr_call(self, expr);
    }

    fn visit_expr_binary(&mut self, expr: &'ast syn::ExprBinary) {
        if matches!(expr.op, syn::BinOp::Eq(_) | syn::BinOp::Ne(_))
            && let syn::Expr::Field(field) = expr.left.as_ref()
            && matches!(&field.member, syn::Member::Named(name) if name == "command_type")
        {
            match expr.right.as_ref() {
                syn::Expr::Path(path) => {
                    if let Some(segment) = path.path.segments.last() {
                        self.selectors.insert(segment.ident.to_string());
                    }
                }
                syn::Expr::Lit(syn::ExprLit {
                    lit: syn::Lit::Int(id),
                    ..
                }) => {
                    self.selectors.insert(id.base10_digits().into());
                }
                _ => {
                    self.selectors.insert("<unrecognized selector>".into());
                }
            }
        }
        syn::visit::visit_expr_binary(self, expr);
    }

    fn visit_expr_method_call(&mut self, expr: &'ast syn::ExprMethodCall) {
        let method = expr.method.to_string();
        if matches!(method.as_str(), "resume_npc_bank" | "training_activity") {
            self.write_hooks.insert(method);
        }
        syn::visit::visit_expr_method_call(self, expr);
    }
}
