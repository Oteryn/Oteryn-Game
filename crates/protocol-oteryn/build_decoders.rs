//! Generate the robustness inventory from the Rust module tree so new public
//! decoders run in the property test and both fuzz targets without registration.
use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::path::{Path, PathBuf};

use syn::{
    Attribute, Expr, FnArg, GenericArgument, ImplItem, Item, PathArguments, Signature, Type,
    UseTree, Visibility,
};

#[derive(Default)]
struct Inventory {
    modules: BTreeMap<String, bool>,
    exports: Vec<(String, String, bool)>,
    decoders: Vec<Decoder>,
    constants: BTreeSet<String>,
}

struct Decoder {
    path: String,
    args: Vec<String>,
    predicate: &'static str,
    limit: Option<String>,
}

fn public(visibility: &Visibility) -> bool {
    matches!(visibility, Visibility::Public(_))
}

fn conditional(attrs: &[Attribute]) -> bool {
    attrs.iter().any(|attr| attr.path().is_ident("cfg"))
}

fn plain(ty: &Type) -> Option<String> {
    match ty {
        Type::Path(path) => Some(path.path.segments.last()?.ident.to_string()),
        Type::Reference(reference) => {
            if let Type::Slice(slice) = &*reference.elem {
                return Some(format!("&[{}]", plain(&slice.elem)?));
            }
            Some(format!("&{}", plain(&reference.elem)?))
        }
        Type::ImplTrait(_) => Some("impl Trait".into()),
        _ => None,
    }
}

fn call_arg(ty: &str, index: usize) -> Option<String> {
    let arg = match ty {
        "&[u8]" => "bytes",
        "bool" => return Some(format!("flag({index})")),
        "u32" => "word",
        "u8" => "word as u8",
        "&[u32]" => "capabilities",
        "EntityFields" => "crate::world_spatial_entities::EntityFields::selected(capabilities)",
        "ItemMoveSelection" => {
            "crate::item_view::ItemMoveSelection { equip_drop: flag(0), container_tree: flag(1), world_interaction: flag(2), manual_sort: flag(3) }"
        }
        "ItemLookSelection" => "crate::item_look::ItemLookSelection { extended: flag(0) }",
        "&MapViewBinding" => "&map_binding",
        "impl Trait" => "|_| Some([1; 16])",
        _ => return None,
    };
    Some(arg.into())
}

fn direct_limit(block: &syn::Block, input_name: &str, module: &str) -> Option<String> {
    // Recognize an unconditional payload-length guard at the decoder entry.
    // Expression-derived field/submessage limits are exercised by typed cases.
    let syn::Stmt::Expr(Expr::If(check), _) = block.stmts.first()? else {
        return None;
    };
    let Expr::Binary(comparison) = &*check.cond else {
        return None;
    };
    let Expr::MethodCall(len) = &*comparison.left else {
        return None;
    };
    if !matches!(comparison.op, syn::BinOp::Gt(_)) || len.method != "len" {
        return None;
    }
    if !matches!(&*len.receiver, Expr::Path(path) if path.path.is_ident(input_name)) {
        return None;
    }
    match &*comparison.right {
        Expr::Lit(literal) => match &literal.lit {
            syn::Lit::Int(integer) => Some(integer.base10_digits().into()),
            _ => None,
        },
        Expr::Path(path) if !path.path.segments.is_empty() => {
            let path = path
                .path
                .segments
                .iter()
                .map(|s| s.ident.to_string())
                .collect::<Vec<_>>();
            Some(absolute(module, &path))
        }
        _ => None,
    }
}

fn absolute(module: &str, path: &[String]) -> String {
    let mut base = module;
    let mut path = path;
    while let Some((first, rest)) = path.split_first() {
        match first.as_str() {
            "self" => path = rest,
            "super" => {
                base = base.rsplit_once("::").map_or("crate", |(parent, _)| parent);
                path = rest;
            }
            "crate" => {
                base = "crate";
                path = rest;
            }
            _ => break,
        }
    }
    format!("{base}::{}", path.join("::"))
}

