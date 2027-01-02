//! Copies the dispatch sources into `OUT_DIR` as a library that an ordinary test crate can link.
//!
//! PostgreSQL scenario tests name private dispatch items and use its `cfg(test)` hooks. The copy
//! therefore opens every module-level visibility to `pub` and switches `cfg(test)` on, while the
//! test modules themselves stay out: they are listed in a *mirror*, a module tree that re-exports
//! the open library and mounts the original test files at their original module paths.
//!
//! The text is edited in place by token spans, so every line keeps its number. Nothing here
//! resolves names or types; the rules are:
//!
//! - items, inherent methods, struct and union fields and restricted `use` become `pub`; trait
//!   items, trait implementations, enum variants and macro patterns stay as they are;
//! - a private `use` becomes `pub` only in a module with test descendants, because only
//!   descendants can name it;
//! - a test-only module stays out unless product code names it (a hook); a test-only item that is
//!   a test, or that names a module which stays out, moves to the mirror with it;
//! - the sources may be several packages, because `cfg(test)` hooks do not cross crates: the first
//!   is the root of the library, each other one becomes a module with the name of its library, and
//!   the paths between them are rewritten. Only the first has a mirror; the unit tests of the
//!   others stay with their own package;
//! - `postgres_tests` never enters the library: a product hook that names it is an error.

use proc_macro2::{Delimiter, Group, TokenStream, TokenTree};
use std::collections::{BTreeMap, BTreeSet};
use std::error::Error;
use std::fmt::Write as _;
use std::ops::Range;
use std::path::{Path, PathBuf};

type Result<T> = std::result::Result<T, Box<dyn Error>>;

/// Modules that hold scenarios. They never enter the library, whoever names them.
const SCENARIO_MODULES: &[&str] = &["postgres_tests"];

/// The path of `use super::*`.
const PARENT_GLOB: [&str; 2] = ["super", "*"];

/// One package whose library is copied.
pub struct Package<'a> {
    /// The Cargo name (`CARGO_PKG_NAME` of the original).
    pub name: &'a str,
    /// The package directory (`CARGO_MANIFEST_DIR` of the original).
    pub directory: &'a Path,
    /// The `OUT_DIR` its generators wrote to.
    pub generated: &'a Path,
}

impl Package<'_> {
    fn library(&self) -> String {
        self.name.replace('-', "_")
    }
}

/// Where the converter reads and what the copied text must keep meaning.
pub struct Layout<'a> {
    /// The packages to open; the first is the root of the library.
    pub packages: &'a [Package<'a>],
    /// The directory the copy is written to.
    pub out: &'a Path,
    /// The Rust name of the open library.
    pub library: &'a str,
    /// Test-only modules without tests that must be in the library although no product code names
    /// them: they extend a product type with inherent methods.
    pub extensions: &'a [&'a str],
}

/// How many places of each kind the copy changed.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Counts {
    pub items: usize,
    pub methods: usize,
    pub fields: usize,
    pub imports: usize,
    pub macro_visibilities: usize,
    pub test_cfgs: usize,
}

pub struct Conversion {
    /// Path below [`Layout::out`] and content.
    pub files: BTreeMap<PathBuf, String>,
    /// Every source that decides the content of the library.
    pub inputs: BTreeSet<PathBuf>,
    /// Test modules mounted by the mirror.
    pub scenarios: BTreeSet<String>,
    /// Test-only modules that the library holds because product code names them.
    pub hooks: BTreeSet<String>,
    /// Test-only items that moved to the mirror.
    pub moved_items: Vec<String>,
    /// Globs over a module that is not an ancestor: opening may add names to them.
    pub foreign_globs: Vec<String>,
    pub counts: Counts,
}

/// The library root and the mirror root, below [`Layout::out`].
pub const LIBRARY_ROOT: &str = "lib.rs";
pub const MIRROR_ROOT: &str = "mirror/mod.rs";

pub fn convert(layout: &Layout<'_>) -> Result<Conversion> {
    let mut converter = Converter::new(layout)?;
    converter.load()?;
    converter.emit()
}

// ---------------------------------------------------------------------------------------------
// Tokens

fn range(token: &TokenTree) -> Range<usize> {
    token.span().byte_range()
}

fn is_punct(token: Option<&TokenTree>, expected: char) -> bool {
    matches!(token, Some(TokenTree::Punct(punct)) if punct.as_char() == expected)
}

fn ident(token: Option<&TokenTree>) -> Option<String> {
    match token {
        Some(TokenTree::Ident(ident)) => Some(ident.to_string()),
        _ => None,
    }
}

fn is_ident(token: Option<&TokenTree>, expected: &str) -> bool {
    matches!(token, Some(TokenTree::Ident(ident)) if ident == expected)
}

fn group(token: Option<&TokenTree>, delimiter: Delimiter) -> Option<&Group> {
    match token {
        Some(TokenTree::Group(group)) if group.delimiter() == delimiter => Some(group),
        _ => None,
    }
}

fn trees(stream: TokenStream) -> Vec<TokenTree> {
    stream.into_iter().collect()
}

fn is_path_separator(tokens: &[TokenTree], at: usize) -> bool {
    is_punct(tokens.get(at), ':') && is_punct(tokens.get(at + 1), ':')
}

/// The value of a string literal token.
fn string_literal(token: &TokenTree) -> Option<String> {
    let TokenTree::Literal(literal) = token else {
        return None;
    };
    let text = literal.to_string();
    if let Some(raw) = text.strip_prefix('r') {
        let raw = raw.trim_matches('#');
        return Some(raw.strip_prefix('"')?.strip_suffix('"')?.to_owned());
    }
    let inner = text.strip_prefix('"')?.strip_suffix('"')?;
    // Paths need no other escape; an unknown one is refused by the caller.
    (!inner.replace("\\\\", "").contains('\\')).then(|| inner.replace("\\\\", "\\"))
}

/// Index after the type or bound that starts at `at`: the next top-level comma or the end.
fn end_of_type(tokens: &[TokenTree], mut at: usize) -> usize {
    let mut angles = 0_i32;
    while let Some(token) = tokens.get(at) {
        if let TokenTree::Punct(punct) = token {
            match punct.as_char() {
                '<' => angles += 1,
                '>' if !(at > 0 && (is_punct(tokens.get(at - 1), '-'))) => angles -= 1,
                ',' if angles == 0 => return at,
                _ => {}
            }
        }
        at += 1;
    }
    at
}

// ---------------------------------------------------------------------------------------------
// Items

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    Use,
    Module,
    Struct,
    Impl,
    TraitImpl,
    MacroRules,
    MacroCall,
    /// Any other item with a visibility of its own.
    Plain,
    /// `extern "C" { .. }`: nothing to open.
    Foreign,
}

struct Attribute {
    /// Token index of the `#`.
    at: usize,
    name: String,
    /// The tokens after the name.
    arguments: Vec<TokenTree>,
    range: Range<usize>,
}

struct Item {
    attributes: Vec<Attribute>,
    /// Tokens of the item after its attributes.
    tokens: Range<usize>,
    /// Token index after the visibility.
    body: usize,
    kind: Kind,
}

fn attribute(tokens: &[TokenTree], at: usize) -> Option<(Attribute, usize)> {
    if !is_punct(tokens.get(at), '#') {
        return None;
    }
    let bracket = group(tokens.get(at + 1), Delimiter::Bracket)?;
    let content = trees(bracket.stream());
    let mut name = String::new();
    let mut index = 0;
    while let Some(part) = ident(content.get(index)) {
        name = part;
        index += 1;
        if !is_path_separator(&content, index) {
            break;
        }
        index += 2;
    }
    Some((
        Attribute {
            at,
            name,
            arguments: content.get(index..).unwrap_or_default().to_vec(),
            range: range(&tokens[at]).start..range(&tokens[at + 1]).end,
        },
        at + 2,
    ))
}

fn visibility_end(tokens: &[TokenTree], at: usize) -> usize {
    if !is_ident(tokens.get(at), "pub") {
        return at;
    }
    match group(tokens.get(at + 1), Delimiter::Parenthesis) {
        Some(scope) if is_restriction(scope) => at + 2,
        _ => at + 1,
    }
}

/// `(crate)`, `(self)`, `(super)` or `(in path)` after `pub`.
fn is_restriction(scope: &Group) -> bool {
    let content = trees(scope.stream());
    let first = ident(content.first());
    match first.as_deref() {
        Some("in") => true,
        Some("crate" | "self" | "super") => content.len() == 1,
        _ => false,
    }
}

/// Split module-level tokens into items. Inner attributes are skipped.
fn items(tokens: &[TokenTree]) -> Result<Vec<Item>> {
    let mut found = Vec::new();
    let mut at = 0;
    while at < tokens.len() {
        if is_punct(tokens.get(at), '#') && is_punct(tokens.get(at + 1), '!') {
            at += 3;
            continue;
        }
        if is_punct(tokens.get(at), ';') {
            at += 1;
            continue;
        }
        let mut attributes = Vec::new();
        while let Some((next, after)) = attribute(tokens, at) {
            attributes.push(next);
            at = after;
        }
        if at >= tokens.len() {
            break;
        }
        let body = visibility_end(tokens, at);
        let (kind, end) = item_kind(tokens, body)?;
        found.push(Item {
            attributes,
            tokens: at..end,
            body,
            kind,
        });
        at = end;
    }
    Ok(found)
}

fn item_kind(tokens: &[TokenTree], body: usize) -> Result<(Kind, usize)> {
    let mut at = body;
    let mut until_semicolon = false;
    let mut kind = Kind::Plain;
    // Qualifiers in front of the keyword that names the item.
    loop {
        let Some(word) = ident(tokens.get(at)) else {
            // `::path::macro! { .. }`
            if is_path_separator(tokens, at) {
                at += 2;
                continue;
            }
            let place = tokens.get(at).map_or(0, |token| range(token).start);
            return Err(format!("no item at byte {place}").into());
        };
        match word.as_str() {
            "use" => {
                kind = Kind::Use;
                until_semicolon = true;
            }
            "mod" => kind = Kind::Module,
            "struct" | "union" if ident(tokens.get(at + 1)).is_some() => kind = Kind::Struct,
            "impl" => kind = Kind::Impl,
            "static" | "type" => until_semicolon = true,
            "const" => {
                if matches!(
                    ident(tokens.get(at + 1)).as_deref(),
                    Some("fn" | "async" | "unsafe" | "extern")
                ) {
                    at += 1;
                    continue;
                }
                until_semicolon = true;
            }
            "async" | "unsafe" | "safe" | "auto" | "default" => {
                at += 1;
                continue;
            }
            "extern" => {
                at += 1;
                if matches!(tokens.get(at), Some(TokenTree::Literal(_))) {
                    at += 1;
                }
                if group(tokens.get(at), Delimiter::Brace).is_some() {
                    return Ok((Kind::Foreign, at + 1));
                }
                if is_ident(tokens.get(at), "crate") {
                    until_semicolon = true;
                    break;
                }
                continue;
            }
            "fn" | "enum" | "trait" => {}
            _ => return macro_item(tokens, at),
        }
        break;
    }
    let mut end = at;
    let mut angles = 0_i32;
    while let Some(token) = tokens.get(end) {
        match token {
            TokenTree::Punct(punct) if punct.as_char() == ';' => return Ok((kind, end + 1)),
            TokenTree::Punct(punct) if punct.as_char() == '<' => angles += 1,
            TokenTree::Punct(punct)
                if punct.as_char() == '>' && !is_punct(tokens.get(end.wrapping_sub(1)), '-') =>
            {
                angles -= 1;
            }
            TokenTree::Ident(word)
                if kind == Kind::Impl
                    && angles == 0
                    && word == "for"
                    && !is_punct(tokens.get(end + 1), '<') =>
            {
                kind = Kind::TraitImpl;
            }
            TokenTree::Group(group)
                if !until_semicolon && group.delimiter() == Delimiter::Brace && angles <= 0 =>
            {
                return Ok((kind, end + 1));
            }
            _ => {}
        }
        end += 1;
    }
    Err("an item has no end".into())
}

