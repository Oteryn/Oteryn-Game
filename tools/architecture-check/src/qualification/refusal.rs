use super::sql::{runtime, source_paths, test_only};
use super::{Exception, Site};
use crate::dispatch_packages::transport_roots;
use crate::sources::collect_rust_sources;
use std::collections::BTreeSet;
use std::path::Path;
use syn::visit::{self, Visit};
use syn::{Expr, FnArg, GenericArgument, PathArguments, ReturnType, Signature, Type};

fn type_name(ty: &Type) -> Option<String> {
    match ty {
        Type::Reference(reference) => type_name(&reference.elem),
        Type::Path(path) => Some(path.path.segments.last()?.ident.to_string()),
        _ => None,
    }
}

fn response_name(ty: &Type) -> Option<String> {
    let Type::Path(path) = ty else { return None };
    let last = path.path.segments.last()?;
    let name = last.ident.to_string();
    if matches!(name.as_str(), "Result" | "Option" | "ReceiptOutcome") {
        let PathArguments::AngleBracketed(args) = &last.arguments else {
            return None;
        };
        let GenericArgument::Type(nested) = args.args.first()? else {
            return None;
        };
        return response_name(nested);
    }
    Some(name)
}

fn refusal_contract(sig: &Signature, outcomes: &BTreeSet<String>) -> bool {
    let ReturnType::Type(_, output) = &sig.output else {
        return false;
    };
    let accepts_refusal = response_name(output).is_some_and(|name| outcomes.contains(&name));
    accepts_refusal
        && sig.inputs.iter().any(|arg| {
            let FnArg::Typed(arg) = arg else { return false };
            type_name(&arg.ty).is_some_and(|name| {
                ["Command", "Intent", "Request"]
                    .iter()
                    .any(|suffix| name.ends_with(suffix))
            })
        })
}

fn business_refusal(variant: &str) -> bool {
    variant.starts_with("NotEnough")
        || variant.starts_with("Insufficient")
        || variant.starts_with("TooMany")
        || variant.ends_with("Full")
        || variant.ends_with("Capacity")
        || matches!(
            variant,
            "WrongState" | "NoRoom" | "DoesNotFit" | "CapacityExceeded" | "LimitReached"
        )
}

// Some command adapters use unit for an infrastructure failure. Business-state
// predicates must still lead to a dispatch outcome at that boundary.
fn business_state_guard(condition: &Expr) -> bool {
    #[derive(Default)]
    struct Guard(bool);
    impl<'ast> Visit<'ast> for Guard {
        fn visit_ident(&mut self, ident: &'ast syn::Ident) {
            self.0 |= ident.to_string().split('_').any(|word| {
                matches!(
                    word,
                    "dead" | "exhausted" | "unspendable" | "capacity" | "full"
                )
            });
        }
    }
    let mut guard = Guard::default();
    guard.visit_expr(condition);
    guard.0
}

struct Scan<'a> {
    path: &'a str,
    findings: &'a mut BTreeSet<Site>,
    in_handler: bool,
    guarded_refusal: bool,
    outcomes: &'a BTreeSet<String>,
}