fn exports(
    tree: &UseTree,
    module: &str,
    path: &mut Vec<String>,
    out: &mut Vec<(String, String, bool)>,
) {
    match tree {
        UseTree::Path(part) => {
            path.push(part.ident.to_string());
            exports(&part.tree, module, path, out);
            path.pop();
        }
        UseTree::Group(group) => {
            for item in &group.items {
                exports(item, module, path, out);
            }
        }
        UseTree::Name(item) => {
            path.push(item.ident.to_string());
            out.push((
                absolute(module, path),
                format!("{module}::{}", item.ident),
                false,
            ));
            path.pop();
        }
        UseTree::Rename(item) => {
            path.push(item.ident.to_string());
            out.push((
                absolute(module, path),
                format!("{module}::{}", item.rename),
                false,
            ));
            path.pop();
        }
        UseTree::Glob(_) => out.push((absolute(module, path), module.into(), true)),
    }
}

fn decoder(
    module: &str,
    owner: Option<&str>,
    sig: &Signature,
    block: &syn::Block,
    conversion: bool,
) -> Option<Decoder> {
    if !conversion && !sig.ident.to_string().starts_with("decode") {
        return None;
    }
    let args: Vec<_> = sig
        .inputs
        .iter()
        .map(|arg| match arg {
            FnArg::Typed(arg) => plain(&arg.ty),
            FnArg::Receiver(_) => None,
        })
        .collect::<Option<_>>()?;
    let byte_index = args.iter().position(|arg| arg == "&[u8]")?;
    let input = sig.inputs.iter().nth(byte_index)?;
    let FnArg::Typed(input) = input else {
        return None;
    };
    let syn::Pat::Ident(input) = &*input.pat else {
        return None;
    };
    let name = sig.ident.to_string();
    let path = match owner {
        Some(owner) => format!("{module}::{owner}::{name}"),
        None => format!("{module}::{name}"),
    };
    let predicate = match &sig.output {
        syn::ReturnType::Type(_, ty) if plain(ty).as_deref() == Some("Option") => "is_some",
        _ => "is_ok",
    };
    Some(Decoder {
        path,
        args,
        predicate,
        limit: direct_limit(block, &input.ident.to_string(), module),
    })
}

impl Inventory {
    fn file(&mut self, module: &str, file: &Path, children: &Path) -> Result<(), String> {
        let source = super::read(file)?;
        let ast =
            syn::parse_file(&source).map_err(|error| format!("{}: {error}", file.display()))?;
        self.items(
            module,
            &ast.items,
            file.parent().unwrap_or(children),
            children,
        )
    }