fn macro_item(tokens: &[TokenTree], start: usize) -> Result<(Kind, usize)> {
    let mut at = start;
    while !is_punct(tokens.get(at), '!') {
        if ident(tokens.get(at)).is_none() && !is_punct(tokens.get(at), ':') {
            let place = tokens.get(at).map_or(0, |token| range(token).start);
            return Err(format!("unknown item at byte {place}").into());
        }
        at += 1;
    }
    let kind = if is_ident(tokens.get(start), "macro_rules") {
        Kind::MacroRules
    } else {
        Kind::MacroCall
    };
    at += 1;
    if ident(tokens.get(at)).is_some() {
        at += 1;
    }
    let Some(TokenTree::Group(arguments)) = tokens.get(at) else {
        return Err("a macro item has no arguments".into());
    };
    let semicolon = arguments.delimiter() != Delimiter::Brace && is_punct(tokens.get(at + 1), ';');
    Ok((kind, at + 1 + usize::from(semicolon)))
}

// ---------------------------------------------------------------------------------------------
// cfg predicates

/// Whether a predicate can hold in a production build and in the open library.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Truth {
    Yes,
    No,
    Unknown,
}

impl Truth {
    fn not(self) -> Self {
        match self {
            Self::Yes => Self::No,
            Self::No => Self::Yes,
            Self::Unknown => Self::Unknown,
        }
    }
}

/// Evaluate with `test` off, as a production build does.
fn production_truth(tokens: &[TokenTree]) -> Truth {
    let Some(name) = ident(tokens.first()) else {
        return Truth::Unknown;
    };
    let nested = || -> Vec<Truth> {
        let Some(arguments) = group(tokens.get(1), Delimiter::Parenthesis) else {
            return Vec::new();
        };
        let content = trees(arguments.stream());
        content
            .split(|token| is_punct(Some(token), ','))
            .filter(|part| !part.is_empty())
            .map(production_truth)
            .collect()
    };
    match name.as_str() {
        "test" if tokens.len() == 1 => Truth::No,
        "not" => nested().first().map_or(Truth::Unknown, |inner| inner.not()),
        "all" => {
            let parts = nested();
            if parts.contains(&Truth::No) {
                Truth::No
            } else if parts.iter().all(|part| *part == Truth::Yes) {
                Truth::Yes
            } else {
                Truth::Unknown
            }
        }
        "any" => {
            let parts = nested();
            if parts.contains(&Truth::Yes) {
                Truth::Yes
            } else if parts.iter().all(|part| *part == Truth::No) {
                Truth::No
            } else {
                Truth::Unknown
            }
        }
        _ => Truth::Unknown,
    }
}

fn is_test_only(attributes: &[Attribute]) -> bool {
    attributes.iter().any(|attribute| {
        attribute.name == "test"
            || (attribute.name == "cfg"
                && group(attribute.arguments.first(), Delimiter::Parenthesis).is_some_and(
                    |predicate| production_truth(&trees(predicate.stream())) == Truth::No,
                ))
    })
}

// ---------------------------------------------------------------------------------------------
// Paths named by tokens

/// Collect every `a::b` path, expanding `use` groups. A `*` segment marks a glob.
fn collect_paths(tokens: &[TokenTree], paths: &mut BTreeSet<Vec<String>>) {
    let mut at = 0;
    while at < tokens.len() {
        match &tokens[at] {
            TokenTree::Ident(_) if is_path_separator(tokens, at + 1) => {
                at = collect_path(tokens, at, &mut Vec::new(), paths);
            }
            TokenTree::Group(inner) => {
                collect_paths(&trees(inner.stream()), paths);
                at += 1;
            }
            _ => at += 1,
        }
    }
}

fn collect_path(
    tokens: &[TokenTree],
    mut at: usize,
    prefix: &mut Vec<String>,
    paths: &mut BTreeSet<Vec<String>>,
) -> usize {
    loop {
        match tokens.get(at) {
            Some(TokenTree::Ident(segment)) => {
                prefix.push(segment.to_string());
                at += 1;
                if !is_path_separator(tokens, at) {
                    break;
                }
                at += 2;
            }
            Some(TokenTree::Group(inner)) if inner.delimiter() == Delimiter::Brace => {
                for part in trees(inner.stream()).split(|token| is_punct(Some(token), ',')) {
                    if !part.is_empty() {
                        collect_path(part, 0, &mut prefix.clone(), paths);
                    }
                }
                return at + 1;
            }
            Some(TokenTree::Punct(star)) if star.as_char() == '*' => {
                prefix.push("*".to_owned());
                at += 1;
                break;
            }
            _ => break,
        }
    }
    paths.insert(std::mem::take(prefix));
    at
}

/// One name of a `use`.
struct Leaf {
    path: Vec<String>,
    /// The name it has in the module.
    name: String,
    /// Bytes to remove so that the rest of its group stays; `None` outside a group.
    place: Option<Range<usize>>,
    /// Names a scenario, or an import of one.
    moved: bool,
}

/// The names of a use tree, with byte offsets moved by `base`.
fn leaves(
    tokens: &[TokenTree],
    prefix: &[String],
    place: Option<Range<usize>>,
    base: usize,
    found: &mut Vec<Leaf>,
) {
    let open = tokens
        .iter()
        .position(|token| group(Some(token), Delimiter::Brace).is_some());
    let mut path = prefix.to_vec();
    path.extend(
        tokens[..open.unwrap_or(tokens.len())]
            .iter()
            .take_while(|token| !is_ident(Some(token), "as") && !is_punct(Some(token), ';'))
            .filter_map(|token| match token {
                TokenTree::Ident(segment) => Some(segment.to_string()),
                TokenTree::Punct(star) if star.as_char() == '*' => Some("*".to_owned()),
                _ => None,
            }),
    );
    let Some(TokenTree::Group(inner)) = open.and_then(|open| tokens.get(open)) else {
        let alias = tokens
            .iter()
            .skip_while(|token| !is_ident(Some(token), "as"))
            .nth(1);
        let name = ident(alias)
            .or_else(|| {
                path.iter()
                    .rfind(|segment| segment.as_str() != "self")
                    .cloned()
            })
            .unwrap_or_default();
        found.push(Leaf {
            path,
            name,
            place,
            moved: false,
        });
        return;
    };
    let content = trees(inner.stream());
    for part in content.split_inclusive(|token| is_punct(Some(token), ',')) {
        let (Some(first), Some(last)) = (part.first(), part.last()) else {
            continue;
        };
        let place = range(first).start + base..range(last).end + base;
        let part = match part {
            [rest @ .., comma] if is_punct(Some(comma), ',') => rest,
            all => all,
        };
        leaves(part, &path, Some(place), base, found);
    }
}

// ---------------------------------------------------------------------------------------------
// The converter

#[derive(Debug, Clone)]
struct Edit {
    range: Range<usize>,
    text: String,
}

struct Source {
    origin: PathBuf,
    /// Where the copy goes, below the output directory.
    copy: PathBuf,
    text: String,
    edits: Vec<Edit>,
    /// Private imports: the module decides whether they open.
    imports: Vec<Import>,
    /// First segments of module-level imports: the module, the name and its place.
    heads: Vec<(usize, String, usize)>,
}

struct Import {
    module: usize,
    edit: Edit,
    names: BTreeSet<String>,
    /// `use super::*`
    of_parent: bool,
}

struct Module {
    name: String,
    parent: Option<usize>,
    children: BTreeMap<String, usize>,
    /// Test-only and not (yet) named by product code.
    held_out: bool,
    /// Directory of child modules without `#[path]`.
    directory: PathBuf,
    /// Set for a test-only module until product code names it.
    declaration: Option<Declaration>,
    macros: Vec<(String, String)>,
}

/// A `mod` item as written, kept until it is known which side it belongs to.
#[derive(Clone)]
struct Declaration {
    source: usize,
    /// The whole item, attributes included.
    whole: Range<usize>,
    /// The item without its attributes.
    item: Range<usize>,
    /// Attribute text without `#[path]`.
    attributes: String,
    /// The `#[cfg]` attributes among them.
    conditions: String,
    /// Text of the visibility, as written.
    visibility: String,
    path_attribute: Option<Range<usize>>,
    test_only: bool,
    body: Body,
}

#[derive(Clone)]
enum Body {
    File {
        path: PathBuf,
        /// Mounted by `#[path]`, so its own children live beside it.
        explicit: bool,
    },
    Inline(Range<usize>),
}

/// A test-only item that is not a module.
struct TestItem {
    module: usize,
    source: usize,
    whole: Range<usize>,
    is_test: bool,
    is_impl: bool,
    label: String,
    paths: BTreeSet<Vec<String>>,
    /// The names of a `use`: each belongs to the library or to the test crate.
    leaves: Vec<Leaf>,
    moved: bool,
}

impl TestItem {
    /// The mirror repeats an item of which any part left the library.
    fn is_mirrored(&self) -> bool {
        self.moved || self.leaves.iter().any(|leaf| leaf.moved)
    }
}

struct Reference {
    module: usize,
    source: usize,
    paths: BTreeSet<Vec<String>>,
}

struct Converter<'a> {
    layout: &'a Layout<'a>,
    /// The canonical directories of [`Layout::packages`], and their root modules.
    directories: Vec<PathBuf>,
    roots: Vec<usize>,
    /// Library names of the packages that are modules here.
    libraries: Vec<String>,
    sources: Vec<Source>,
    modules: Vec<Module>,
    test_items: Vec<TestItem>,
    references: Vec<Reference>,
    inputs: BTreeSet<PathBuf>,
    counts: Counts,
    globs: Vec<(usize, Vec<String>, String)>,
    /// Every path of a module-level `use`.
    uses: BTreeSet<(usize, Vec<String>)>,
    /// Every name such a `use` gives its module, with the path it stands for.
    names: BTreeSet<(usize, String, Vec<String>)>,
    /// The first source that named each hook module.
    callers: BTreeMap<usize, String>,
    /// Product code that names a scenario module.
    refused: BTreeSet<String>,
}

/// The scan position: which module, in which source, at which byte offset.
#[derive(Clone)]
struct Scope {
    module: usize,
    source: usize,
    base: usize,
    /// Directory a `#[path]` attribute is relative to.
    path_base: PathBuf,
    /// The items belong to a module that is already test-only.
    in_hook: bool,
}

impl<'a> Converter<'a> {
    fn new(layout: &'a Layout<'a>) -> Result<Self> {
        Ok(Self {
            layout,
            directories: layout
                .packages
                .iter()
                .map(|package| package.directory.canonicalize())
                .collect::<std::io::Result<_>>()?,
            roots: Vec::new(),
            libraries: layout
                .packages
                .iter()
                .skip(1)
                .map(Package::library)
                .collect(),
            sources: Vec::new(),
            modules: Vec::new(),
            test_items: Vec::new(),
            references: Vec::new(),
            inputs: BTreeSet::new(),
            counts: Counts::default(),
            globs: Vec::new(),
            uses: BTreeSet::new(),
            names: BTreeSet::new(),
            callers: BTreeMap::new(),
            refused: BTreeSet::new(),
        })
    }

