//! EVENTS-WORLD-1 selection sources and basic reset-boundary announcement rules.
pub mod bindings;
pub mod breach;
pub mod content;
pub mod contribution;
pub mod counter;
pub mod daily;
pub mod decision;
pub mod escort;
pub mod fishing;
pub mod owner;
pub mod phase;
pub mod recipes;
pub mod rotating_passage;
pub mod rounds;
pub mod rules;
pub mod scenario;
pub mod scheduled;
pub mod seasonal;
pub mod timed_objects;
pub mod variants;

#[test]
fn seasonal_occurrences_follow_save_windows_and_keep_identity() {
    use crate::seasonal::{KINGSDAY, LAST_CREEP, SPRING, TINDER_BOX, at_save};
    let world = [7; 16];
    let occurrence = |key: &str, epoch, year, month, day| {
        at_save(&world, epoch, year, month, day)
            .into_iter()
            .find(|event| event.key == key)
            .map(|event| event.id)
    };
    for (key, start, end) in [
        (SPRING, (4, 16), (4, 22)),
        (TINDER_BOX, (4, 1), (5, 1)),
        (LAST_CREEP, (4, 20), (4, 24)),
    ] {
        let first = occurrence(key, 1, 2026, start.0, start.1);
        assert!(first.is_some());
        assert_eq!(first, occurrence(key, 2, 2026, end.0, end.1));
        assert_ne!(first, occurrence(key, 3, 2027, start.0, start.1));
        assert!(occurrence(key, 4, 2026, end.0, end.1 + 1).is_none());
    }
    for month in [3, 9, 10] {
        assert!(occurrence(LAST_CREEP, 1, 2026, month, 20).is_none());
    }
    let rolls: Vec<_> = (1..=1000)
        .filter_map(|epoch| occurrence(KINGSDAY, epoch, 2026, 1, 1))
        .collect();
    assert!(rolls.len() > 1 && rolls.len() < 1000);
    assert_ne!(rolls[0], rolls[1]);
}

#[test]
fn daily_recipes_bind_epoch_and_preserve_exit_passages() -> Result<(), &'static str> {
    use crate::recipes::{Selected, definitions};
    let world = [17; 16];
    let first = Selected::roll(&world, 1)?;
    assert!(first.validate() && first.installed());
    assert_eq!(first, Selected::roll(&world, 1)?);
    assert_ne!(first, Selected::roll(&world, 2)?);
    let defs = definitions()?;
    assert_eq!(defs.len(), 7);
    let rolls = (1..=256)
        .map(|epoch| Selected::roll(&world, epoch))
        .collect::<Result<Vec<_>, _>>()?;
    for def in defs {
        assert!(rolls.iter().any(|selected| selected.variant(def).is_some()));
        for portal in def
            .variants
            .iter()
            .flat_map(|v| &v.portals)
            .filter(|p| p.exit)
        {
            assert!(first.passage(portal.position).is_some());
        }
    }
    Ok(())
}

// As in quest::const_facts, patterns and public const functions need values during
// const evaluation. Accept only the named fields in order, decimal integers,
// nonempty unescaped keys and fixed arrays/tuples. Cross-check with serde in tests.
#[doc(hidden)]
pub struct ContentReader(pub &'static str);

impl ContentReader {
    const fn space(&mut self) {
        while matches!(
            self.0.as_bytes().first(),
            Some(b' ' | b'\n' | b'\t' | b'\r')
        ) {
            self.0 = self.0.split_at(1).1;
        }
    }

    pub const fn token(&mut self, token: &str) {
        self.space();
        let (head, rest) = self.0.split_at(token.len());
        let mut i = 0;
        while i < token.len() {
            assert!(
                head.as_bytes()[i] == token.as_bytes()[i],
                "unexpected content field or delimiter"
            );
            i += 1;
        }
        self.0 = rest;
    }

    pub const fn field(&mut self, name: &str) {
        self.space();
        let field = self.text();
        assert!(field.len() == name.len(), "unexpected content field");
        let mut check = Self(field);
        check.token(name);
        self.token(":");
    }

    pub const fn finish(self) {
        let mut rest = self;
        rest.token("}");
        rest.space();
        assert!(rest.0.is_empty());
    }

    pub const fn text(&mut self) -> &'static str {
        self.token("\"");
        let mut i = 0;
        while self.0.as_bytes()[i] != b'"' {
            let byte = self.0.as_bytes()[i];
            assert!(byte >= 32 && byte != b'\\');
            i += 1;
        }
        assert!(i > 0);
        let (value, rest) = self.0.split_at(i);
        self.0 = rest.split_at(1).1;
        value
    }

    pub const fn number(&mut self) -> &'static str {
        self.space();
        let start = matches!(self.0.as_bytes().first(), Some(b'-')) as usize;
        let mut end = start;
        while end < self.0.len() && self.0.as_bytes()[end].is_ascii_digit() {
            end += 1;
        }
        assert!(end > start && (end == start + 1 || self.0.as_bytes()[start] != b'0'));
        let (value, rest) = self.0.split_at(end);
        self.0 = rest;
        value
    }
}

#[doc(hidden)]
#[macro_export]
macro_rules! read_content_value {

    ($r:ident, Key) => { $r.text() };
    ($r:ident, ($first:tt, $($next:tt),+)) => {{
        $r.token("[");
        let values = ($crate::read_content_value!($r, $first), $({
            $r.token(",");
            $crate::read_content_value!($r, $next)
        }),+);
        $r.token("]");
        values
    }};
    ($r:ident, [$ty:tt; $n:literal]) => {{
        $r.token("[");
        let mut values = [$crate::read_content_value!($r, $ty); $n];
        let mut i = 1;
        while i < $n {
            $r.token(",");
            values[i] = $crate::read_content_value!($r, $ty);
            i += 1;
        }
        $r.token("]");
        values
    }};
    ($r:ident, $ty:ident) => {{
        let Ok(value) = <$ty>::from_str_radix($r.number(), 10) else {
            unreachable!()
        };
        value
    }};
}

#[doc(hidden)]
#[macro_export]
macro_rules! content_constants {
    ($path:literal, $first:ident: $first_ty:tt $(, $name:ident: $ty:tt)* $(,)?) => {
        #[cfg_attr(test, derive(serde::Deserialize, Debug, PartialEq))]
        #[cfg_attr(test, serde(deny_unknown_fields, bound(deserialize = "'de: 'static")))]
        struct ContentFacts { $first: $first_ty, $($name: $ty),* }
        const FACTS: ContentFacts = {
            let mut reader = $crate::ContentReader(include_str!($path));
            reader.token("{");
            reader.field(stringify!($first));
            let $first = $crate::read_content_value!(reader, $first_ty);
            $(
                reader.token(",");
                reader.field(stringify!($name));
                let $name = $crate::read_content_value!(reader, $ty);
            )*
            reader.finish();
            ContentFacts { $first, $($name),* }
        };
        #[test]
        fn embedded_content_loads() -> Result<(), serde_json::Error> {
            let parsed: ContentFacts = serde_json::from_str(include_str!($path))?;
            assert_eq!(parsed, FACTS);
            Ok(())
        }
    };
}
