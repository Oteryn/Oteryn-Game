use super::sql::{Token, functions, migration, source_paths, tokens};
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::Path;
use syn::visit::Visit;

type Formulas = BTreeMap<(String, String), usize>;

fn words<'a>(token: &Token<'a>) -> impl Iterator<Item = &'a str> {
    token
        .text
        .split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|word| !word.is_empty())
}

fn named(token: &Token<'_>, names: &[&str]) -> bool {
    words(token).any(|word| names.iter().any(|name| word.eq_ignore_ascii_case(name)))
}

fn arithmetic(tokens: &[Token<'_>]) -> bool {
    tokens.iter().enumerate().any(|(index, token)| {
        if !["+", "-", "*", "/", "%"].contains(&token.text) {
            return false;
        }
        let before = index.checked_sub(1).and_then(|index| tokens.get(index));
        let after = tokens.get(index + 1);
        // Exclude JSON arrows, count(*), wildcard select and PostgreSQL casts.
        before.is_some_and(|token| !["(", ">", "<", ":"].contains(&token.text))
            && after.is_some_and(|token| ![")", ">", "<", ":", ","].contains(&token.text))
            && !before.is_some_and(|token| token.is("select"))
    })
}

fn formula_guard(body: &str, line: usize) -> bool {
    let tokens = tokens(body, line);
    let metrics = [
        "level", "amount", "count", "cost", "units", "quantity", "counter", "tier", "price", "fee",
        "capacity", "cap", "limit",
    ];
    let charges = [
        "price", "fee", "cost", "cap", "capacity", "limit", "ceiling", "bound", "fare", "quote",
    ];
    let mut calculated = BTreeSet::new();
    for statement in tokens.split(|token| token.is(";")) {
        for (index, sequence) in statement.windows(3).enumerate() {
            if sequence[1].is(":") && sequence[2].is("=") {
                let rhs = &statement[index + 3..];
                if arithmetic(rhs)
                    && rhs.iter().any(|token| {
                        named(token, &metrics)
                            || calculated.contains(&token.text.to_ascii_lowercase())
                    })
                {
                    calculated.insert(sequence[0].text.to_ascii_lowercase());
                }
            }
        }
    }
    for (index, _) in tokens
        .iter()
        .enumerate()
        .filter(|(_, token)| token.is("raise"))
    {
        let raise = tokens[index..].iter().take_while(|token| !token.is(";"));
        if !tokens
            .get(index + 1)
            .is_some_and(|token| token.is("exception") || token.is("sqlstate") || token.is("using"))
        {
            continue;
        }
        let before = &tokens[..index];
        let Some(then) = before.iter().rposition(|token| token.is("then")) else {
            continue;
        };
        if before[then + 1..].iter().any(|token| token.is(";")) {
            continue;
        }
        let Some(start) = before[..then]
            .iter()
            .rposition(|token| token.is("if") || token.is("elsif"))
        else {
            continue;
        };
        let priced_error = raise.into_iter().any(|token| named(token, &charges));
        let condition = &before[start + 1..then];
        for clause in condition.split(|token| token.is("or") || token.is("and")) {
            let charge = clause.iter().any(|token| named(token, &charges));
            let metric = clause.iter().any(|token| named(token, &metrics));
            let calculation = clause
                .iter()
                .any(|token| calculated.contains(&token.text.to_ascii_lowercase()));
            let aggregate = clause
                .windows(2)
                .any(|pair| (pair[0].is("count") || pair[0].is("cardinality")) && pair[1].is("("));
            if (charge || priced_error)
                && (calculation || metric && arithmetic(clause) || aggregate)
            {
                return true;
            }
        }
    }
    false
}

fn migration_formulas(root: &Path) -> Result<Formulas, String> {
    let mut formulas = BTreeMap::new();
    for path in source_paths(root)?
        .into_iter()
        .filter(|path| migration(path))
    {
        let source =
            fs::read_to_string(root.join(&path)).map_err(|error| format!("{path}: {error}"))?;
        for function in functions(&tokens(&source, 1)) {
            if formula_guard(&function.body, function.body_line) {
                formulas.insert((path.clone(), function.name), function.line);
            }
        }
    }
    Ok(formulas)
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Registry {
    #[serde(default)]
    formula: Vec<Formula>,
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Formula {
    migration: String,
    sql: String,
    rust: String,
    parity: String,
}

struct Functions<'a> {
    name: &'a str,
    test: bool,
    found: bool,
}

impl Functions<'_> {
    fn check(&mut self, sig: &syn::Signature, attrs: &[syn::Attribute]) {
        if sig.ident == self.name
            && (!self.test
                || attrs.iter().any(|attr| {
                    attr.path()
                        .segments
                        .last()
                        .is_some_and(|part| part.ident == "test")
                }))
        {
            self.found = true;
        }
    }
}

impl<'ast> Visit<'ast> for Functions<'_> {
    fn visit_item_fn(&mut self, function: &'ast syn::ItemFn) {
        self.check(&function.sig, &function.attrs);
    }

    fn visit_impl_item_fn(&mut self, function: &'ast syn::ImplItemFn) {
        self.check(&function.sig, &function.attrs);
    }
}