    fn load(&mut self) -> Result<()> {
        for (index, directory) in self.directories.clone().into_iter().enumerate() {
            let directory = directory.join("src");
            let module = self.modules.len();
            let (name, parent) = match index {
                0 => (String::new(), None),
                _ => (self.libraries[index - 1].clone(), Some(0)),
            };
            self.modules.push(Module {
                name: name.clone(),
                parent,
                children: BTreeMap::new(),
                held_out: false,
                directory: directory.clone(),
                declaration: None,
                macros: Vec::new(),
            });
            self.roots.push(module);
            let copy = match parent {
                None => PathBuf::from(LIBRARY_ROOT),
                Some(parent) => {
                    if self.modules[parent].children.insert(name, module).is_some() {
                        return Err("a package has the name of a root module".into());
                    }
                    self.module_file(module)
                }
            };
            self.load_file(module, &directory.join("lib.rs"), copy, false)?;
        }
        for extension in self.layout.extensions {
            let path: Vec<String> = extension.split("::").map(str::to_owned).collect();
            let module = self
                .held_out_module(0, &path)
                .filter(|&module| self.module_path(module) == *extension)
                .ok_or_else(|| format!("{extension} is not a test-only module"))?;
            self.pull_in(module, Path::new("the extension list"))?;
        }
        // Product code may name a test-only module (a hook), whose own code may name another.
        let mut scanned = 0;
        while scanned < self.references.len() || self.pull_items()? {
            while scanned < self.references.len() {
                let reference = &self.references[scanned];
                let hits: BTreeSet<usize> = reference
                    .paths
                    .iter()
                    .filter_map(|path| self.held_out_module(reference.module, path))
                    .collect();
                let origin = self.sources[reference.source].origin.clone();
                for hit in hits {
                    self.pull_in(hit, &origin)?;
                }
                scanned += 1;
            }
        }
        if !self.refused.is_empty() {
            let refused: Vec<String> = std::mem::take(&mut self.refused).into_iter().collect();
            return Err(format!(
                "the open library cannot call the test crate; put the shared state in a small \
                 `cfg(test)` module beside the caller and let both sides use it:\n{}",
                refused.join("\n")
            )
            .into());
        }
        Ok(())
    }

    /// Inherent implementations and hook functions cannot leave the crate of their type or caller,
    /// so what they name becomes a hook. Everything else that names a held-out module moves.
    fn pull_items(&mut self) -> Result<bool> {
        let mut pulled = false;
        for index in 0..self.test_items.len() {
            let item = &self.test_items[index];
            if item.is_impl && !item.moved {
                let hits: BTreeSet<usize> = item
                    .paths
                    .iter()
                    .filter_map(|path| self.held_out_module(item.module, path))
                    .collect();
                let origin = self.sources[item.source].origin.clone();
                for hit in hits {
                    self.pull_in(hit, &origin)?;
                    pulled |= !self.modules[hit].held_out;
                }
            }
        }
        Ok(pulled)
    }

    fn load_file(
        &mut self,
        module: usize,
        path: &Path,
        copy: PathBuf,
        in_hook: bool,
    ) -> Result<usize> {
        let text = std::fs::read_to_string(path)
            .map_err(|error| format!("{}: {error}", path.display()))?;
        let source = self.sources.len();
        self.sources.push(Source {
            origin: path.to_owned(),
            copy,
            text,
            edits: Vec::new(),
            imports: Vec::new(),
            heads: Vec::new(),
        });
        self.inputs.insert(path.to_owned());
        let whole = 0..self.sources[source].text.len();
        let scope = Scope {
            module,
            source,
            base: 0,
            path_base: path.parent().unwrap_or(Path::new("")).to_owned(),
            in_hook,
        };
        self.scan_text(&scope, whole)?;
        Ok(source)
    }

    /// Tokenize one range of a source and record every edit in it.
    fn scan_text(&mut self, scope: &Scope, part: Range<usize>) -> Result<()> {
        let origin = self.sources[scope.source].origin.display().to_string();
        let text = self.sources[scope.source].text[part.clone()].to_owned();
        let stream: TokenStream = text
            .parse()
            .map_err(|error| format!("{origin}: cannot tokenize: {error}"))?;
        let scope = Scope {
            base: part.start,
            ..scope.clone()
        };
        self.scan_items(&scope, &trees(stream))
            .map_err(|error| format!("{origin}: {error}").into())
    }

    fn edit(&mut self, scope: &Scope, at: Range<usize>, text: String) {
        self.sources[scope.source].edits.push(Edit {
            range: at.start + scope.base..at.end + scope.base,
            text,
        });
    }

    fn slice(&self, scope: &Scope, at: Range<usize>) -> &str {
        &self.sources[scope.source].text[at.start + scope.base..at.end + scope.base]
    }

    fn scan_items(&mut self, scope: &Scope, tokens: &[TokenTree]) -> Result<()> {
        for item in items(tokens)? {
            let first = item
                .attributes
                .first()
                .map_or(item.tokens.start, |attribute| attribute.at);
            let whole = range(&tokens[first]).start..range(&tokens[item.tokens.end - 1]).end;
            if item.kind == Kind::Module {
                self.scan_module(scope, tokens, &item, whole)?;
                continue;
            }
            let test_only = is_test_only(&item.attributes);
            let body = &tokens[item.tokens.clone()];
            let mut paths = BTreeSet::new();
            if item.kind == Kind::Use {
                collect_path(tokens, item.body + 1, &mut Vec::new(), &mut paths);
            } else {
                collect_paths(body, &mut paths);
            }
            let globs: Vec<Vec<String>> = paths
                .iter()
                .filter(|path| path.last().is_some_and(|last| last == "*"))
                .cloned()
                .collect();
            if test_only {
                let mut named = Vec::new();
                if item.kind == Kind::Use {
                    let tree = &tokens[item.body + 1..item.tokens.end];
                    leaves(tree, &[], None, scope.base, &mut named);
                }
                self.test_items.push(TestItem {
                    module: scope.module,
                    source: scope.source,
                    whole: whole.start + scope.base..whole.end + scope.base,
                    is_test: item
                        .attributes
                        .iter()
                        .any(|attribute| attribute.name == "test"),
                    is_impl: matches!(item.kind, Kind::Impl | Kind::TraitImpl),
                    label: self
                        .slice(
                            scope,
                            range(&body[0]).start..range(&body[body.len() - 1]).end,
                        )
                        .lines()
                        .next()
                        .unwrap_or_default()
                        .to_owned(),
                    paths,
                    leaves: named,
                    moved: false,
                });
            } else {
                self.references.push(Reference {
                    module: scope.module,
                    source: scope.source,
                    paths,
                });
            }
            if item.kind == Kind::Use && !globs.is_empty() {
                let text = self
                    .slice(
                        scope,
                        range(&body[0]).start..range(&body[body.len() - 1]).end,
                    )
                    .to_owned();
                for glob in globs {
                    self.globs.push((scope.module, glob, text.clone()));
                }
            }
            self.scan_item(scope, tokens, &item)?;
            let start = item
                .attributes
                .first()
                .map_or(item.tokens.start, |attribute| attribute.at);
            self.scan_nested(scope, &tokens[start..item.tokens.end])?;
        }
        Ok(())
    }

    /// Open the visibilities of one item that is not a module.
    fn scan_item(&mut self, scope: &Scope, tokens: &[TokenTree], item: &Item) -> Result<()> {
        let end = item.tokens.end;
        match item.kind {
            Kind::Use => {
                let mut paths = BTreeSet::new();
                collect_path(tokens, item.body + 1, &mut Vec::new(), &mut paths);
                let tree = &tokens[item.body + 1..end];
                self.scan_heads(scope, tree);
                let mut named = Vec::new();
                leaves(tree, &[], None, scope.base, &mut named);
                self.names.extend(
                    named
                        .into_iter()
                        .map(|leaf| (scope.module, leaf.name, leaf.path)),
                );
                let of_parent = paths.len() == 1
                    && paths
                        .iter()
                        .all(|path| path.iter().map(String::as_str).eq(PARENT_GLOB));
                let names = paths
                    .iter()
                    .filter_map(|path| path.last().cloned())
                    .collect();
                self.uses
                    .extend(paths.into_iter().map(|path| (scope.module, path)));
                if let Some(edit) = visibility_edit(tokens, item.tokens.start, item.body) {
                    let edit = Edit {
                        range: edit.range.start + scope.base..edit.range.end + scope.base,
                        text: edit.text,
                    };
                    self.sources[scope.source].imports.push(Import {
                        module: if item.tokens.start == item.body {
                            scope.module
                        } else {
                            // A restricted import is visible outside its own module.
                            usize::MAX
                        },
                        edit,
                        names,
                        of_parent,
                    });
                }
            }
            Kind::Struct => {
                self.open(scope, tokens, item.tokens.start, item.body, |counts| {
                    &mut counts.items
                });
                self.scan_fields(scope, &tokens[item.body..end]);
            }
            Kind::Impl => {
                let Some(content) = group(tokens.get(end - 1), Delimiter::Brace) else {
                    return Err("an impl has no body".into());
                };
                let content = trees(content.stream());
                for member in items(&content)? {
                    if member.kind == Kind::MacroCall {
                        self.scan_macro_visibilities(
                            scope,
                            &content[member.tokens.start..member.tokens.end],
                        );
                    } else {
                        self.open(
                            scope,
                            &content,
                            member.tokens.start,
                            member.body,
                            |counts| &mut counts.methods,
                        );
                    }
                }
            }
            Kind::Plain => self.open(scope, tokens, item.tokens.start, item.body, |counts| {
                &mut counts.items
            }),
            Kind::MacroRules => {
                let name = ident(tokens.get(item.body + 2)).unwrap_or_default();
                let text = self
                    .slice(
                        scope,
                        range(&tokens[item.tokens.start]).start..range(&tokens[end - 1]).end,
                    )
                    .to_owned();
                self.modules[scope.module].macros.push((name, text));
                self.scan_macro_visibilities(scope, &tokens[item.body..end]);
            }
            Kind::MacroCall => self.scan_macro_call(scope, tokens, item)?,
            Kind::TraitImpl | Kind::Foreign | Kind::Module => {}
        }
        Ok(())
    }

    /// Note where the paths of a `use` start: in the group, if it opens with one.
    fn scan_heads(&mut self, scope: &Scope, tokens: &[TokenTree]) {
        if let Some(content) = group(tokens.first(), Delimiter::Brace) {
            for part in trees(content.stream()).split(|token| is_punct(Some(token), ',')) {
                self.scan_heads(scope, part);
            }
        } else if let Some(TokenTree::Ident(name)) = tokens.first() {
            let at = range(&tokens[0]).start + scope.base;
            self.sources[scope.source]
                .heads
                .push((scope.module, name.to_string(), at));
        }
    }

