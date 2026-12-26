//! A strict JSON subset for quest facts used in public constants (including match
//! patterns). Serde cannot run in const evaluation. Each schema consumes its fields
//! in declaration order, so missing, extra and repeated fields fail the build.
//! Strings are unescaped UTF-8, and numbers are integers only.

pub(super) struct Reader(&'static [u8], bool);

impl Reader {
    pub(super) const fn new(text: &'static str) -> Self {
        Self(text.as_bytes(), true)
    }

    const fn space(&mut self) {
        while let [b' ' | b'\t' | b'\n' | b'\r', rest @ ..] = self.0 {
            self.0 = rest;
        }
    }

    const fn take(&mut self, byte: u8) {
        self.space();
        assert!(self.0[0] == byte, "unexpected JSON token");
        self.0 = self.0.split_at(1).1;
    }

    pub(super) const fn field(&mut self, name: &str) {
        self.take(if self.1 { b'{' } else { b',' });
        self.1 = false;
        assert!(equal(self.text(), name), "unexpected quest field");
        self.take(b':');
    }

    pub(super) const fn finish(mut self) {
        self.take(b'}');
        self.space();
        assert!(self.0.is_empty(), "trailing quest data");
    }

    pub(super) const fn text(&mut self) -> &'static str {
        self.take(b'"');
        let mut n = 0;
        while self.0[n] != b'"' {
            assert!(
                self.0[n] >= 32 && self.0[n] != b'\\',
                "invalid quest string"
            );
            n += 1;
        }
        let (value, rest) = self.0.split_at(n);
        self.0 = rest.split_at(1).1;
        assert!(n > 0, "empty quest string");
        match std::str::from_utf8(value) {
            Ok(value) => value,
            Err(_) => unreachable!(),
        }
    }

    pub(super) const fn u64(&mut self) -> u64 {
        self.space();
        let first = self.0[0];
        assert!(first.is_ascii_digit(), "expected integer");
        let mut value = 0u64;
        while let [digit @ b'0'..=b'9', rest @ ..] = self.0 {
            value = value * 10 + (*digit - b'0') as u64;
            self.0 = rest;
            if first == b'0' {
                break;
            }
        }
        value
    }

    pub(super) const fn numbers<const N: usize>(&mut self) -> [u64; N] {
        self.take(b'[');
        let mut values = [0; N];
        let mut i = 0;
        while i < N {
            if i > 0 {
                self.take(b',');
            }
            values[i] = self.u64();
            let mut j = 0;
            while j < i {
                assert!(values[j] != values[i], "duplicate quest number");
                j += 1;
            }
            i += 1;
        }
        self.take(b']');
        values
    }

    pub(super) const fn texts<const N: usize>(&mut self) -> [&'static str; N] {
        self.take(b'[');
        let mut values = [""; N];
        let mut i = 0;
        while i < N {
            if i > 0 {
                self.take(b',');
            }
            values[i] = self.text();
            let mut j = 0;
            while j < i {
                assert!(!equal(values[j], values[i]), "duplicate quest entry");
                j += 1;
            }
            i += 1;
        }
        self.take(b']');
        values
    }
}

const fn equal(a: &str, b: &str) -> bool {
    let mut i = 0;
    if a.len() != b.len() {
        return false;
    }
    while i < a.len() {
        if a.as_bytes()[i] != b.as_bytes()[i] {
            return false;
        }
        i += 1;
    }
    true
}

macro_rules! facts {
    ($file:literal, $($name:ident: $ty:ty => $read:ident),+ $(,)?) => {
        struct Facts { $($name: $ty,)+ }
        const FACTS: Facts = {
            let mut reader = $crate::quest::native_facts::Reader::new(include_str!(concat!(
                env!("CARGO_MANIFEST_DIR"), "/../../../content/quests/native-facts/", $file
            )));
            let facts = Facts {
                $($name: {
                    reader.field(stringify!($name));
                    reader.$read()
                },)+
            };
            reader.finish();
            facts
        };
    };
}
pub(super) use facts;
macro_rules! unsigned {
    ($ty:ident) => {
        pub(super) const fn $ty(&mut self) -> $ty {
            let n = self.u64();
            assert!(n <= $ty::MAX as u64, "quest integer out of range");
            n as $ty
        }
    };
}

macro_rules! array {
    ($name:ident, $ty:ty, $read:ident) => {
        pub(super) const fn $name<const N: usize>(&mut self) -> [$ty; N] {
            self.take(b'[');
            let mut values = [self.$read(); N];
            let mut i = 1;
            while i < N {
                self.take(b',');
                values[i] = self.$read();
                i += 1;
            }
            self.take(b']');
            values
        }
    };
}

use super::world_callbacks::Position;

impl Reader {
    unsigned!(u8);
    unsigned!(u16);
    unsigned!(u32);
    unsigned!(usize);

    pub(super) const fn i64(&mut self) -> i64 {
        self.space();
        let negative = self.0[0] == b'-';
        if negative {
            self.take(b'-');
            assert!(self.0[0].is_ascii_digit());
        }
        let n = self.u64();
        assert!(n <= i64::MAX as u64, "quest integer out of range");
        if negative { -(n as i64) } else { n as i64 }
    }

    pub(super) const fn i8(&mut self) -> i8 {
        let value = self.i64();
        assert!(
            value >= i8::MIN as i64 && value <= i8::MAX as i64,
            "floor out of range"
        );
        value as i8
    }

    pub(super) const fn position(&mut self) -> Position {
        self.take(b'[');
        let x = self.u16();
        self.take(b',');
        let y = self.u16();
        self.take(b',');
        let floor = self.i8();
        self.take(b']');
        Position { x, y, floor }
    }

    const fn range(&mut self) -> (i64, i64) {
        self.take(b'[');
        let low = self.i64();
        self.take(b',');
        let high = self.i64();
        self.take(b']');
        assert!(low <= high);
        (low, high)
    }

    const fn point(&mut self) -> (u16, u16) {
        let [x, y] = self.ids();
        (x, y)
    }

    array!(tiles, Position, position);

    pub(super) const fn positions<const N: usize>(&mut self) -> [Position; N] {
        let tiles = self.tiles::<N>();
        let mut i = 0;
        while i < N {
            let mut j = 0;
            while j < i {
                let a = tiles[j];
                let b = tiles[i];
                assert!(
                    a.x != b.x || a.y != b.y || a.floor != b.floor,
                    "duplicate position"
                );
                j += 1;
            }
            i += 1;
        }
        tiles
    }
    array!(points, (u16, u16), point);
    array!(ranges, (i64, i64), range);
    array!(ids, u16, u16);
    array!(pairs, [u16; 2], ids);
    array!(stages, i64, i64);
    array!(masks, u8, u8);
}

#[cfg(test)]
mod tests {
    use super::Reader;

    #[test]
    #[should_panic(expected = "unexpected quest field")]
    fn duplicate_field_cannot_replace_a_missing_field() {
        let mut reader = Reader::new(r#"{"a":"first","a":"second"}"#);
        reader.field("a");
        reader.text();
        reader.field("b");
    }

    #[test]
    #[should_panic(expected = "duplicate quest entry")]
    fn repeated_track_is_refused() {
        Reader::new(r#"["same","same"]"#).texts::<2>();
    }

    #[test]
    #[should_panic(expected = "duplicate position")]
    fn duplicate_position_is_refused() {
        Reader::new("[[1,2,-3],[1,2,-3]]").positions::<2>();
    }

    #[test]
    #[should_panic(expected = "floor out of range")]
    fn oversized_floor_cannot_wrap() {
        Reader::new("[1,2,-129]").position();
    }
}