impl Scan<'_> {
    fn record_variant(&mut self, expr: &Expr, line: usize) {
        match expr {
            Expr::Call(call) => self.record_variant(&call.func, line),
            Expr::Closure(closure) => self.record_variant(&closure.body, line),
            Expr::Paren(paren) => self.record_variant(&paren.expr, line),
            Expr::Block(block) => {
                if let Some(syn::Stmt::Expr(tail, None)) = block.block.stmts.last() {
                    self.record_variant(tail, line);
                }
            }
            Expr::Path(path) => {
                if let Some(segment) = path.path.segments.last() {
                    let variant = segment.ident.to_string();
                    if business_refusal(&variant) {
                        self.findings.insert(Site {
                            path: self.path.into(),
                            line,
                            subject: variant,
                        });
                    }
                }
            }
            _ => {}
        }
    }

    fn returned(&mut self, expr: &Expr) {
        match expr {
            Expr::Call(call) => {
                if let Expr::Path(path) = &*call.func
                    && let Some(last) = path.path.segments.last()
                    && let Some(argument) = call.args.first()
                {
                    if last.ident == "Err" {
                        let line = last.ident.span().start().line;
                        if self.guarded_refusal
                            && matches!(argument, Expr::Tuple(tuple) if tuple.elems.is_empty())
                        {
                            self.findings.insert(Site {
                                path: self.path.into(),
                                line,
                                subject: "UnitRefusal".into(),
                            });
                        }
                        self.record_variant(argument, line);
                    } else if last.ident == "Some" || last.ident == "Ok" {
                        self.returned(argument);
                    }
                }
            }
            Expr::If(branch) => {
                let outer = self.guarded_refusal;
                self.guarded_refusal |= business_state_guard(&branch.cond);
                if let Some(syn::Stmt::Expr(tail, None)) = branch.then_branch.stmts.last() {
                    self.returned(tail);
                }
                self.guarded_refusal = outer;
                if let Some((_, other)) = &branch.else_branch {
                    self.returned(other);
                }
            }
            Expr::Match(branch) => {
                for arm in &branch.arms {
                    self.returned(&arm.body);
                }
            }
            Expr::Block(block) => {
                if let Some(syn::Stmt::Expr(tail, None)) = block.block.stmts.last() {
                    self.returned(tail);
                }
            }
            Expr::Paren(paren) => self.returned(&paren.expr),
            Expr::Group(group) => self.returned(&group.expr),
            Expr::MethodCall(call) => {
                if matches!(
                    call.method.to_string().as_str(),
                    "ok_or" | "ok_or_else" | "map_err"
                ) && let Some(argument) = call.args.first()
                {
                    self.record_variant(argument, call.method.span().start().line);
                }
            }
            _ => {}
        }
    }

    fn handler(&mut self, sig: &Signature, block: &syn::Block, attrs: &[syn::Attribute]) {
        if !test_only(attrs) {
            let outer = self.in_handler;
            let outer_guard = std::mem::take(&mut self.guarded_refusal);
            self.in_handler = refusal_contract(sig, self.outcomes);
            if self.in_handler
                && let Some(syn::Stmt::Expr(tail, None)) = block.stmts.last()
            {
                self.returned(tail);
            }
            self.visit_block(block);
            self.in_handler = outer;
            self.guarded_refusal = outer_guard;
        }
    }
}

impl<'ast> Visit<'ast> for Scan<'_> {
    fn visit_item_fn(&mut self, function: &'ast syn::ItemFn) {
        self.handler(&function.sig, &function.block, &function.attrs);
    }

    fn visit_impl_item_fn(&mut self, function: &'ast syn::ImplItemFn) {
        self.handler(&function.sig, &function.block, &function.attrs);
    }

    fn visit_item_mod(&mut self, module: &'ast syn::ItemMod) {
        if !test_only(&module.attrs) {
            visit::visit_item_mod(self, module);
        }
    }

    fn visit_expr_if(&mut self, branch: &'ast syn::ExprIf) {
        self.visit_expr(&branch.cond);
        let outer = self.guarded_refusal;
        self.guarded_refusal |= business_state_guard(&branch.cond);
        self.visit_block(&branch.then_branch);
        self.guarded_refusal = outer;
        if let Some((_, other)) = &branch.else_branch {
            self.visit_expr(other);
        }
    }

    fn visit_expr_return(&mut self, result: &'ast syn::ExprReturn) {
        if self.in_handler
            && let Some(expr) = &result.expr
        {
            self.returned(expr);
        }
        visit::visit_expr_return(self, result);
    }

    fn visit_expr_try(&mut self, result: &'ast syn::ExprTry) {
        if self.in_handler {
            self.returned(&result.expr);
        }
        visit::visit_expr_try(self, result);
    }

    fn visit_expr_closure(&mut self, _: &'ast syn::ExprClosure) {
        // A closure's return reaches its caller before it reaches the dispatch contract.
        // A propagated map_err/ok_or_else is inspected by returned().
    }
}

#[derive(Default)]
struct Outcomes {
    directly_rejects: BTreeSet<String>,
    disposition_of: Vec<(String, String)>,
}