    /// Both crate roots are `include!`d, which makes every item an item of a macro. There a module
    /// declared beside an import is ambiguous with the same name from a glob, unless the import
    /// starts at `self`.
    fn anchors(&self, source: usize) -> impl Iterator<Item = Edit> + '_ {
        self.sources[source]
            .heads
            .iter()
            .filter(|(module, name, _)| {
                self.modules[*module].children.contains_key(name) && !self.libraries.contains(name)
            })
            .map(|&(_, _, at)| Edit {
                range: at..at,
                text: "self::".to_owned(),
            })
    }

    fn scan_macro_call(&mut self, scope: &Scope, tokens: &[TokenTree], item: &Item) -> Result<()> {
        let call = &tokens[item.body..item.tokens.end];
        let bang = call
            .iter()
            .position(|token| is_punct(Some(token), '!'))
            .ok_or("a macro call has no `!`")?;
        let name = ident(call.get(bang.wrapping_sub(1))).unwrap_or_default();
        let Some(TokenTree::Group(arguments)) = call.get(bang + 1) else {
            return Err("a macro call has no arguments".into());
        };
        let content = trees(arguments.stream());
        match name.as_str() {
            "include" => {
                let argument = self.evaluate(scope, &content)?;
                let path = scope_file(&self.sources[scope.source].origin, &argument);
                let stem = path
                    .file_name()
                    .and_then(|name| name.to_str())
                    .ok_or("an include has no file name")?
                    .to_owned();
                let copy = self
                    .module_file(scope.module)
                    .with_extension("")
                    .join(format!("include_{}_{stem}", self.sources.len()));
                self.load_file(scope.module, &path, copy, scope.in_hook)?;
            }
            // Their declarations look like items but carry no item grammar of their own.
            "thread_local" | "task_local" => {
                for (at, token) in content.iter().enumerate() {
                    // `&'static` is a lifetime, not a declaration.
                    let lifetime = at > 0 && is_punct(content.get(at - 1), '\'');
                    if is_ident(Some(token), "static") && !lifetime {
                        let start = statement_start(&content, at);
                        self.open(scope, &content, start, at, |counts| &mut counts.items);
                    }
                }
            }
            _ => self.scan_macro_visibilities(scope, call),
        }
        Ok(())
    }

    fn open(
        &mut self,
        scope: &Scope,
        tokens: &[TokenTree],
        start: usize,
        body: usize,
        count: impl Fn(&mut Counts) -> &mut usize,
    ) {
        if let Some(edit) = visibility_edit(tokens, start, body) {
            *count(&mut self.counts) += 1;
            self.edit(scope, edit.range, edit.text);
        }
    }

    fn scan_fields(&mut self, scope: &Scope, tokens: &[TokenTree]) {
        let mut angles = 0_i32;
        for (at, token) in tokens.iter().enumerate() {
            match token {
                TokenTree::Punct(punct) if punct.as_char() == '<' => angles += 1,
                TokenTree::Punct(punct)
                    if punct.as_char() == '>' && !is_punct(tokens.get(at.wrapping_sub(1)), '-') =>
                {
                    angles -= 1;
                }
                TokenTree::Ident(word) if angles == 0 && word == "where" => {
                    // Only the braces of a named struct follow; bounds hold no fields.
                    if let Some(TokenTree::Group(last)) = tokens.last()
                        && last.delimiter() == Delimiter::Brace
                    {
                        self.scan_field_list(scope, &trees(last.stream()));
                    }
                    return;
                }
                TokenTree::Group(fields)
                    if angles == 0
                        && matches!(
                            fields.delimiter(),
                            Delimiter::Brace | Delimiter::Parenthesis
                        ) =>
                {
                    self.scan_field_list(scope, &trees(fields.stream()));
                    return;
                }
                _ => {}
            }
        }
    }

    fn scan_field_list(&mut self, scope: &Scope, tokens: &[TokenTree]) {
        let mut at = 0;
        while at < tokens.len() {
            while let Some((_, after)) = attribute(tokens, at) {
                at = after;
            }
            if at >= tokens.len() {
                break;
            }
            let body = visibility_end(tokens, at);
            self.open(scope, tokens, at, body, |counts| &mut counts.fields);
            at = end_of_type(tokens, body) + 1;
        }
    }

    /// Macro bodies have no known grammar: only written restrictions are lifted there.
    fn scan_macro_visibilities(&mut self, scope: &Scope, tokens: &[TokenTree]) {
        for (at, token) in tokens.iter().enumerate() {
            if let TokenTree::Group(inner) = token {
                self.scan_macro_visibilities(scope, &trees(inner.stream()));
            } else if is_ident(Some(token), "pub")
                && group(tokens.get(at + 1), Delimiter::Parenthesis).is_some_and(is_restriction)
            {
                let place = range(&tokens[at + 1]);
                let blank = blank(self.slice(scope, place.clone()));
                self.counts.macro_visibilities += 1;
                self.edit(scope, place, blank);
            }
        }
    }

    /// Rewrites that apply at any depth: `cfg(test)`, include paths and `env!`.
    fn scan_nested(&mut self, scope: &Scope, tokens: &[TokenTree]) -> Result<()> {
        let package = self.package_of(scope.module);
        let mut at = 0;
        while at < tokens.len() {
            let name = ident(tokens.get(at));
            let bang = is_punct(tokens.get(at + 1), '!');
            let arguments = match tokens.get(at + 1 + usize::from(bang)) {
                Some(TokenTree::Group(arguments)) => Some(arguments),
                _ => None,
            };
            match (name.as_deref(), arguments) {
                (Some("cfg" | "cfg_attr"), Some(arguments))
                    if arguments.delimiter() == Delimiter::Parenthesis =>
                {
                    let content = trees(arguments.stream());
                    let predicate = if name.as_deref() == Some("cfg") {
                        content.len()
                    } else {
                        end_of_type(&content, 0)
                    };
                    self.scan_predicate(scope, &content[..predicate]);
                    self.scan_nested(scope, &content[predicate..])?;
                    at += 2 + usize::from(bang);
                }
                (Some("include" | "include_str" | "include_bytes"), Some(arguments)) if bang => {
                    let content = trees(arguments.stream());
                    let argument = self.evaluate(scope, &content)?;
                    let path = scope_file(&self.sources[scope.source].origin, &argument);
                    // An included item list has its own copy; it was loaded by the item scan.
                    let copied = self
                        .sources
                        .iter()
                        .rev()
                        .find(|source| {
                            name.as_deref() == Some("include")
                                && source.copy.file_name().is_some_and(|name| {
                                    name.to_string_lossy().starts_with("include_")
                                })
                                && path == source.origin
                        })
                        .map(|source| self.layout.out.join(&source.copy));
                    let path = match copied {
                        Some(path) => path,
                        None => {
                            // A missing file is the compiler's error to report.
                            self.inputs.insert(path.clone());
                            path
                        }
                    };
                    if let (Some(first), Some(last)) = (content.first(), content.last()) {
                        let place = range(first).start..range(last).end;
                        let text = padded(
                            format!("{:?}", path.to_str().ok_or("an include is not UTF-8")?),
                            self.slice(scope, place.clone()),
                        );
                        self.edit(scope, place, text);
                    }
                    at += 3;
                }
                (Some("env"), Some(arguments)) if bang => {
                    let content = trees(arguments.stream());
                    let variable = content.first().and_then(string_literal);
                    let value = match variable.as_deref() {
                        Some("CARGO_MANIFEST_DIR") => {
                            self.directories[package].to_str().map(str::to_owned)
                        }
                        Some("CARGO_PKG_NAME") => {
                            Some(self.layout.packages[package].name.to_owned())
                        }
                        Some("OUT_DIR") => {
                            return Err("OUT_DIR is only known inside an include".into());
                        }
                        _ => None,
                    };
                    if let Some(value) = value {
                        let place = range(&tokens[at]).start..range(&tokens[at + 2]).end;
                        let text = padded(format!("{value:?}"), self.slice(scope, place.clone()));
                        self.edit(scope, place, text);
                    }
                    at += 3;
                }
                (Some("crate"), _) if package > 0 && is_path_separator(tokens, at + 1) => {
                    let text = format!("crate::{}", self.libraries[package - 1]);
                    self.edit(scope, range(&tokens[at]), text);
                    at += 1;
                }
                (Some(library), _)
                    if self.libraries.iter().any(|name| name == library)
                        && !(at > 0 && is_punct(tokens.get(at - 1), ':')) =>
                {
                    let text = format!("crate::{library}");
                    self.edit(scope, range(&tokens[at]), text);
                    at += 1;
                }
                _ => {
                    if let Some(TokenTree::Group(inner)) = tokens.get(at) {
                        self.scan_nested(scope, &trees(inner.stream()))?;
                    }
                    at += 1;
                }
            }
        }
        Ok(())
    }

    /// The library is the primary test build: `test` holds and no shard is left out.
    fn scan_predicate(&mut self, scope: &Scope, tokens: &[TokenTree]) {
        for (at, token) in tokens.iter().enumerate() {
            match token {
                TokenTree::Group(inner) => {
                    self.scan_predicate(scope, &trees(inner.stream()));
                }
                TokenTree::Ident(name) => {
                    let value = is_punct(tokens.get(at + 1), '=');
                    let (truth, last) = match name.to_string().as_str() {
                        "test" | "oteryn_pg_shard_primary" if !value => ("all()", at),
                        "oteryn_pg_shard_secondary" if !value => ("any()", at),
                        "oteryn_dispatch_test_archive" if value => ("any()", at + 2),
                        _ => continue,
                    };
                    if let Some(last) = tokens.get(last) {
                        self.counts.test_cfgs += 1;
                        let place = range(token).start..range(last).end;
                        self.edit(scope, place, truth.to_owned());
                    }
                }
                _ => {}
            }
        }
    }

    /// The value of a path argument: a literal, `env!` or `concat!` of them.
    fn evaluate(&self, scope: &Scope, tokens: &[TokenTree]) -> Result<String> {
        let tokens = match tokens {
            [rest @ .., last] if is_punct(Some(last), ',') => rest,
            all => all,
        };
        if let [literal] = tokens
            && let Some(text) = string_literal(literal)
        {
            return Ok(text);
        }
        if let [name, _, TokenTree::Group(arguments)] = tokens {
            let content = trees(arguments.stream());
            if is_ident(Some(name), "concat") {
                return content
                    .split(|token| is_punct(Some(token), ','))
                    .filter(|part| !part.is_empty())
                    .map(|part| self.evaluate(scope, part))
                    .collect();
            }
            if is_ident(Some(name), "env") {
                let path = match content.first().and_then(string_literal).as_deref() {
                    Some("CARGO_MANIFEST_DIR") => {
                        self.directories[self.package_of(scope.module)].as_path()
                    }
                    Some("OUT_DIR") => {
                        self.layout.packages[self.package_of(scope.module)].generated
                    }
                    _ => return Err("unknown variable in an include path".into()),
                };
                return Ok(path.to_str().ok_or("a path is not UTF-8")?.to_owned());
            }
        }
        Err("an include path is neither a literal, env! nor concat!".into())
    }

    fn scan_module(
        &mut self,
        scope: &Scope,
        tokens: &[TokenTree],
        item: &Item,
        whole: Range<usize>,
    ) -> Result<()> {
        let name = ident(tokens.get(item.body + 1)).ok_or("a module has no name")?;
        let path_attribute = item
            .attributes
            .iter()
            .find(|attribute| attribute.name == "path");
        let explicit = match path_attribute {
            Some(attribute) => Some(
                attribute
                    .arguments
                    .get(1)
                    .and_then(string_literal)
                    .ok_or("a #[path] is not a string")?,
            ),
            None => None,
        };
        let shift = |place: Range<usize>| place.start + scope.base..place.end + scope.base;
        let parent_directory = self.modules[scope.module].directory.clone();
        let last = &tokens[item.tokens.end - 1];
        let (body, directory) = match last {
            TokenTree::Group(content) => {
                let start = content.span_open().byte_range().end;
                let end = content.span_close().byte_range().start;
                let directory = explicit.as_ref().map_or_else(
                    || parent_directory.join(&name),
                    |path| scope.path_base.join(path),
                );
                (Body::Inline(shift(start..end)), directory)
            }
            _ => {
                let path = match &explicit {
                    Some(path) => scope.path_base.join(path),
                    None => {
                        let flat = parent_directory.join(format!("{name}.rs"));
                        if flat.is_file() {
                            flat
                        } else {
                            parent_directory.join(&name).join("mod.rs")
                        }
                    }
                };
                let path = normalize(&path);
                let beside =
                    explicit.is_some() || path.file_name().is_some_and(|file| file == "mod.rs");
                let directory = if beside {
                    path.parent().unwrap_or(Path::new("")).to_owned()
                } else {
                    path.with_extension("")
                };
                (
                    Body::File {
                        path,
                        explicit: beside,
                    },
                    directory,
                )
            }
        };
        let mut attributes = String::new();
        let mut conditions = String::new();
        for attribute in &item.attributes {
            if attribute.name != "path" {
                let text = self.slice(scope, attribute.range.clone());
                writeln!(attributes, "{text}")?;
                if attribute.name == "cfg" {
                    writeln!(conditions, "{text}")?;
                }
            }
        }
        let visibility = if item.body == item.tokens.start {
            String::new()
        } else {
            let place = range(&tokens[item.tokens.start]).start..range(&tokens[item.body - 1]).end;
            format!("{} ", self.slice(scope, place))
        };
        let test_only = is_test_only(&item.attributes);
        let declaration = Declaration {
            source: scope.source,
            whole: shift(whole),
            item: shift(range(&tokens[item.tokens.start]).start..range(last).end),
            attributes,
            conditions,
            visibility,
            path_attribute: path_attribute.map(|attribute| shift(attribute.range.clone())),
            test_only,
            body,
        };
        let held_out = test_only || SCENARIO_MODULES.contains(&name.as_str());
        let module = self.modules.len();
        self.modules.push(Module {
            name: name.clone(),
            parent: Some(scope.module),
            children: BTreeMap::new(),
            held_out,
            directory,
            declaration: Some(declaration),
            macros: Vec::new(),
        });
        if let Some(other) = self.modules[scope.module].children.insert(name, module)
            && !(self.modules[other].held_out || held_out)
        {
            return Err(format!("module {} is declared twice", self.module_path(module)).into());
        }
        if !held_out {
            self.load_module(module, scope.in_hook)?;
        }
        Ok(())
    }

    /// Open a module and scan its body.
    fn load_module(&mut self, module: usize, in_hook: bool) -> Result<()> {
        self.modules[module].held_out = false;
        let declaration = self.modules[module]
            .declaration
            .clone()
            .ok_or("a module has no declaration")?;
        let name = self.modules[module].name.clone();
        self.counts.items += usize::from(declaration.visibility.trim() != "pub");
        // The attributes stay in the copy, so their predicates need the same rewrite.
        let head = declaration.whole.start..declaration.item.start;
        let scope = Scope {
            module,
            source: declaration.source,
            base: head.start,
            path_base: PathBuf::new(),
            in_hook,
        };
        let attributes: TokenStream = self.sources[declaration.source].text[head]
            .parse()
            .map_err(|error| format!("module attributes: {error}"))?;
        self.scan_nested(&scope, &trees(attributes))?;
        if let Some(place) = declaration.path_attribute {
            let text = blank(&self.sources[declaration.source].text[place.clone()]);
            self.sources[declaration.source]
                .edits
                .push(Edit { range: place, text });
        }
        match declaration.body {
            Body::File { path, .. } => {
                let copy = self.module_file(module);
                let text = padded(
                    format!(
                        "#[path = {:?}] pub mod {name};",
                        self.layout
                            .out
                            .join(&copy)
                            .to_str()
                            .ok_or("the output directory is not UTF-8")?
                    ),
                    &self.sources[declaration.source].text[declaration.item.clone()],
                );
                self.sources[declaration.source].edits.push(Edit {
                    range: declaration.item,
                    text,
                });
                self.load_file(module, &path, copy, in_hook)?;
            }
            Body::Inline(body) => {
                let head = declaration.item.start..body.start;
                let text = padded(
                    format!("pub mod {name} {{"),
                    &self.sources[declaration.source].text[head.clone()],
                );
                self.sources[declaration.source]
                    .edits
                    .push(Edit { range: head, text });
                let scope = Scope {
                    module,
                    source: declaration.source,
                    base: body.start,
                    path_base: self.modules[module].directory.clone(),
                    in_hook,
                };
                self.scan_text(&scope, body)?;
            }
        }
        Ok(())
    }

    fn pull_in(&mut self, module: usize, caller: &Path) -> Result<()> {
        if !self.modules[module].held_out {
            return Ok(());
        }
        let path = self.module_path(module);
        if SCENARIO_MODULES.contains(&self.modules[module].name.as_str()) {
            self.refused
                .insert(format!("{} names `{path}`", caller.display()));
            return Ok(());
        }
        let caller = caller
            .strip_prefix(&self.directories[0])
            .unwrap_or(caller)
            .display()
            .to_string();
        self.callers.insert(module, caller);
        self.load_module(module, true)
    }

    /// The test-only module that `path`, written in `module`, leads through.
    fn held_out_module(&self, module: usize, path: &[String]) -> Option<usize> {
        self.follow(module, path, |owner, segment| {
            let child = *self.modules[owner].children.get(segment)?;
            self.modules[child].held_out.then_some(child)
        })
    }

    /// The first hit of `check` over the steps (module, next segment) of `path`.
    fn follow<T>(
        &self,
        module: usize,
        path: &[String],
        check: impl Fn(usize, &str) -> Option<T>,
    ) -> Option<T> {
        let mut segments = path.iter().peekable();
        let mut current = module;
        let mut anchored = false;
        while let Some(segment) = segments.peek() {
            match segment.as_str() {
                "crate" => current = self.roots[self.package_of(module)],
                "self" => {}
                "super" => current = self.modules[current].parent?,
                _ => break,
            }
            anchored = true;
            segments.next();
        }
        if !anchored {
            // A bare first segment may come from an ancestor through `use super::*`.
            let first = segments.peek()?;
            let mut owner = Some(module);
            current = loop {
                let candidate = owner?;
                if self.modules[candidate].children.contains_key(*first) {
                    break candidate;
                }
                owner = self.modules[candidate].parent;
            };
        }
        for segment in segments {
            if let Some(hit) = check(current, segment) {
                return Some(hit);
            }
            current = *self.modules[current].children.get(segment)?;
        }
        None
    }

    /// Index in [`Layout::packages`] of the package that holds `module`.
    fn package_of(&self, module: usize) -> usize {
        let mut current = Some(module);
        while let Some(index) = current {
            if let Some(package) = self.roots.iter().position(|&root| root == index) {
                return package;
            }
            current = self.modules[index].parent;
        }
        0
    }

    fn module_path(&self, module: usize) -> String {
        let mut names = Vec::new();
        let mut current = Some(module);
        while let Some(index) = current {
            if !self.modules[index].name.is_empty() {
                names.push(self.modules[index].name.as_str());
            }
            current = self.modules[index].parent;
        }
        names.reverse();
        names.join("::")
    }

    fn module_file(&self, module: usize) -> PathBuf {
        let path = self.module_path(module);
        if path.is_empty() {
            return PathBuf::from("crate.rs");
        }
        path.split("::").collect::<PathBuf>().with_extension("rs")
    }

    // -----------------------------------------------------------------------------------------
    // Output

    fn emit(mut self) -> Result<Conversion> {
        self.move_items();
        let mirrored = self.mirrored_modules();
        let macro_names: BTreeSet<String> = self
            .modules
            .iter()
            .flat_map(|module| module.macros.iter().map(|(name, _)| name.clone()))
            .collect();
        let bound: BTreeSet<usize> = (0..self.modules.len())
            .filter(|&module| mirrored.contains(&module) && self.is_bound_to_parent(module))
            .collect();
        for index in 0..self.sources.len() {
            let anchors: Vec<Edit> = self.anchors(index).collect();
            self.sources[index].edits.extend(anchors);
            for import in std::mem::take(&mut self.sources[index].imports) {
                let restricted = import.module == usize::MAX;
                // `macro_rules!` macros have no public path; their imports stay inside the crate.
                if (restricted || mirrored.contains(&import.module))
                    && !(import.of_parent && bound.contains(&import.module))
                    && import.names.is_disjoint(&macro_names)
                {
                    self.counts.imports += 1;
                    self.sources[index].edits.push(import.edit);
                }
            }
        }
        let mut files = BTreeMap::new();
        self.emit_mirror(&mirrored, &bound, &mut files)?;
        let hooks = (0..self.modules.len())
            .filter(|&module| {
                !self.modules[module].held_out
                    && self.modules[module]
                        .declaration
                        .as_ref()
                        .is_some_and(|declaration| declaration.test_only)
            })
            .map(|module| {
                let caller = self.callers.get(&module);
                format!(
                    "{} | {}",
                    self.module_path(module),
                    caller.map_or("part of a hook", String::as_str)
                )
            })
            .collect();
        let scenarios = (0..self.modules.len())
            .filter(|&module| self.modules[module].held_out)
            .map(|module| self.module_path(module))
            .collect();
        let moved_items = self
            .test_items
            .iter()
            .filter(|item| item.is_mirrored())
            .map(|item| {
                format!(
                    "{} | {} | {}",
                    self.module_path(item.module),
                    if item.is_test {
                        "test"
                    } else {
                        "names a scenario"
                    },
                    item.label
                )
            })
            .collect();
        let foreign_globs = self.foreign_globs();
        self.blank_moved();
        let mut roots = vec![PathBuf::from(LIBRARY_ROOT)];
        for &root in self.roots.iter().skip(1) {
            roots.push(self.module_file(root));
        }
        for source in &mut self.sources {
            let text = apply(&source.text, 0..source.text.len(), &mut source.edits)
                .map_err(|error| format!("{}: {error}", source.origin.display()))?;
            if text.lines().count() != source.text.lines().count() {
                return Err(format!("{}: the copy moved lines", source.origin.display()).into());
            }
            let text = if roots.contains(&source.copy) {
                let mut text = without_inner_attributes(&text)?;
                if source.copy == Path::new(LIBRARY_ROOT) {
                    for (library, copy) in self.libraries.iter().zip(roots.iter().skip(1)) {
                        writeln!(
                            text,
                            "#[path = {:?}] pub mod {library};",
                            self.layout.out.join(copy)
                        )?;
                    }
                }
                text
            } else {
                text
            };
            if files.insert(source.copy.clone(), text).is_some() {
                return Err(format!("{} is written twice", source.copy.display()).into());
            }
        }
        Ok(Conversion {
            files,
            inputs: self.inputs,
            scenarios,
            hooks,
            moved_items,
            foreign_globs,
            counts: self.counts,
        })
    }

    fn move_items(&mut self) {
        // An import of a moved import moves as well, so repeat until nothing more leaves.
        let mut names: BTreeSet<(usize, String)> = BTreeSet::new();
        loop {
            let mut hits = Vec::new();
            for (index, item) in self.test_items.iter().enumerate() {
                for (at, leaf) in item.leaves.iter().enumerate() {
                    if !leaf.moved && self.leads_out(item.module, &leaf.path, &names) {
                        hits.push((index, at));
                    }
                }
            }
            if hits.is_empty() {
                break;
            }
            for (index, at) in hits {
                let item = &mut self.test_items[index];
                item.leaves[at].moved = true;
                names.insert((item.module, item.leaves[at].name.clone()));
            }
        }
        for index in 0..self.test_items.len() {
            let item = &self.test_items[index];
            let moved = if item.leaves.is_empty() {
                item.is_test
                    || (!item.is_impl
                        && item
                            .paths
                            .iter()
                            .any(|path| self.leads_out(item.module, path, &names)))
            } else {
                item.leaves.iter().all(|leaf| leaf.moved)
            };
            self.test_items[index].moved = moved;
        }
    }

    /// Whether `path` leads through a test-only module or through an import that moved.
    fn leads_out(&self, module: usize, path: &[String], names: &BTreeSet<(usize, String)>) -> bool {
        self.held_out_module(module, path).is_some()
            || self
                .follow(module, path, |owner, segment| {
                    names.contains(&(owner, segment.to_owned())).then_some(())
                })
                .is_some()
    }

    /// The parent of `module`, if the module has `use super::*`.
    fn parent_glob(&self, module: usize) -> Option<usize> {
        self.uses
            .contains(&(module, PARENT_GLOB.map(str::to_owned).to_vec()))
            .then_some(self.modules[module].parent)
            .flatten()
    }

    /// The module that `path`, written in `module`, names.
    fn named_module(&self, module: usize, path: &[String]) -> Option<usize> {
        let mut path = path.to_vec();
        path.retain(|segment| segment != "self");
        // One more step, so that the walk reports where it stands after the last one.
        path.push(String::new());
        self.follow(module, &path, |owner, segment| {
            segment.is_empty().then_some(owner)
        })
    }

    /// The mirrored modules that `module` names by an import of its own or by `use super::*`.
    ///
    /// In the library these names lead to modules without tests, so the mirror names its own.
    fn seen_mirrors(&self, module: usize, mirrored: &BTreeSet<usize>) -> BTreeMap<&str, usize> {
        let mut seen: BTreeMap<&str, Option<usize>> = BTreeMap::new();
        let mut level = Some(module);
        while let Some(current) = level {
            for (name, &child) in &self.modules[current].children {
                // The mirror spells out the children of `module` itself.
                seen.entry(name)
                    .or_insert((current != module).then_some(child));
            }
            for (_, name, path) in self
                .names
                .range((current, String::new(), Vec::new())..(current + 1, String::new(), vec![]))
            {
                seen.entry(name)
                    .or_insert_with(|| self.named_module(current, path));
            }
            level = self.parent_glob(current);
        }
        seen.into_iter()
            .filter_map(|(name, target)| Some((name, target?)))
            .filter(|(_, target)| {
                *target != 0 && mirrored.contains(target) && !self.modules[*target].held_out
            })
            .collect()
    }

    /// Whether the parent imports a name from `module` that also is a module further up.
    ///
    /// The parent then takes the name from `module` in every namespace. With an open
    /// `use super::*` in `module` the module of that name would come back through the parent
    /// itself, a cycle that rustc cannot resolve. Such a glob stays private, as written, and the
    /// mirror has one of its own.
    fn is_bound_to_parent(&self, module: usize) -> bool {
        let Some(parent) = self.modules[module].parent else {
            return false;
        };
        self.uses
            .range((parent, Vec::new())..(parent + 1, Vec::new()))
            .filter_map(|(_, path)| {
                let path = match path.as_slice() {
                    [first, rest @ ..] if first == "self" => rest,
                    all => all,
                };
                match path {
                    [child, name] if *child == self.modules[module].name => Some(name),
                    _ => None,
                }
            })
            .filter(|name| !self.modules[module].children.contains_key(*name))
            .any(|name| {
                let mut current = parent;
                while let Some(owner) = self.parent_glob(current) {
                    if self.modules[owner].children.contains_key(name) {
                        return true;
                    }
                    current = owner;
                }
                false
            })
    }

    /// Modules that the mirror spells out: every ancestor of something that stayed out.
    fn mirrored_modules(&self) -> BTreeSet<usize> {
        let mut mirrored = BTreeSet::from([0]);
        let owners = self
            .modules
            .iter()
            .filter(|module| module.held_out)
            .filter_map(|module| module.parent)
            .filter(|&module| self.package_of(module) == 0)
            .chain(
                self.test_items
                    .iter()
                    .filter(|item| item.is_mirrored() && self.package_of(item.module) == 0)
                    .map(|item| item.module),
            );
        for owner in owners {
            let mut current = Some(owner);
            while let Some(module) = current {
                if !mirrored.insert(module) && module != owner {
                    break;
                }
                current = self.modules[module].parent;
            }
        }
        mirrored
    }

    fn foreign_globs(&self) -> Vec<String> {
        self.globs
            .iter()
            .filter(|(module, path, _)| {
                let base = &path[..path.len() - 1];
                let anchored = base
                    .iter()
                    .all(|segment| segment == "super" || segment == "self");
                let in_crate = base.first().is_some_and(|first| {
                    matches!(first.as_str(), "crate" | "super" | "self")
                        || self.modules[*module].children.contains_key(first)
                });
                in_crate && !anchored
            })
            .map(|(module, _, text)| format!("{} | {text}", self.module_path(*module)))
            .collect()
    }

    fn blank_moved(&mut self) {
        let mut places: Vec<(usize, Range<usize>)> = self
            .test_items
            .iter()
            .filter(|item| item.moved)
            .map(|item| (item.source, item.whole.clone()))
            .collect();
        places.extend(
            self.test_items
                .iter()
                .filter(|item| !item.moved)
                .flat_map(|item| item.leaves.iter().map(|leaf| (item.source, leaf)))
                .filter(|(_, leaf)| leaf.moved)
                .filter_map(|(source, leaf)| Some((source, leaf.place.clone()?))),
        );
        places.extend(
            self.modules
                .iter()
                .filter(|module| module.held_out)
                .filter_map(|module| module.declaration.as_ref())
                .map(|declaration| (declaration.source, declaration.whole.clone())),
        );
        for (source, place) in places {
            let source = &mut self.sources[source];
            source
                .edits
                .retain(|edit| edit.range.end < place.start || edit.range.start >= place.end);
            let text = blank(&source.text[place.clone()]);
            source.edits.push(Edit { range: place, text });
        }
    }

    fn emit_mirror(
        &self,
        mirrored: &BTreeSet<usize>,
        bound: &BTreeSet<usize>,
        files: &mut BTreeMap<PathBuf, String>,
    ) -> Result<()> {
        let mut text = String::from("// Generated by the dispatch-open build script.\n");
        self.emit_mirror_module(0, mirrored, bound, &mut text, files)?;
        files.insert(PathBuf::from(MIRROR_ROOT), text);
        Ok(())
    }

    fn emit_mirror_module(
        &self,
        module: usize,
        mirrored: &BTreeSet<usize>,
        bound: &BTreeSet<usize>,
        text: &mut String,
        files: &mut BTreeMap<PathBuf, String>,
    ) -> Result<()> {
        let path = self.module_path(module);
        let separator = if path.is_empty() { "" } else { "::" };
        writeln!(
            text,
            "#[allow(unused_imports)]\npub use {}{separator}{path}::*;",
            self.layout.library
        )?;
        if bound.contains(&module) {
            writeln!(text, "#[allow(unused_imports)]\npub use super::*;")?;
        }
        let mut seen: BTreeMap<&str, Vec<String>> = BTreeMap::new();
        for (name, target) in self.seen_mirrors(module, mirrored) {
            let conditions = match &self.modules[target].declaration {
                Some(declaration) => declaration.conditions.as_str(),
                None => "",
            };
            let path = self.module_path(target);
            seen.entry(conditions)
                .or_default()
                .push(if self.modules[target].name == name {
                    path
                } else {
                    format!("{path} as {name}")
                });
        }
        for (conditions, paths) in seen {
            writeln!(
                text,
                "{conditions}#[allow(unused_imports)]\nuse crate::{{{}}};",
                paths.join(", ")
            )?;
        }
        // A `macro_rules!` macro reaches the child modules by its text, which stops at the crate.
        for (_, definition) in &self.modules[module].macros {
            writeln!(text, "#[allow(unused_macros)]\n{definition}")?;
        }
        for item in self
            .test_items
            .iter()
            .filter(|item| item.is_mirrored() && item.module == module)
        {
            writeln!(text, "{}", self.relocated(item.source, item.whole.clone())?)?;
        }
        for (index, child) in self.modules.iter().enumerate() {
            if child.parent != Some(module) {
                continue;
            }
            if self.package_of(index) != 0 {
                continue;
            }
            if child.held_out {
                self.emit_mount(index, text, files)?;
            } else if mirrored.contains(&index) {
                // The directory lets a child without `#[path]` keep its own child directory.
                if let Some(declaration) = &child.declaration {
                    text.push_str(&declaration.conditions);
                }
                writeln!(
                    text,
                    "#[path = {:?}]\npub mod {} {{",
                    child.directory, child.name
                )?;
                self.emit_mirror_module(index, mirrored, bound, text, files)?;
                writeln!(text, "}}")?;
            }
        }
        Ok(())
    }

    fn emit_mount(
        &self,
        module: usize,
        text: &mut String,
        files: &mut BTreeMap<PathBuf, String>,
    ) -> Result<()> {
        let Some(declaration) = &self.modules[module].declaration else {
            return Err("a held-out module has no declaration".into());
        };
        let name = &self.modules[module].name;
        text.push_str(&declaration.attributes);
        match &declaration.body {
            Body::File { path, explicit } => {
                // Without `#[path]` rustc finds the file through the directory of the parent, and
                // the children of the file one level below, as in the original.
                if *explicit || self.modules[module].parent == Some(0) {
                    writeln!(text, "#[path = {path:?}]")?;
                }
                writeln!(text, "{}mod {name};", declaration.visibility)?;
            }
            Body::Inline(body) => {
                let copy = Path::new("mirror").join(self.module_file(module));
                let source = &self.sources[declaration.source].text;
                if has_file_module(&trees(source[body.clone()].parse()?)) {
                    // Its files are found through the directory of the inline module.
                    writeln!(
                        text,
                        "#[path = {:?}]\n{}mod {name} {{{}}}",
                        self.modules[module].directory,
                        declaration.visibility,
                        self.relocated(declaration.source, body.clone())?
                    )?;
                    return Ok(());
                }
                let lines = source[..body.start].matches('\n').count();
                let mut content = "\n".repeat(lines);
                content.push_str(&self.relocated(declaration.source, body.clone())?);
                content.push('\n');
                writeln!(
                    text,
                    "#[path = {:?}]\n{}mod {name};",
                    self.layout.out.join(&copy),
                    declaration.visibility
                )?;
                if files.insert(copy.clone(), content).is_some() {
                    return Err(format!("{} is written twice", copy.display()).into());
                }
            }
        }
        Ok(())
    }

    /// Text that leaves its file: only paths relative to that file or to its module change.
    fn relocated(&self, source: usize, place: Range<usize>) -> Result<String> {
        let origin = &self.sources[source].origin;
        let text = &self.sources[source].text[place.clone()];
        let stream: TokenStream = text
            .parse()
            .map_err(|error| format!("{}: {error}", origin.display()))?;
        let mut edits = Vec::new();
        relocate_includes(&trees(stream), origin, &mut edits)
            .map_err(|error| format!("{}: {error}", origin.display()))?;
        edits.extend(
            self.anchors(source)
                .filter(|edit| place.contains(&edit.range.start))
                .map(|edit| Edit {
                    range: edit.range.start - place.start..edit.range.end - place.start,
                    text: edit.text,
                }),
        );
        apply(text, 0..text.len(), &mut edits)
    }
}

