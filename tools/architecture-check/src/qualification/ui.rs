use super::{Exception, Site};
use crate::sources::collect_rust_sources;
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use syn::visit::{self, Visit};
use syn::{Expr, FnArg, Local, Pat, Signature, Type};

const UI: &[&str] = &[
    "apps/client/src/bevy_shell/game_ui",
    "crates/client-kit/src/bevy_shell/game_ui",
    "crates/client-character/src/bevy_shell/game_ui",
    "crates/client-cyclopedia/src/bevy_shell/game_ui",
    "crates/client-hud/src/bevy_shell/game_ui",
    "crates/client-items/src/bevy_shell/game_ui",
    "crates/client-options/src/bevy_shell/game_ui",
    "crates/client-trade/src/bevy_shell/game_ui",
];

#[derive(Clone, Copy, PartialEq, Eq)]
enum Receiver {
    Commands,
    EntityCommands,
}

fn receiver_type(ty: &Type) -> Option<Receiver> {
    match ty {
        Type::Reference(reference) => receiver_type(&reference.elem),
        Type::Path(path) => match path.path.segments.last()?.ident.to_string().as_str() {
            "Commands" => Some(Receiver::Commands),
            "EntityCommands" => Some(Receiver::EntityCommands),
            _ => None,
        },
        _ => None,
    }
}

#[derive(Default)]
struct InsertScan {
    bindings: BTreeMap<String, Receiver>,
    lines: BTreeSet<usize>,
    fields: BTreeMap<String, Receiver>,
}

impl InsertScan {
    fn bind(&mut self, pattern: &Pat, receiver: Option<Receiver>) {
        match pattern {
            Pat::Ident(binding) => {
                let name = binding.ident.to_string();
                self.bindings.remove(&name);
                if let Some(receiver) = receiver {
                    self.bindings.insert(name, receiver);
                }
            }
            Pat::Type(typed) => self.bind(&typed.pat, receiver_type(&typed.ty).or(receiver)),
            Pat::TupleStruct(tuple) => {
                for field in &tuple.elems {
                    self.bind(field, receiver);
                }
            }
            _ => {}
        }
    }

    fn signature(&mut self, sig: &Signature) {
        for argument in &sig.inputs {
            if let FnArg::Typed(argument) = argument {
                self.bind(&argument.pat, receiver_type(&argument.ty));
            }
        }
    }

    fn receiver(&self, expr: &Expr) -> Option<Receiver> {
        match expr {
            Expr::Path(path) => self
                .bindings
                .get(&path.path.get_ident()?.to_string())
                .copied(),
            Expr::Field(field) if matches!(&*field.base, Expr::Path(path) if path.path.is_ident("self")) => {
                match &field.member {
                    syn::Member::Named(name) => self.fields.get(&name.to_string()).copied(),
                    _ => None,
                }
            }
            Expr::Paren(expr) => self.receiver(&expr.expr),
            Expr::Group(expr) => self.receiver(&expr.expr),
            Expr::Reference(expr) => self.receiver(&expr.expr),
            Expr::Try(expr) => self.receiver(&expr.expr),
            Expr::MethodCall(call) => {
                let method = call.method.to_string();
                match (self.receiver(&call.receiver), method.as_str()) {
                    (
                        Some(Receiver::Commands),
                        "entity" | "get_entity" | "spawn" | "spawn_empty" | "get_spawned_entity",
                    ) => Some(Receiver::EntityCommands),
                    (Some(Receiver::Commands), "reborrow")
                    | (Some(Receiver::EntityCommands), "commands") => Some(Receiver::Commands),
                    (Some(Receiver::EntityCommands), "id" | "entry") => None,
                    (Some(Receiver::EntityCommands), _) => Some(Receiver::EntityCommands),
                    _ => None,
                }
            }
            _ => None,
        }
    }
}

