use super::{names_only, read, safe_path};
use serde_json::Value;
use std::path::Path;
use syn::{ImplItem, Item, Type};

/// The packages of the native client. A window module and its tests may be in two of them.
const NATIVE: &[&str] = &[
    "crates/client-play/src",
    "crates/client-kit/src",
    "crates/client-character/src",
    "crates/client-cyclopedia/src",
    "crates/client-hud/src",
    "crates/client-items/src",
    "crates/client-options/src",
    "crates/client-trade/src",
    "apps/client/src",
];

pub(super) fn validate(root: &Path, entry: &Value) -> Result<(), String> {
    symbol(
        root,
        entry["entry"].as_str().ok_or("native handler entry")?,
        false,
    )?;
    symbol(
        root,
        entry["test"].as_str().ok_or("native handler test")?,
        true,
    )?;
    Ok(())
}

pub(super) fn validate_shared_transport(root: &Path, entry: &Value) -> Result<(), String> {
    match entry["direction"].as_str() {
        Some("server_to_client") => {
            if entry["push_messages"].as_array().is_none_or(Vec::is_empty) {
                return Err("native push handler needs pushed messages".into());
            }
            symbol(
                root,
                entry["reducer"].as_str().ok_or("native push reducer")?,
                false,
            )
        }
        Some("client_to_server") => validate_shared_commands(root, entry),
        _ => Err("invalid native handler direction".into()),
    }
}

fn validate_shared_commands(root: &Path, entry: &Value) -> Result<(), String> {
    let commands = entry["shared_commands"]
        .as_array()
        .filter(|commands| !commands.is_empty())
        .ok_or("native extension needs shared commands")?;
    let mut previous = 0;
    let registry = root.join("docs/contracts/protocol-oteryn/v1/registry/command_types");
    let descriptors = super::super::listing(&registry)?
        .into_iter()
        .filter(|path| {
            path.extension()
                .is_some_and(|extension| extension == "json")
        })
        .map(|path| read(&path))
        .collect::<Result<Vec<_>, _>>()?;
    for command in commands {
        let id = command
            .as_u64()
            .filter(|id| *id > previous)
            .ok_or("shared commands must be sorted and unique")?;
        if !descriptors.iter().any(|descriptor| {
            descriptor["id"] == *command && descriptor["capability"] != entry["capability"]
        }) {
            return Err(format!("invalid shared native command {id}"));
        }
        previous = id;
    }
    Ok(())
}

fn symbol(root: &Path, entry: &str, test: bool) -> Result<(), String> {
    let (file, name) = entry
        .split_once("::")
        .ok_or("native entry must name a Rust symbol")?;
    if !file.ends_with(".rs") {
        return Err("native entry must name a Rust source".into());
    }
    names_only(file)?;
    let mut found = false;
    for native in NATIVE {
        let native = root.join(native);
        if native.join(file).is_file() {
            found |= declares(&safe_path(&native, file)?, name, test)?;
        }
    }
    if !found {
        return Err(format!("missing native Rust symbol {entry}"));
    }
    Ok(())
}

/// Whether a source file has the function or method, or the test of that name.
fn declares(path: &Path, name: &str, test: bool) -> Result<bool, String> {
    let source = std::fs::read_to_string(path).map_err(|error| error.to_string())?;
    let syntax = syn::parse_file(&source).map_err(|error| error.to_string())?;
    Ok(if let Some((owner, method)) = name.split_once("::") {
        !test
            && syntax.items.iter().any(|item| {
                let Item::Impl(block) = item else {
                    return false;
                };
                let Type::Path(receiver) = block.self_ty.as_ref() else {
                    return false;
                };
                receiver
                .path
                .segments
                .last()
                .is_some_and(|segment| segment.ident == owner)
                && block.items.iter().any(
                    |item| matches!(item, ImplItem::Fn(function) if function.sig.ident == method),
                )
            })
    } else {
        syntax.items.iter().any(|item| {
            matches!(item, Item::Fn(function)
            if function.sig.ident == name
                && (!test || function.attrs.iter().any(is_test)))
        })
    })
}

/// `#[test]`, or a test of the game logic that `apps/client/src/window_tests` runs when the
/// client is built with its window.
fn is_test(attribute: &syn::Attribute) -> bool {
    attribute.path().is_ident("test")
        || attribute.path().is_ident("cfg_attr")
            && attribute.meta.require_list().is_ok_and(|list| {
                list.tokens.to_string().replace(' ', "") == "not(bevy_shell),test"
            })
}
