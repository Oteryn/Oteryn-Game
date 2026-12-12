use super::Site;
use proc_macro2::{TokenStream, TokenTree};
use std::borrow::Cow;
use std::collections::BTreeSet;
use std::fs;
use std::path::Path;
use std::process::Command;
use syn::visit::{self, Visit};

#[derive(Debug)]
pub(super) struct Token<'a> {
    pub text: &'a str,
    pub line: usize,
}

impl Token<'_> {
    pub fn is(&self, value: &str) -> bool {
        self.text.eq_ignore_ascii_case(value)
    }
}

pub(super) fn tokens(mut input: &str, mut line: usize) -> Vec<Token<'_>> {
    let mut result = Vec::new();
    while !input.is_empty() {
        let bytes = input.as_bytes();
        let (len, keep) = match bytes {
            [first, ..] if first.is_ascii_whitespace() => (1, false),
            [b'-', b'-', ..] => (input.find('\n').unwrap_or(input.len()), false),
            [b'/', b'*', ..] => {
                let mut depth = 1;
                let mut end = 2;
                while end + 1 < bytes.len() && depth > 0 {
                    match &bytes[end..end + 2] {
                        b"/*" => {
                            depth += 1;
                            end += 2;
                        }
                        b"*/" => {
                            depth -= 1;
                            end += 2;
                        }
                        _ => end += 1,
                    }
                }
                (if depth == 0 { end } else { input.len() }, false)
            }
            [quote @ (b'\'' | b'"'), ..] => {
                let mut end = 1;
                while end < bytes.len() {
                    let byte = bytes[end];
                    end += 1;
                    if byte == *quote {
                        if bytes.get(end) != Some(quote) {
                            break;
                        }
                        end += 1;
                    }
                }
                (end, true)
            }
            [b'$', ..] => (
                dollar_quote(input).map_or(1, |(tag, body)| 2 * tag.len() + body.len()),
                true,
            ),
            [first, ..] if first.is_ascii_alphanumeric() || *first == b'_' => {
                let len = bytes
                    .iter()
                    .take_while(|b| b.is_ascii_alphanumeric() || **b == b'_')
                    .count();
                (len, true)
            }
            _ => (input.chars().next().map_or(1, char::len_utf8), true),
        };
        let (text, rest) = input.split_at(len);
        if keep {
            result.push(Token { text, line });
        }
        line += text.bytes().filter(|byte| *byte == b'\n').count();
        input = rest;
    }
    result
}

pub(super) fn dollar_quote(input: &str) -> Option<(&str, &str)> {
    let end = input.strip_prefix('$')?.find('$')? + 2;
    let tag = &input[..end];
    let name = &tag[1..end - 1];
    if name.as_bytes().first().is_some_and(u8::is_ascii_digit)
        || !name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
    {
        return None;
    }
    let rest = &input[end..];
    Some((tag, &rest[..rest.find(tag)?]))
}

pub(super) fn source_paths(root: &Path) -> Result<Vec<String>, String> {
    let output = Command::new("git")
        .args([
            "ls-files",
            "-z",
            "--cached",
            "--others",
            "--exclude-standard",
            "--",
            "*.rs",
            "*.sql",
        ])
        .current_dir(root)
        .output()
        .map_err(|error| error.to_string())?;
    if !output.status.success() {
        return Err(String::from_utf8_lossy(&output.stderr).into_owned());
    }
    let paths = std::str::from_utf8(&output.stdout).map_err(|error| error.to_string())?;
    Ok(paths
        .split_terminator('\0')
        .filter(|path| root.join(path).is_file())
        .map(str::to_owned)
        .collect())
}

pub(super) fn migration(path: &str) -> bool {
    path.ends_with(".sql") && path.split('/').any(|component| component == "migrations")
}

pub(super) fn runtime(path: &str) -> bool {
    !path.starts_with("vendor/")
        && !path.starts_with("docs/")
        && !path.starts_with("qlane-meta/")
        && !path.split('/').any(|part| {
            matches!(
                part,
                "tests"
                    | "postgres_tests"
                    | "lifted_tests"
                    | "qualification"
                    | "fixtures"
                    | "fixture"
                    | "seeds"
                    | "test_support"
                    | "test_support_sources"
                    | "benches"
            ) || [
                "_test.rs",
                "_tests.rs",
                "_fixture.rs",
                "_fixtures.rs",
                "_cases.rs",
                "_tests",
                "_fixture",
                "_fixtures",
                "_seed.sql",
                "_fixture.sql",
                "_fixtures.sql",
            ]
            .iter()
            .any(|suffix| part.ends_with(suffix))
                || matches!(part, "tests.rs" | "fixture.rs" | "fixtures.rs")
        })
}

#[derive(Default)]
struct Literals(Vec<(usize, String)>);

impl Literals {
    fn string(&mut self, literal: &syn::LitStr) {
        self.sql(literal.span().start().line, literal.value());
    }