impl<'ast> Visit<'ast> for Outcomes {
    fn visit_item_enum(&mut self, item: &'ast syn::ItemEnum) {
        if !test_only(&item.attrs)
            && item
                .variants
                .iter()
                .any(|variant| variant.ident == "Rejected" || variant.ident == "Refused")
        {
            self.directly_rejects.insert(item.ident.to_string());
        }
    }

    fn visit_item_struct(&mut self, item: &'ast syn::ItemStruct) {
        if !test_only(&item.attrs) {
            for field in &item.fields {
                if field
                    .ident
                    .as_ref()
                    .is_some_and(|field| field == "disposition")
                    && let Some(disposition) = type_name(&field.ty)
                {
                    self.disposition_of
                        .push((item.ident.to_string(), disposition));
                }
            }
        }
    }

    fn visit_item_impl(&mut self, item: &'ast syn::ItemImpl) {
        if !test_only(&item.attrs)
            && let Some(name) = type_name(&item.self_ty)
            && item.items.iter().any(
                |item| matches!(item, syn::ImplItem::Fn(method) if method.sig.ident == "rejected"),
            )
        {
            self.directly_rejects.insert(name);
        }
    }

    fn visit_item_mod(&mut self, item: &'ast syn::ItemMod) {
        if !test_only(&item.attrs) {
            visit::visit_item_mod(self, item);
        }
    }
}

fn rejection_outcomes(root: &Path) -> Result<BTreeSet<String>, String> {
    let mut outcomes = Outcomes::default();
    for path in source_paths(root)?.into_iter().filter(|path| {
        path.ends_with(".rs")
            && runtime(path)
            && (path.starts_with("crates/gameplay/") || path.starts_with("crates/protocol-oteryn/"))
    }) {
        let source = std::fs::read_to_string(root.join(&path))
            .map_err(|error| format!("{path}: {error}"))?;
        if ["Rejected", "Refused", "fn rejected", "disposition:"]
            .iter()
            .any(|word| source.contains(word))
        {
            let parsed = syn::parse_file(&source).map_err(|error| format!("{path}: {error}"))?;
            outcomes.visit_file(&parsed);
        }
    }
    let mut rejects = outcomes.directly_rejects;
    for (name, disposition) in outcomes.disposition_of {
        if rejects.contains(&disposition) {
            rejects.insert(name);
        }
    }
    Ok(rejects)
}

fn refusal_sites(root: &Path) -> Result<BTreeSet<Site>, String> {
    let mut sources = Vec::new();
    let gameplay = root.join("crates/gameplay");
    for transport in transport_roots(&gameplay).map_err(|error| error.to_string())? {
        collect_rust_sources(root, &transport, &mut sources)?;
    }
    let mut findings = BTreeSet::new();
    let outcomes = rejection_outcomes(root)?;
    for (path, source) in sources {
        if !runtime(&path) {
            continue;
        }
        let file = syn::parse_file(&source).map_err(|error| format!("{path}: {error}"))?;
        Scan {
            path: &path,
            findings: &mut findings,
            in_handler: false,
            guarded_refusal: false,
            outcomes: &outcomes,
        }
        .visit_file(&file);
    }
    Ok(findings)
}

fn allowlist(root: &Path) -> Result<Vec<Exception>, String> {
    super::allowlist(root, "refusal")
}

pub(super) fn validate(root: &Path) -> Result<(), String> {
    let sites = refusal_sites(root)?;
    let allowed = allowlist(root)?;
    super::require_no_new(&sites, &allowed)?;
    super::require_live(&sites, &allowed)
}

#[cfg(test)]
mod tests {
    #[test]
    fn gameplay_command_refusals_are_outcomes() -> Result<(), String> {
        let root = super::super::workspace_root()?;
        super::super::require_no_new(&super::refusal_sites(&root)?, &super::allowlist(&root)?)
    }

    #[test]
    fn command_refusal_allowlist_entries_still_occur() -> Result<(), String> {
        let root = super::super::workspace_root()?;
        super::super::require_live(&super::refusal_sites(&root)?, &super::allowlist(&root)?)
    }
}
