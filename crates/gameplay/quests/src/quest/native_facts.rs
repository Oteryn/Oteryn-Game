//! Small, ordered JSON records for public constants used in patterns, const functions
//! and static arrays across crates. Serde cannot construct those in const contexts.
//! Only unescaped text and decimal integers are admitted. A missing, repeated,
//! unknown or misplaced field fails compilation at the consuming schema.

pub(super) mod objects;

pub(super) struct Reader(&'static str);

impl Reader {
    pub(super) const fn new(text: &'static str) -> Self {
        Self(text)
    }

    const fn space(&mut self) {
        while matches!(
            self.0.as_bytes().first(),
            Some(b' ' | b'\t' | b'\n' | b'\r')
        ) {
            self.0 = self.0.split_at(1).1;
        }
    }

    pub(super) const fn token(&mut self, byte: u8) {
        self.space();
        assert!(
            !self.0.is_empty() && self.0.as_bytes()[0] == byte,
            "unexpected JSON token"
        );
        self.0 = self.0.split_at(1).1;
    }

    pub(super) const fn finish(mut self) {
        self.space();
        assert!(self.0.is_empty(), "trailing JSON");
    }

    pub(super) const fn field(&mut self, name: &str) {
        let key = self.text();
        assert!(same_key(key, name), "unexpected JSON field");
        self.token(b':');
    }

    pub(super) const fn text(&mut self) -> &'static str {
        self.token(b'"');
        let bytes = self.0.as_bytes();
        let mut end = 0;
        while end < bytes.len() && bytes[end] != b'"' {
            assert!(
                bytes[end] >= 32 && bytes[end] != b'\\',
                "invalid literal text"
            );
            end += 1;
        }
        assert!(end > 0 && end < bytes.len(), "empty or unterminated text");
        let (value, rest) = self.0.split_at(end);
        self.0 = rest.split_at(1).1;
        value
    }

    pub(super) const fn number(&mut self) -> i128 {
        self.space();
        let negative = matches!(self.0.as_bytes().first(), Some(b'-'));
        if negative {
            self.0 = self.0.split_at(1).1;
        }
        let bytes = self.0.as_bytes();
        let mut n = 0;
        let mut end = 0;
        while end < bytes.len() && bytes[end].is_ascii_digit() {
            assert!(end == 0 || bytes[0] != b'0', "leading zero");
            n = n * 10 + (bytes[end] - b'0') as i128;
            end += 1;
        }
        assert!(end > 0, "missing integer");
        self.0 = self.0.split_at(end).1;
        if negative { -n } else { n }
    }
}

macro_rules! facts {
    (@type text) => { &'static str };
    (@type $ty:ident) => { $ty };
    (@read $reader:ident position) => { position($reader) };
    (@read $reader:ident text) => { $reader.text() };
    (@read $reader:ident $ty:ident) => {{
        let n = $reader.number();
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