    fn sql(&mut self, line: usize, value: String) {
        let head = value.trim_start();
        if !head.starts_with("--") && !head.starts_with("/*") {
            let prefix = head.split(|c: char| !c.is_ascii_alphabetic()).next();
            if !prefix.is_some_and(|prefix| {
                [
                    "select", "with", "insert", "update", "delete", "copy", "create", "alter",
                    "merge", "table",
                ]
                .iter()
                .any(|word| prefix.eq_ignore_ascii_case(word))
            }) {
                return;
            }
        }
        let first = tokens(&value, 1)
            .first()
            .map(|token| token.text.to_ascii_lowercase());
        if first.as_deref().is_some_and(|word| {
            matches!(
                word,
                "select"
                    | "with"
                    | "insert"
                    | "update"
                    | "delete"
                    | "copy"
                    | "create"
                    | "alter"
                    | "merge"
                    | "table"
            )
        }) {
            self.0.push((line, value));
        }
    }

    fn macro_tokens(&mut self, stream: TokenStream) {
        for token in stream {
            match token {
                TokenTree::Literal(literal) => {
                    if let Ok(string) =
                        syn::parse2::<syn::LitStr>(TokenTree::Literal(literal).into())
                    {
                        self.string(&string);
                    }
                }
                TokenTree::Group(group) => self.macro_tokens(group.stream()),
                _ => {}
            }
        }
    }
}

pub(super) fn test_only(attributes: &[syn::Attribute]) -> bool {
    attributes.iter().any(|attribute| {
        attribute.path().is_ident("test")
            || attribute
                .path()
                .segments
                .last()
                .is_some_and(|part| part.ident == "test")
            || (attribute.path().is_ident("cfg")
                && attribute
                    .parse_args::<syn::Path>()
                    .is_ok_and(|path| path.is_ident("test")))
    })
}

impl<'ast> Visit<'ast> for Literals {
    fn visit_lit_str(&mut self, literal: &'ast syn::LitStr) {
        self.string(literal);
    }

    fn visit_macro(&mut self, mac: &'ast syn::Macro) {
        if mac.path.is_ident("concat")
            && let Ok(strings) = mac.parse_body_with(
                syn::punctuated::Punctuated::<syn::LitStr, syn::Token![,]>::parse_terminated,
            )
            && let Some(first) = strings.first()
        {
            self.sql(
                first.span().start().line,
                strings.iter().map(syn::LitStr::value).collect(),
            );
        } else {
            self.macro_tokens(mac.tokens.clone());
        }
    }

    fn visit_item_mod(&mut self, item: &'ast syn::ItemMod) {
        if !test_only(&item.attrs) {
            visit::visit_item_mod(self, item);
        }
    }

    fn visit_item_fn(&mut self, item: &'ast syn::ItemFn) {
        if !test_only(&item.attrs) {
            visit::visit_item_fn(self, item);
        }
    }

    fn visit_impl_item_fn(&mut self, item: &'ast syn::ImplItemFn) {
        if !test_only(&item.attrs) {
            visit::visit_impl_item_fn(self, item);
        }
    }
}

fn identifier(token: &Token<'_>) -> Option<String> {
    let text = token.text;
    if let Some(quoted) = text
        .strip_prefix('"')
        .and_then(|text| text.strip_suffix('"'))
    {
        return Some(quoted.replace("\"\"", "\""));
    }
    (text
        .as_bytes()
        .first()
        .is_some_and(|b| b.is_ascii_alphabetic() || *b == b'_'))
    .then(|| text.to_ascii_lowercase())
}

fn relation(tokens: &[Token<'_>]) -> Option<(String, usize, usize)> {
    let mut offset = usize::from(tokens.first()?.is("only"));
    let mut name = identifier(tokens.get(offset)?)?;
    let line = tokens[offset].line;
    while tokens.get(offset + 1).is_some_and(|token| token.is(".")) {
        offset += 2;
        name = identifier(tokens.get(offset)?)?;
    }
    Some((name, line, offset + 1))
}

pub(super) struct Function<'a> {
    pub name: String,
    pub line: usize,
    pub body_line: usize,
    pub body: Cow<'a, str>,
}

pub(super) fn functions<'a>(tokens: &[Token<'a>]) -> Vec<Function<'a>> {
    let mut result = Vec::new();
    for (index, token) in tokens.iter().enumerate() {
        if !token.is("create") {
            continue;
        }
        let mut declaration = &tokens[index + 1..];
        if declaration.first().is_some_and(|token| token.is("or")) {
            let Some(after_replace) = declaration.get(2..) else {
                continue;
            };
            declaration = after_replace;
        }
        if !declaration
            .first()
            .is_some_and(|token| token.is("function") || token.is("procedure"))
        {
            continue;
        }
        let Some((name, line, _)) = relation(&declaration[1..]) else {
            continue;
        };
        for pair in declaration.windows(2).take_while(|pair| !pair[0].is(";")) {
            if pair[0].is("as") {
                if let Some((_, body)) = dollar_quote(pair[1].text) {
                    result.push(Function {
                        name,
                        line,
                        body_line: pair[1].line,
                        body: Cow::Borrowed(body),
                    });
                } else if let Some(body) = pair[1]
                    .text
                    .strip_prefix('\'')
                    .and_then(|body| body.strip_suffix('\''))
                {
                    result.push(Function {
                        name,
                        line,
                        body_line: pair[1].line,
                        body: Cow::Owned(body.replace("''", "'")),
                    });
                }
                break;
            }
        }
    }
    result
}