impl<'ast> Visit<'ast> for InsertScan {
    fn visit_item_fn(&mut self, function: &'ast syn::ItemFn) {
        let outer = std::mem::take(&mut self.bindings);
        self.signature(&function.sig);
        self.visit_block(&function.block);
        self.bindings = outer;
    }

    fn visit_impl_item_fn(&mut self, function: &'ast syn::ImplItemFn) {
        let outer = std::mem::take(&mut self.bindings);
        self.signature(&function.sig);
        self.visit_block(&function.block);
        self.bindings = outer;
    }

    fn visit_block(&mut self, block: &'ast syn::Block) {
        let outer = self.bindings.clone();
        visit::visit_block(self, block);
        self.bindings = outer;
    }

    fn visit_local(&mut self, local: &'ast Local) {
        visit::visit_local(self, local);
        let receiver = local
            .init
            .as_ref()
            .and_then(|init| self.receiver(&init.expr));
        self.bind(&local.pat, receiver);
    }

    fn visit_expr_let(&mut self, expr: &'ast syn::ExprLet) {
        visit::visit_expr_let(self, expr);
        self.bind(&expr.pat, self.receiver(&expr.expr));
    }

    fn visit_expr_method_call(&mut self, call: &'ast syn::ExprMethodCall) {
        if call.method == "insert"
            && self.receiver(&call.receiver) == Some(Receiver::EntityCommands)
        {
            self.lines.insert(call.method.span().start().line);
        }
        visit::visit_expr_method_call(self, call);
    }

    fn visit_expr_call(&mut self, call: &'ast syn::ExprCall) {
        if let Expr::Path(path) = call.func.as_ref() {
            let mut segments = path.path.segments.iter().rev();
            if let (Some(method), Some(owner)) = (segments.next(), segments.next())
                && method.ident == "insert"
                && owner.ident == "EntityCommands"
            {
                self.lines.insert(method.ident.span().start().line);
            }
        }
        visit::visit_expr_call(self, call);
    }
}

fn insert_sites(root: &Path) -> Result<BTreeSet<Site>, String> {
    let mut sources = Vec::new();
    for tree in UI {
        let tree = root.join(tree);
        if tree.is_dir() {
            collect_rust_sources(root, &tree, &mut sources)?;
        }
    }
    let mut sites = BTreeSet::new();
    for (path, source) in sources {
        let file = syn::parse_file(&source).map_err(|error| format!("{path}: {error}"))?;
        let mut scan = InsertScan::default();
        for item in &file.items {
            if let syn::Item::Struct(item) = item {
                for field in &item.fields {
                    if let (Some(name), Some(receiver)) = (&field.ident, receiver_type(&field.ty)) {
                        scan.fields.insert(name.to_string(), receiver);
                    }
                }
            }
        }
        scan.visit_file(&file);
        sites.extend(scan.lines.into_iter().map(|line| Site {
            path: path.clone(),
            line,
            subject: "EntityCommands::insert".into(),
        }));
    }
    Ok(sites)
}

fn allowlist(root: &Path) -> Result<Vec<Exception>, String> {
    super::allowlist(root, "ui")
}

pub(super) fn validate(root: &Path) -> Result<(), String> {
    let sites = insert_sites(root)?;
    let allowed = allowlist(root)?;
    super::require_no_new(&sites, &allowed)?;
    super::require_live(&sites, &allowed)
}

#[cfg(test)]
mod tests {
    #[test]
    fn game_ui_uses_try_insert_for_entity_commands() -> Result<(), String> {
        let root = super::super::workspace_root()?;
        let sites = super::insert_sites(&root)?;
        super::super::require_no_new(&sites, &super::allowlist(&root)?)
    }

    #[test]
    fn game_ui_insert_allowlist_entries_still_occur() -> Result<(), String> {
        let root = super::super::workspace_root()?;
        let sites = super::insert_sites(&root)?;
        super::super::require_live(&sites, &super::allowlist(&root)?)
    }
}