fn resolve(root: &Path, reference: &str, test: bool) -> Result<(), String> {
    let (file, function) = reference
        .rsplit_once("::")
        .ok_or_else(|| format!("expected file.rs::function: {reference}"))?;
    let source = fs::read_to_string(root.join(file)).map_err(|error| format!("{file}: {error}"))?;
    let source = syn::parse_file(&source).map_err(|error| format!("{file}: {error}"))?;
    let mut functions = Functions {
        name: function,
        test,
        found: false,
    };
    functions.visit_file(&source);
    if functions.found {
        Ok(())
    } else {
        Err(format!("cannot resolve {reference}"))
    }
}

fn check_registry(
    root: &Path,
    formulas: Formulas,
    allowed: &[super::Exception],
) -> Result<(), String> {
    let file = root.join("tools/qualification/parity/registry.toml");
    let input =
        fs::read_to_string(&file).map_err(|error| format!("{}: {error}", file.display()))?;
    let registry: Registry =
        toml::from_str(&input).map_err(|error| format!("{}: {error}", file.display()))?;
    let mut entries = BTreeSet::new();
    for formula in registry.formula {
        let key = (formula.migration, formula.sql);
        if !formulas.contains_key(&key) || !entries.insert(key.clone()) {
            return Err(format!(
                "missing or duplicate SQL formula: {} {}",
                key.0, key.1
            ));
        }
        resolve(root, &formula.rust, false)?;
        resolve(root, &formula.parity, true)?;
    }
    let sites = formulas
        .into_iter()
        .filter(|(key, _)| !entries.contains(key))
        .map(|((path, subject), line)| super::Site {
            path,
            line,
            subject,
        })
        .collect();
    super::require_no_new(&sites, allowed)
}

fn allowlist(root: &Path) -> Result<Vec<super::Exception>, String> {
    let input = fs::read_to_string(root.join("tools/qualification/parity/formulas.allowlist"))
        .map_err(|error| error.to_string())?;
    super::exceptions(&input)
}

fn live(formulas: &Formulas, allowed: &[super::Exception]) -> Result<(), String> {
    let sites = formulas
        .iter()
        .map(|((path, subject), line)| super::Site {
            path: path.clone(),
            line: *line,
            subject: subject.clone(),
        })
        .collect();
    super::require_live(&sites, allowed)
}

pub(super) fn validate(root: &Path) -> Result<(), String> {
    let formulas = migration_formulas(root)?;
    let allowed = allowlist(root)?;
    live(&formulas, &allowed)?;
    check_registry(root, formulas, &allowed)
}

#[cfg(test)]
mod tests {
    #[test]
    fn sql_formula_registry_covers_guards_and_resolves_parity_tests() -> Result<(), String> {
        let root = super::super::workspace_root()?;
        super::check_registry(
            &root,
            super::migration_formulas(&root)?,
            &super::allowlist(&root)?,
        )
    }

    #[test]
    fn sql_formula_allowlist_entries_still_occur() -> Result<(), String> {
        let root = super::super::workspace_root()?;
        super::live(
            &super::migration_formulas(&root)?,
            &super::allowlist(&root)?,
        )
    }
}