#[derive(Default)]
struct Inventory {
    declared: BTreeSet<String>,
    writers: BTreeSet<String>,
    reads: BTreeSet<Site>,
}

impl Inventory {
    fn runtime_sql(&mut self, path: &str, sql: &[Token<'_>]) {
        self.scan(path, sql, true, true);
        for function in functions(sql) {
            self.scan(
                path,
                &tokens(&function.body, function.body_line),
                false,
                true,
            );
        }
    }

    fn scan(&mut self, path: &str, sql: &[Token<'_>], read: bool, write: bool) {
        for (index, token) in sql.iter().enumerate() {
            let after = &sql[index + 1..];
            let next = |keyword| after.first().is_some_and(|token| token.is(keyword));
            if token.is("create") {
                let table = if next("unlogged") || next("temporary") || next("temp") {
                    &after[1..]
                } else {
                    after
                };
                if let [keyword, rest @ ..] = table
                    && keyword.is("table")
                {
                    let name =
                        if rest.first().is_some_and(|token| token.is("if")) && rest.len() >= 3 {
                            &rest[3..]
                        } else {
                            rest
                        };
                    self.declared
                        .extend(relation(name).map(|(name, _, _)| name));
                }
            }
            if read && (token.is("from") || token.is("join")) {
                if sql
                    .get(index.wrapping_sub(1))
                    .is_some_and(|token| token.is("delete"))
                {
                    continue;
                }
                if let Some((name, line, end)) = relation(after)
                    && !after.get(end).is_some_and(|token| token.is("("))
                {
                    self.reads.insert(Site {
                        path: path.into(),
                        line,
                        subject: name,
                    });
                }
            }
            if write {
                let target = if (token.is("insert") || token.is("merge")) && next("into")
                    || token.is("delete") && next("from")
                {
                    relation(&after[1..])
                } else if token.is("update") && !next("set") {
                    relation(after).filter(|(_, _, end)| {
                        after
                            .get(*end..)
                            .is_some_and(|body| body.iter().take(4).any(|token| token.is("set")))
                    })
                } else if token.is("copy") {
                    relation(after).filter(|(_, _, end)| {
                        after[*end..]
                            .iter()
                            .take_while(|token| !token.is(";"))
                            .find(|token| token.is("from") || token.is("to"))
                            .is_some_and(|token| token.is("from"))
                    })
                } else {
                    None
                };
                self.writers.extend(target.map(|(name, _, _)| name));
            }
        }
    }
}

fn unwritten_read_sites(root: &Path) -> Result<BTreeSet<Site>, String> {
    let mut db = Inventory::default();
    for path in source_paths(root)? {
        if !runtime(&path) {
            continue;
        }
        let source =
            fs::read_to_string(root.join(&path)).map_err(|error| format!("{path}: {error}"))?;
        if migration(&path) {
            let sql = tokens(&source, 1);
            db.scan(&path, &sql, false, false);
            for function in functions(&sql) {
                db.scan(
                    &path,
                    &tokens(&function.body, function.body_line),
                    false,
                    true,
                );
            }
        } else if path.ends_with(".sql") {
            db.runtime_sql(&path, &tokens(&source, 1));
        } else {
            let lower = source.to_ascii_lowercase();
            if ![
                "select", "insert", "update", "delete", "copy", "merge", "sqlx",
            ]
            .iter()
            .any(|word| lower.contains(word))
            {
                continue;
            }
            let file = syn::parse_file(&source).map_err(|error| format!("{path}: {error}"))?;
            let mut literals = Literals::default();
            literals.visit_file(&file);
            for (line, value) in literals.0 {
                db.runtime_sql(&path, &tokens(&value, line));
            }
        }
    }
    Ok(db
        .reads
        .into_iter()
        .filter(|site| db.declared.contains(&site.subject) && !db.writers.contains(&site.subject))
        .collect())
}

fn allowlist(root: &Path) -> Result<Vec<super::Exception>, String> {
    let input = fs::read_to_string(root.join("tools/qualification/parity/sql_reads.allowlist"))
        .map_err(|error| error.to_string())?;
    super::exceptions(&input)
}

pub(super) fn validate(root: &Path) -> Result<(), String> {
    let sites = unwritten_read_sites(root)?;
    let allowed = allowlist(root)?;
    super::require_no_new(&sites, &allowed)?;
    super::require_live(&sites, &allowed)
}

#[cfg(test)]
mod tests {
    #[test]
    fn runtime_table_reads_have_runtime_writers() -> Result<(), String> {
        let root = super::super::workspace_root()?;
        super::super::require_no_new(
            &super::unwritten_read_sites(&root)?,
            &super::allowlist(&root)?,
        )
    }

    #[test]
    fn unwritten_table_allowlist_entries_still_occur() -> Result<(), String> {
        let root = super::super::workspace_root()?;
        super::super::require_live(
            &super::unwritten_read_sites(&root)?,
            &super::allowlist(&root)?,
        )
    }
}