fn relocate_includes(tokens: &[TokenTree], origin: &Path, edits: &mut Vec<Edit>) -> Result<()> {
    for (at, token) in tokens.iter().enumerate() {
        if matches!(
            ident(Some(token)).as_deref(),
            Some("include" | "include_str" | "include_bytes")
        ) && is_punct(tokens.get(at + 1), '!')
            && let Some(TokenTree::Group(arguments)) = tokens.get(at + 2)
            && let Some(first) = trees(arguments.stream()).first()
            && let Some(path) = string_literal(first)
        {
            edits.push(Edit {
                range: range(first),
                text: format!("{:?}", scope_file(origin, &path)),
            });
        }
        if let TokenTree::Group(inner) = token {
            relocate_includes(&trees(inner.stream()), origin, edits)?;
        }
    }
    Ok(())
}

fn has_file_module(tokens: &[TokenTree]) -> bool {
    tokens.iter().enumerate().any(|(at, token)| match token {
        TokenTree::Group(inner) => has_file_module(&trees(inner.stream())),
        _ => {
            is_ident(Some(token), "mod")
                && ident(tokens.get(at + 1)).is_some()
                && is_punct(tokens.get(at + 2), ';')
        }
    })
}

fn scope_file(origin: &Path, argument: &str) -> PathBuf {
    normalize(&origin.parent().unwrap_or(Path::new("")).join(argument))
}