    fn items(
        &mut self,
        module: &str,
        items: &[Item],
        relative_to: &Path,
        children: &Path,
    ) -> Result<(), String> {
        for item in items {
            match item {
                Item::Mod(item) if !conditional(&item.attrs) => {
                    let name = item.ident.to_string();
                    let path = format!("{module}::{name}");
                    self.modules.insert(path.clone(), public(&item.vis));
                    let subdir = children.join(&name);
                    if let Some((_, items)) = &item.content {
                        self.items(&path, items, &subdir, &subdir)?;
                    } else if let Some(file) = item.attrs.iter().find_map(|attr| {
                        if let syn::Meta::NameValue(meta) = &attr.meta
                            && meta.path.is_ident("path")
                            && let Expr::Lit(value) = &meta.value
                            && let syn::Lit::Str(value) = &value.lit
                        {
                            Some(relative_to.join(value.value()))
                        } else {
                            None
                        }
                    }) {
                        self.file(&path, &file, file.parent().unwrap_or(&subdir))?;
                    } else {
                        let file = children.join(format!("{name}.rs"));
                        let file = if file.exists() {
                            file
                        } else {
                            subdir.join("mod.rs")
                        };
                        self.file(&path, &file, &subdir)?;
                    }
                }
                Item::Use(item) if public(&item.vis) && !conditional(&item.attrs) => {
                    exports(&item.tree, module, &mut Vec::new(), &mut self.exports);
                }
                Item::Const(item) if public(&item.vis) => {
                    self.constants.insert(format!("{module}::{}", item.ident));
                }
                Item::Fn(item) if public(&item.vis) && !conditional(&item.attrs) => {
                    self.decoders
                        .extend(decoder(module, None, &item.sig, &item.block, false));
                }
                Item::Impl(item) if !conditional(&item.attrs) => {
                    let Some(owner) = plain(&item.self_ty) else {
                        continue;
                    };
                    let conversion = item.trait_.as_ref().is_some_and(|(path, _)| {
                        path.segments.last().is_some_and(|segment| {
                            segment.ident == "TryFrom" && matches!(&segment.arguments,
                                PathArguments::AngleBracketed(args) if args.args.iter().any(|arg|
                                    matches!(arg, GenericArgument::Type(ty) if plain(ty).as_deref() == Some("&[u8]"))))
                        })
                    });
                    for entry in &item.items {
                        if let ImplItem::Fn(method) = entry
                            && (public(&method.vis)
                                || (conversion && method.sig.ident == "try_from"))
                            && !conditional(&method.attrs)
                        {
                            self.decoders.extend(decoder(
                                module,
                                Some(&owner),
                                &method.sig,
                                &method.block,
                                conversion,
                            ));
                        }
                    }
                }
                _ => {}
            }
        }
        Ok(())
    }

    fn public_path(&self, path: &str) -> Option<String> {
        let mut visited = BTreeSet::new();
        let mut pending = vec![path.to_owned()];
        while let Some(path) = pending.pop() {
            if !visited.insert(path.clone()) {
                continue;
            }
            let mut prefix = path.as_str();
            let mut visible = true;
            while let Some((parent, _)) = prefix.rsplit_once("::") {
                if self.modules.get(parent) == Some(&false) {
                    visible = false;
                    break;
                }
                prefix = parent;
            }
            if visible {
                return Some(path);
            }
            for (from, to, glob) in &self.exports {
                let suffix = path.strip_prefix(from);
                if let Some(suffix) = suffix
                    && ((suffix.is_empty() && !glob) || suffix.starts_with("::"))
                {
                    pending.push(format!("{to}{suffix}"));
                }
            }
        }
        None
    }
}

pub(super) fn generate(src: &Path, out: PathBuf) -> Result<(), String> {
    super::watch(Path::new("build_decoders.rs"));
    let mut inventory = Inventory::default();
    inventory.file("crate", &src.join("lib.rs"), src)?;
    let mut output = String::new();
    for decoder in &inventory.decoders {
        let Some(path) = inventory.public_path(&decoder.path) else {
            continue;
        };
        let args = decoder
            .args
            .iter()
            .enumerate()
            .map(|(i, ty)| {
                call_arg(ty, i)
                    .ok_or_else(|| format!("no robustness strategy for {path} parameter {ty}"))
            })
            .collect::<Result<Vec<_>, _>>()?;
        let limit = decoder
            .limit
            .as_ref()
            .filter(|limit| !limit.starts_with("crate::") || inventory.constants.contains(*limit));
        let limit = limit
            .and_then(|limit| inventory.public_path(&format!("{limit}::guard")))
            .map(|path| path.trim_end_matches("::guard").to_owned());
        let args = args.join(", ");
        let predicate = decoder.predicate;
        let limit = limit.map_or("None".into(), |limit| format!("Some({limit})"));
        // Each callback receives the decoder as a closure to measure only its
        // allocations, separately from harness setup and the other decoders.
        writeln!(
            output,
            "visit({path:?}, {limit}, &mut |bytes| {path}({args}).{predicate}());"
        )
        .map_err(|error| error.to_string())?;
    }
    std::fs::write(out, format!("{{\n{output}}}\n")).map_err(|error| error.to_string())
}
