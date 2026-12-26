//! Small, ordered JSON records for public constants used in patterns, const functions
//! and static arrays across crates. Serde cannot construct those in const contexts.
//! Only unescaped text and decimal integers are admitted. A missing, repeated,
//! unknown or misplaced field fails compilation at the consuming schema.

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
        assert!(key.len() == name.len(), "unexpected JSON field");
        let mut i = 0;
        while i < key.len() {
            assert!(
                key.as_bytes()[i] == name.as_bytes()[i],
                "unexpected JSON field"
            );
            i += 1;
        }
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
            let mut delimiter = b'{';
            let values = Facts {
                $($key: {
                    reader.token(delimiter);
                    reader.field(stringify!($key));
                    let value = facts!(@read reader $ty);
                    delimiter = b',';
                    value
                }),+
            };
            assert!(delimiter == b',');
            reader.token(b'}');
            reader.finish();
            values
        };
        $($vis const $key: facts!(@type $ty) = FACTS.$key;)+
    };
}
pub(super) use facts;