/// Resolve `..` lexically, as the source tree holds no links between modules.
fn normalize(path: &Path) -> PathBuf {
    let mut clean = PathBuf::new();
    for part in path.components() {
        match part {
            std::path::Component::ParentDir => {
                clean.pop();
            }
            std::path::Component::CurDir => {}
            other => clean.push(other),
        }
    }
    clean
}

/// Start of the declaration that holds the `static` at `at` in a `thread_local!` list.
fn statement_start(tokens: &[TokenTree], at: usize) -> usize {
    (0..at)
        .rev()
        .take_while(|&index| {
            is_ident(tokens.get(index), "pub")
                || group(tokens.get(index), Delimiter::Parenthesis).is_some_and(is_restriction)
        })
        .last()
        .unwrap_or(at)
}

fn visibility_edit(tokens: &[TokenTree], start: usize, body: usize) -> Option<Edit> {
    match body - start {
        0 => {
            let at = range(tokens.get(start)?).start;
            Some(Edit {
                range: at..at,
                text: "pub ".to_owned(),
            })
        }
        2 => {
            let at = range(tokens.get(start)?).end..range(tokens.get(start + 1)?).end;
            Some(Edit {
                range: at,
                text: String::new(),
            })
        }
        _ => None,
    }
}

fn blank(text: &str) -> String {
    text.chars().filter(|&c| c == '\n').collect()
}

