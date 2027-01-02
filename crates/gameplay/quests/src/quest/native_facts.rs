//! Small, ordered JSON records for public constants used in patterns, const functions
//! and static arrays across crates. Serde cannot construct those in const contexts.
//! Only unescaped text and decimal integers are admitted. A missing, repeated,
//! unknown or misplaced field fails compilation at the consuming schema.

pub(super) mod objects;

pub(super) use oteryn_gameplay_domain::domain::const_json::ConstJson as Reader;

macro_rules! facts {
    (@type text) => { &'static str };
    (@type $ty:ident) => { $ty };
    (@read $reader:ident position) => { position($reader) };
    (@read $reader:ident text) => { $reader.nonempty_text() };
    (@read $reader:ident $ty:ident) => {{
        let n = $reader.i128();
        assert!(n >= <$ty>::MIN as i128 && n <= <$ty>::MAX as i128, "integer outside field type");
        n as $ty
    }};
    ($file:literal, $($vis:vis $key:ident : $ty:ident),+ $(,)?) => {
        #[allow(non_snake_case)] // Field names double as the exported constant names.
        struct Facts { $($key: facts!(@type $ty)),+ }
        const FACTS: Facts = {
            let mut reader = $crate::quest::native_facts::Reader::new(include_str!($file));
            let values = $crate::quest::native_facts::record!(reader, Facts { $($key: $ty),+ });
            reader.finish();
            values
        };
        $($vis const $key: facts!(@type $ty) = FACTS.$key;)+
    };
}
pub(super) use facts;

// Fixed-size public arrays have the same compile-time consumers as individual keys.
// Parse in file order and refuse duplicate identities before exposing the array.
macro_rules! rows {
    ($file:literal, $count:expr, $parse:path, |$left:ident, $right:ident| $same:expr) => {{
        let mut reader = $crate::quest::native_facts::Reader::new(include_str!($file));
        reader.token(b'[');
        let mut rows = [$parse(&mut reader); $count];
        let mut i = 1;
        while i < rows.len() {
            reader.token(b',');
            let $right = $parse(&mut reader);
            let mut j = 0;
            while j < i {
                let $left = rows[j];
                assert!(!($same), "duplicate row in quest facts");
                j += 1;
            }
            rows[i] = $right;
            i += 1;
        }
        reader.token(b']');
        reader.finish();
        rows
    }};
}
pub(super) use rows;

pub(super) const fn same_key(a: &str, b: &str) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut i = 0;
    while i < a.len() {
        if a.as_bytes()[i] != b.as_bytes()[i] {
            return false;
        }
        i += 1;
    }
    true
}

macro_rules! record {
    ($reader:ident, $name:ident { $first:ident: $first_ty:ident $(, $key:ident: $ty:ident)* $(,)? }) => {{
        $reader.token(b'{');
        $reader.field(stringify!($first));
        let row = $name {
            $first: facts!(@read $reader $first_ty),
            $($key: {
                $reader.token(b',');
                $reader.field(stringify!($key));
                facts!(@read $reader $ty)
            }),*
        };
        $reader.token(b'}');
        row
    }};
}
pub(super) use record;
