//! PostgreSQL resolves a bare name in `ORDER BY` to the OUTPUT column first, and the output name of
//! `x::text` is `x`. `SELECT x::text ... ORDER BY x DESC LIMIT 1` therefore sorts text: 9 comes
//! before 10, and no index on `x` applies. Name the table (`ORDER BY t.x`) or alias the cast.
use std::path::Path;

/// Merged migrations stay as they are. 3638 orders UUIDs, whose text order equals their order.
/// 3661 is wrong and is corrected by a later migration.
const MERGED: [&str; 2] = ["3638_", "3661_admin_world_lifecycle.sql"];

#[test]
fn production_sql_never_orders_by_a_column_it_casts_to_text()
-> Result<(), Box<dyn std::error::Error>> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let mut offenders = Vec::new();
    let mut files = 0_usize;
    for tree in ["apps", "crates"] {
        scan(&root.join(tree), &mut files, &mut offenders)?;
    }
    assert!(files > 1000, "the scan missed the production sources");
    assert!(
        offenders.is_empty(),
        "ORDER BY a text-cast output name sorts text; write ORDER BY table.column: {offenders:#?}"
    );
    Ok(())
}

#[test]
fn guard_separates_text_order_from_column_order() {
    for bad in [
        "SELECT x::text FROM t ORDER BY x DESC LIMIT 1",
        "SELECT t.x::text, y FROM t WHERE y IN (SELECT 1) ORDER BY y, x",
        "select a,(select x::text from t order by x limit 1) from u",
        "SELECT x::text FROM t UNION ALL SELECT x::text FROM u ORDER BY x",
    ] {
        assert_eq!(text_orders(bad).len(), 1, "{bad}");
    }
    for good in [
        "SELECT x::text FROM t ORDER BY t.x DESC LIMIT 1",
        "SELECT x::text AS shown FROM t ORDER BY x",
        "SELECT DISTINCT x::text FROM t ORDER BY x",
        "SELECT encode(x,'hex')::text FROM t ORDER BY x",
        "SELECT x::text FROM (SELECT x FROM t ORDER BY x LIMIT 2) s",
        "SELECT x::text, jsonb_agg(y ORDER BY x) FROM t",
    ] {
        assert!(text_orders(good).is_empty(), "{good}");
    }
}

fn scan(
    directory: &Path,
    files: &mut usize,
    offenders: &mut Vec<String>,
) -> Result<(), Box<dyn std::error::Error>> {
    for entry in std::fs::read_dir(directory)? {
        let path = entry?.path();
        let name = path
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or_default();
        if path.is_dir() {
            if !name.contains("tests") && name != "target" {
                scan(&path, files, offenders)?;
            }
            continue;
        }
        let rust = name.ends_with(".rs") && !name.contains("test");
        let sql = name.ends_with(".sql") && !MERGED.iter().any(|merged| name.starts_with(merged));
        if rust || sql {
            *files += 1;
            let source = std::fs::read_to_string(&path)?;
            for (line, column) in text_orders(&source) {
                offenders.push(format!("{}:{line} {column}", path.display()));
            }
        }
    }
    Ok(())
}

fn word_at(source: &[u8], at: usize, word: &[u8]) -> bool {
    let end = at + word.len();
    let part = |byte: Option<&u8>| byte.is_some_and(|b| b.is_ascii_alphanumeric() || *b == b'_');
    source
        .get(at..end)
        .is_some_and(|found| found.eq_ignore_ascii_case(word))
        && !(at > 0 && part(source.get(at - 1)))
        && !part(source.get(end))
}

/// A quote that is not escaped ends the SQL literal in Rust source.
fn literal_edge(source: &[u8], at: usize) -> bool {
    source.get(at) == Some(&b'"') && (at == 0 || source.get(at - 1) != Some(&b'\\'))
}

/// The text from `from` up to the first of `stops` at the same parenthesis depth.
fn clause(source: &[u8], from: usize, stops: &[&[u8]]) -> String {
    let mut depth = 0_usize;
    let mut at = from;
    while let Some(byte) = source.get(at) {
        match byte {
            b'(' => depth += 1,
            b')' if depth == 0 => break,
            b')' => depth -= 1,
            b';' => break,
            _ if literal_edge(source, at) => break,
            _ if depth == 0 && stops.iter().any(|stop| word_at(source, at, stop)) => break,
            _ => {}
        }
        at += 1;
    }
    String::from_utf8_lossy(source.get(from..at).unwrap_or_default())
        .replace('\\', " ")
        .to_ascii_lowercase()
}

fn terms(clause: &str) -> Vec<&str> {
    let mut depth = 0_usize;
    clause
        .split(|c: char| {
            match c {
                '(' => depth += 1,
                ')' => depth = depth.saturating_sub(1),
                _ => {}
            }
            c == ',' && depth == 0
        })
        .map(str::trim)
        .collect()
}

/// Line and column name of every `ORDER BY x` whose own SELECT list casts `x` to text unaliased.
fn text_orders(source: &str) -> Vec<(usize, String)> {
    let bytes = source.as_bytes();
    let mut found = Vec::new();
    for at in 0..bytes.len() {
        if !word_at(bytes, at, b"order by") {
            continue;
        }
        let mut depth = 0_usize;
        let mut select = None;
        for back in (0..at).rev() {
            match bytes.get(back) {
                Some(b')') => depth += 1,
                Some(b'(') if depth == 0 => break,
                Some(b'(') => depth -= 1,
                Some(b';') => break,
                _ if literal_edge(bytes, back) => break,
                _ if depth == 0 && word_at(bytes, back, b"select") => {
                    select = Some(back + b"select".len());
                    break;
                }
                _ => {}
            }
        }
        let Some(select) = select else { continue };
        let list = clause(bytes, select, &[b"from"]);
        if list.trim_start().starts_with("distinct") {
            continue;
        }
        let casts: Vec<&str> = terms(&list)
            .into_iter()
            .filter_map(|term| term.strip_suffix("::text"))
            .filter(|name| {
                name.bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'.')
            })
            .filter_map(|name| name.rsplit('.').next())
            .collect();
        let order = clause(
            bytes,
            at + b"order by".len(),
            &[b"limit", b"offset", b"for"],
        );
        for term in terms(&order) {
            let mut words = term.split_whitespace();
            let Some(name) = words.next() else { continue };
            if casts.contains(&name)
                && words.all(|word| matches!(word, "asc" | "desc" | "nulls" | "first" | "last"))
            {
                let line = source
                    .get(..at)
                    .map_or(0, |text| text.matches('\n').count())
                    + 1;
                found.push((line, name.to_owned()));
            }
        }
    }
    found
}