/// `text` followed by the line breaks of what it replaces.
fn padded(mut text: String, replaced: &str) -> String {
    text.push_str(&blank(replaced));
    text
}

fn apply(text: &str, part: Range<usize>, edits: &mut [Edit]) -> Result<String> {
    edits.sort_by_key(|edit| (edit.range.start, edit.range.end));
    let mut output = String::with_capacity(part.len() + part.len() / 8);
    let mut at = part.start;
    for edit in edits.iter() {
        if edit.range.end <= at && edit.range.start < at {
            // Inside text that is already replaced.
            continue;
        }
        if edit.range.start < at {
            return Err(format!("overlapping edits at byte {}", edit.range.start).into());
        }
        output.push_str(&text[at..edit.range.start]);
        output.push_str(&edit.text);
        at = edit.range.end;
    }
    output.push_str(&text[at..part.end]);
    Ok(output)
}

/// The library root is `include!`d, where inner attributes and inner docs are not allowed.
fn without_inner_attributes(text: &str) -> Result<String> {
    let tokens = trees(text.parse()?);
    let mut edits = Vec::new();
    for at in 0..tokens.len() {
        if is_punct(tokens.get(at), '#')
            && is_punct(tokens.get(at + 1), '!')
            && let Some(attribute) = tokens.get(at + 2)
        {
            let place = range(&tokens[at]).start..range(attribute).end;
            let text = blank(&text[place.clone()]);
            edits.push(Edit { range: place, text });
        }
    }
    apply(text, 0..text.len(), &mut edits)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A directory with sources that removes itself.
    struct Tree(PathBuf);

    impl Tree {
        fn new(name: &str, files: &[(&str, &str)]) -> Result<Self> {
            let root = std::env::temp_dir().join(format!("convert-{}-{name}", std::process::id()));
            for (path, text) in files {
                let path = root.join(path);
                std::fs::create_dir_all(path.parent().ok_or("a file has a parent")?)?;
                std::fs::write(path, text)?;
            }
            Ok(Self(root.canonicalize()?))
        }

        fn convert_all(&self, names: &[&str], extensions: &[&str]) -> Result<Conversion> {
            let directories: Vec<PathBuf> = names.iter().map(|name| self.0.join(name)).collect();
            let packages: Vec<Package<'_>> = names
                .iter()
                .zip(&directories)
                .map(|(name, directory)| Package {
                    name,
                    directory,
                    generated: directory,
                })
                .collect();
            convert(&Layout {
                packages: &packages,
                out: Path::new("/out"),
                library: "open",
                extensions,
            })
        }

        fn convert(&self) -> Result<Conversion> {
            self.convert_all(&["app"], &[])
        }
    }

    impl Drop for Tree {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn text<'a>(conversion: &'a Conversion, path: &str) -> Result<&'a str> {
        conversion
            .files
            .get(Path::new(path))
            .map(String::as_str)
            .ok_or_else(|| format!("{path} is not in {:?}", conversion.files.keys()).into())
    }

    /// The copy of a library that is one file.
    fn library(name: &str, source: &str) -> Result<String> {
        let tree = Tree::new(name, &[("app/src/lib.rs", source)])?;
        Ok(text(&tree.convert()?, LIBRARY_ROOT)?.to_owned())
    }

    #[test]
    fn items_methods_and_fields_become_public() -> Result<()> {
        let source = "\
/// Kept.
struct Named<T: Into<u8>> where T: Copy { a: Vec<(u8, u8)>, pub(crate) b: u8, #[cfg(any())] pub c: T }
pub(super) struct Tuple(u8, pub(in crate::x) fn(u8) -> u8, pub (u8, u8));
enum Kind { One { field: u8 }, Two(u8) }
const LIMIT: u8 = { struct Inner; 1 };
pub(crate) async unsafe fn run() { fn nested() {} let value = 1; }
impl<T> Named<T> { const A: u8 = 1; fn read(&self) {} pub(super) async fn write(&self) {} }
impl<F: for<'a> Fn(&'a u8)> Holder<F> { fn call(&self) {} }
";
        let expected = "\
/// Kept.
pub struct Named<T: Into<u8>> where T: Copy { pub a: Vec<(u8, u8)>, pub b: u8, #[cfg(any())] pub c: T }
pub struct Tuple(pub u8, pub fn(u8) -> u8, pub (u8, u8));
pub enum Kind { One { field: u8 }, Two(u8) }
pub const LIMIT: u8 = { struct Inner; 1 };
pub async unsafe fn run() { fn nested() {} let value = 1; }
impl<T> Named<T> { pub const A: u8 = 1; pub fn read(&self) {} pub async fn write(&self) {} }
impl<F: for<'a> Fn(&'a u8)> Holder<F> { pub fn call(&self) {} }
";
        assert_eq!(library("items", source)?, expected);
        Ok(())
    }

    #[test]
    fn trait_members_stay_as_written() -> Result<()> {
        let source = "\
pub trait Read { type Out; fn read(&self); }
impl<T> Read for T where T: Copy { type Out = u8; fn read(&self) {} }
impl From<Pair<u8>> for (u8, u8) { fn from(_: Pair<u8>) -> Self { (1, 1) } }
";
        assert_eq!(library("traits", source)?, source);
        Ok(())
    }

    #[test]
    fn test_predicates_hold_at_every_depth() -> Result<()> {
        let source = "\
#[cfg(test)]
fn hook() {}
#[cfg(not(any(test, feature = \"test\")))]
fn product() {}
#[cfg_attr(test, derive(Debug))]
pub struct State { #[cfg(all(test, not(oteryn_pg_shard_secondary)))] pub seen: u8 }
pub fn run() {
    #[cfg(test)]
    hook();
    if cfg!(test) || cfg!(oteryn_dispatch_test_archive = \"common\") {}
}
";
        let expected = "\
#[cfg(all())]
pub fn hook() {}
#[cfg(not(any(all(), feature = \"test\")))]
pub fn product() {}
#[cfg_attr(all(), derive(Debug))]
pub struct State { #[cfg(all(all(), not(any())))] pub seen: u8 }
pub fn run() {
    #[cfg(all())]
    hook();
    if cfg!(all()) || cfg!(any()) {}
}
";
        assert_eq!(library("predicates", source)?, expected);
        Ok(())
    }

    #[test]
    fn paths_keep_the_original_package_and_file() -> Result<()> {
        let tree = Tree::new(
            "paths",
            &[
                (
                    "app/src/lib.rs",
                    "const A: &str = include_str!(\"../data/a.txt\");\n\
                     const B: &str = concat!(env!(\"CARGO_MANIFEST_DIR\"), \"/b\");\n\
                     const C: &str = env!(\"OTHER\");\n\
                     include!(concat!(env!(\"OUT_DIR\"), \"/made.rs\"));\n\
                     #[path = \"elsewhere/other.rs\"]\nmod renamed;\n",
                ),
                ("app/made.rs", "fn made() {}\n"),
                ("app/src/elsewhere/other.rs", "mod child;\n"),
                ("app/src/elsewhere/child.rs", "fn deep() {}\n"),
            ],
        )?;
        let conversion = tree.convert()?;
        let app = tree.0.join("app").display().to_string();
        let library = text(&conversion, LIBRARY_ROOT)?;
        assert!(library.contains(&format!("include_str!(\"{app}/data/a.txt\")")));
        assert!(library.contains(&format!("concat!(\"{app}\", \"/b\")")));
        assert!(library.contains("env!(\"OTHER\")"));
        assert!(library.contains("include!(\"/out/crate/include_1_made.rs\")"));
        assert_eq!(
            text(&conversion, "crate/include_1_made.rs")?,
            "pub fn made() {}\n"
        );
        assert!(library.contains("#[path = \"/out/renamed.rs\"] pub mod renamed;"));
        assert!(text(&conversion, "renamed.rs")?.contains("\"/out/renamed/child.rs\""));
        assert_eq!(text(&conversion, "renamed/child.rs")?, "pub fn deep() {}\n");
        assert!(conversion.inputs.contains(&tree.0.join("app/data/a.txt")));
        Ok(())
    }

    #[test]
    fn macros_open_restrictions_and_keep_private_imports() -> Result<()> {
        let source = "\
macro_rules! make { ($v:vis $name:ident) => { pub(super) fn $name() {} $v struct Made; } }
use make;
use std::fmt::Debug;
thread_local! { static SEEN: u8 = const { 1 }; pub(crate) static LAST: u8 = 2; }
make!(pub(crate) one);
#[test]
fn case() {}
";
        let expected = "\
macro_rules! make { ($v:vis $name:ident) => { pub fn $name() {} $v struct Made; } }
use make;
pub use std::fmt::Debug;
thread_local! { pub static SEEN: u8 = const { 1 }; pub static LAST: u8 = 2; }
make!(pub one);


";
        let tree = Tree::new("macros", &[("app/src/lib.rs", source)])?;
        let conversion = tree.convert()?;
        assert_eq!(text(&conversion, LIBRARY_ROOT)?, expected);
        // Child modules in the test crate still find the macro by its text.
        assert!(text(&conversion, MIRROR_ROOT)?.contains("macro_rules! make {"));
        Ok(())
    }

    #[test]
    fn a_static_lifetime_in_a_macro_is_no_declaration() -> Result<()> {
        let source = "\
thread_local! { static STAGE: Cell<&'static str> = const { Cell::new(\"\") }; }
tokio::task_local! { static A: (u8, u8); pub(super) static B: Cell<&'static str>; }
";
        let expected = "\
thread_local! { pub static STAGE: Cell<&'static str> = const { Cell::new(\"\") }; }
tokio::task_local! { pub static A: (u8, u8); pub static B: Cell<&'static str>; }
";
        assert_eq!(library("lifetimes", source)?, expected);
        Ok(())
    }

    #[test]
    fn imports_of_a_child_module_start_at_self() -> Result<()> {
        let source = "\
use plan::{Aim, aim};
pub use {plan::point, std::fmt};
use std::io;
mod plan { pub fn aim() {} }
";
        let expected = "\
pub use self::plan::{Aim, aim};
pub use {self::plan::point, std::fmt};
pub use std::io;
pub mod plan { pub fn aim() {} }
";
        assert_eq!(library("anchors", source)?, expected);
        Ok(())
    }

    #[test]
    fn a_mixed_import_leaves_the_library_only_in_part() -> Result<()> {
        let source = "\
mod serve {
#[cfg(test)]
mod cases { pub fn capacity() {} }
#[cfg(test)]
pub(super) use cases::capacity as room;
#[cfg(test)]
pub(super) fn routed() {}
}
#[cfg(test)]
use serve::{
    cases, room,
    routed,
};
#[cfg(test)]
fn step() { routed() }
";
        let expected = "\
pub mod serve {




#[cfg(all())]
pub fn routed() {}
}
#[cfg(all())]
pub use self::serve::{
    \x20
    routed,
};
#[cfg(all())]
pub fn step() { routed() }
";
        let tree = Tree::new("mixed", &[("app/src/lib.rs", source)])?;
        let conversion = tree.convert()?;
        assert_eq!(text(&conversion, LIBRARY_ROOT)?, expected);
        let mirror = text(&conversion, MIRROR_ROOT)?;
        assert!(mirror.contains("pub(super) use self::cases::capacity as room;"));
        assert!(mirror.contains("use self::serve::{\n    cases, room,\n    routed,\n};"));
        Ok(())
    }

    #[test]
    fn a_glob_that_would_close_an_import_cycle_stays_private() -> Result<()> {
        let source = "\
mod result {}
mod hireling {
    use super::*;
    use reply::result;
    use step::park;
    mod reply { use super::*; fn result() {} #[test] fn case() {} }
    mod step { use super::*; fn park() {} #[test] fn case() {} }
}
";
        let tree = Tree::new("cycle", &[("app/src/lib.rs", source)])?;
        let conversion = tree.convert()?;
        let library = text(&conversion, LIBRARY_ROOT)?;
        assert!(library.contains("pub mod reply { use super::*; pub fn result() {}"));
        assert!(library.contains("pub mod step { pub use super::*; pub fn park() {}"));
        let mirror = text(&conversion, MIRROR_ROOT)?;
        assert!(mirror.contains(
            "pub use open::hireling::reply::*;\n#[allow(unused_imports)]\npub use super::*;"
        ));
        assert_eq!(mirror.matches("pub use super::*;").count(), 1);
        Ok(())
    }

    #[test]
    fn a_test_sees_the_tests_of_the_modules_its_parent_names() -> Result<()> {
        let source = "\
mod attack {
    #[cfg(unix)]
    mod charm { #[cfg(test)] mod tests { pub fn outcome() {} } }
    mod plain { fn quiet() {} }
    mod other { #[test] fn case() {} }
    mod drain {
        use super::*;
        use crate::{other, other::{self as elsewhere}};
        #[cfg(test)]
        mod tests { use super::charm::tests::outcome; }
    }
}
mod other { mod tests { #[test] fn case() {} } }
";
        let tree = Tree::new("siblings", &[("app/src/lib.rs", source)])?;
        let conversion = tree.convert()?;
        let mirror = text(&conversion, MIRROR_ROOT)?;
        for expected in [
            "#[cfg(unix)]\n#[allow(unused_imports)]\nuse crate::{attack::charm};",
            "\nuse crate::{attack::drain, other as elsewhere, other};",
        ] {
            assert!(mirror.contains(expected), "{expected} not in {mirror}");
        }
        // It has no tests, so the glob of the library is enough.
        assert!(!mirror.contains("plain"));
        Ok(())
    }

    const HOOKED: &str = "\
mod store;
mod plain { use crate::store::Row; pub fn read() {} }
";
    const STORE: &str = "\
use std::fmt::Debug;
pub struct Row;
#[cfg(test)]
#[path = \"store_hooks.rs\"]
mod hooks;
#[cfg(test)]
mod extension;
#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
mod tests {
    use super::*;
    const F: &str = include_str!(\"f.txt\");
}
#[cfg(test)]
#[path = \"store_postgres_tests.rs\"]
mod postgres_tests;
#[cfg(test)]
pub(crate) use postgres_tests::fixture;
#[cfg(test)]
#[test]
fn case() { postgres_tests::fixture(); }
pub fn run() {
    #[cfg(test)]
    hooks::seen();
}
";

    fn hooked(name: &str, store: &str) -> Result<Tree> {
        Tree::new(
            name,
            &[
                ("app/src/lib.rs", HOOKED),
                ("app/src/store.rs", store),
                ("app/src/store_hooks.rs", "pub(super) fn seen() {}\n"),
                (
                    "app/src/store/extension.rs",
                    "impl super::Row { fn id(&self) {} }\n",
                ),
                ("app/src/store_postgres_tests.rs", "pub fn fixture() {}\n"),
            ],
        )
    }

    #[test]
    fn named_hooks_enter_the_library_and_tests_move_to_the_mirror() -> Result<()> {
        let tree = hooked("hooks", STORE)?;
        let conversion = tree.convert_all(&["app"], &["store::extension"])?;
        let source = tree.0.join("app/src").display().to_string();
        let store = text(&conversion, "store.rs")?;
        assert_eq!(store.lines().count(), STORE.lines().count());
        for absent in ["tests", "fixture", "case"] {
            assert!(!store.contains(absent), "{absent} in {store}");
        }
        // A module with test descendants opens its private imports; another keeps them.
        assert!(store.starts_with("pub use std::fmt::Debug;\n"));
        assert!(
            text(&conversion, LIBRARY_ROOT)?.contains("pub mod plain { use crate::store::Row;")
        );
        assert!(store.contains("#[path = \"/out/store/hooks.rs\"] pub mod hooks;"));
        assert_eq!(text(&conversion, "store/hooks.rs")?, "pub fn seen() {}\n");
        assert_eq!(
            text(&conversion, "store/extension.rs")?,
            "impl super::Row { pub fn id(&self) {} }\n"
        );
        assert_eq!(conversion.hooks.len(), 2);

        let mirror = text(&conversion, MIRROR_ROOT)?;
        for expected in [
            "pub use open::*;".to_owned(),
            format!("#[path = \"{source}/store\"]\npub mod store {{"),
            "pub use open::store::*;".to_owned(),
            format!("#[path = \"{source}/store_postgres_tests.rs\"]\nmod postgres_tests;"),
            "pub(crate) use self::postgres_tests::fixture;".to_owned(),
            "fn case() { postgres_tests::fixture(); }".to_owned(),
            "#[cfg(all(test, not(oteryn_pg_shard_secondary)))]\n\
             #[path = \"/out/mirror/store/tests.rs\"]\nmod tests;"
                .to_owned(),
        ] {
            assert!(mirror.contains(&expected), "{expected} not in {mirror}");
        }
        assert!(!mirror.contains("mod hooks") && !mirror.contains("mod plain"));
        // The extracted module keeps its line numbers and its fixture path.
        let tests = text(&conversion, "mirror/store/tests.rs")?;
        assert_eq!(tests.lines().nth(9), Some("    use super::*;"));
        assert!(tests.contains(&format!("include_str!(\"{source}/f.txt\")")));
        // An edited scenario must not rebuild the library.
        let watched = |file: &str| conversion.inputs.contains(&tree.0.join(file));
        assert!(watched("app/src/store_hooks.rs"));
        assert!(!watched("app/src/store_postgres_tests.rs"));
        Ok(())
    }

    #[test]
    fn product_code_cannot_name_a_scenario() -> Result<()> {
        let store = STORE.replace("hooks::seen()", "postgres_tests::fixture()");
        let error = hooked("refused", &store)?
            .convert()
            .err()
            .ok_or("the hook was accepted")?
            .to_string();
        assert!(
            error.contains("store.rs names `store::postgres_tests`"),
            "{error}"
        );
        Ok(())
    }

    #[test]
    fn an_extension_must_be_a_test_only_module() -> Result<()> {
        let tree = hooked("extension", STORE)?;
        for name in ["store", "store::missing"] {
            assert!(tree.convert_all(&["app"], &[name]).is_err(), "{name}");
        }
        Ok(())
    }

    #[test]
    fn a_second_package_becomes_a_module_with_its_own_crate_root() -> Result<()> {
        let tree = Tree::new(
            "packages",
            &[
                (
                    "app/src/lib.rs",
                    "//! Root docs.\npub mod transport { use split_store::row::Row; pub use split_store as store; }\n",
                ),
                (
                    "split-store/src/lib.rs",
                    "pub mod row;\n#[cfg(test)]\nmod tests { use super::*; }\n",
                ),
                (
                    "split-store/src/row.rs",
                    "use crate::limit;\npub struct Row { at: crate::Place }\n\
                     #[cfg(test)]\npub(crate) fn hook() -> &'static str { env!(\"CARGO_PKG_NAME\") }\n",
                ),
            ],
        )?;
        let conversion = tree.convert_all(&["app", "split-store"], &[])?;
        let library = text(&conversion, LIBRARY_ROOT)?;
        assert!(library.starts_with("\npub mod transport { use crate::split_store::row::Row;"));
        assert!(library.contains("pub use crate::split_store as store;"));
        assert!(library.ends_with("#[path = \"/out/split_store.rs\"] pub mod split_store;\n"));
        assert_eq!(
            text(&conversion, "split_store/row.rs")?,
            "use crate::split_store::limit;\npub struct Row { pub at: crate::split_store::Place }\n\
             #[cfg(all())]\npub fn hook() -> &'static str { \"split-store\" }\n"
        );
        assert!(!text(&conversion, "split_store.rs")?.contains("tests"));
        assert!(!text(&conversion, MIRROR_ROOT)?.contains("mod split_store"));
        Ok(())
    }
}
