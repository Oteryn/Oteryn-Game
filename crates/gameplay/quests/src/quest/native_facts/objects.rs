//! Quest facts stored as one ordered JSON object with typed fields, for public
//! constants (including match patterns). Serde cannot run in const evaluation. Each
//! schema consumes its fields in declaration order, so missing, extra and repeated
//! fields fail the build. The token rules are those of the parent reader.

use super::same_key;
use crate::quest::world_callbacks::Position;

pub(in crate::quest) struct Reader(super::Reader, bool);

impl Reader {
    pub(in crate::quest) const fn new(text: &'static str) -> Self {
        Self(super::Reader::new(text), true)
    }

    const fn take(&mut self, byte: u8) {
        self.0.token(byte);
    }

    pub(in crate::quest) const fn field(&mut self, name: &str) {
        self.take(if self.1 { b'{' } else { b',' });
        self.1 = false;
        assert!(same_key(self.text(), name), "unexpected quest field");
        self.take(b':');
    }

    pub(in crate::quest) const fn finish(mut self) {
        self.take(b'}');
        self.0.finish();
    }

    pub(in crate::quest) const fn text(&mut self) -> &'static str {
        self.0.nonempty_text()
    }

    pub(in crate::quest) const fn u64(&mut self) -> u64 {
        let value = self.0.i128();
        assert!(
            value >= 0 && value <= u64::MAX as i128,
            "quest integer out of range"
        );
        value as u64
    }

    pub(in crate::quest) const fn numbers<const N: usize>(&mut self) -> [u64; N] {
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

    pub(in crate::quest) const fn texts<const N: usize>(&mut self) -> [&'static str; N] {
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
                assert!(!same_key(values[j], values[i]), "duplicate quest entry");
                j += 1;
            }
            i += 1;
        }
        self.take(b']');
        values
    }
}

macro_rules! facts {
    ($file:literal, $($name:ident: $ty:ty => $read:ident),+ $(,)?) => {
        struct Facts { $($name: $ty,)+ }
        const FACTS: Facts = {
            let mut reader = $crate::quest::native_facts::objects::Reader::new(include_str!(concat!(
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
pub(in crate::quest) use facts;

macro_rules! unsigned {
    ($ty:ident) => {
        pub(in crate::quest) const fn $ty(&mut self) -> $ty {
            let n = self.u64();
            assert!(n <= $ty::MAX as u64, "quest integer out of range");
            n as $ty
        }
    };
}

macro_rules! array {
    ($name:ident, $ty:ty, $read:ident) => {
        pub(in crate::quest) const fn $name<const N: usize>(&mut self) -> [$ty; N] {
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

impl Reader {
    unsigned!(u8);
    unsigned!(u16);
    unsigned!(u32);
    unsigned!(usize);

    pub(in crate::quest) const fn i64(&mut self) -> i64 {
        let value = self.0.i128();
        assert!(
            value >= i64::MIN as i128 && value <= i64::MAX as i128,
            "quest integer out of range"
        );
        value as i64
    }

    pub(in crate::quest) const fn i8(&mut self) -> i8 {
        let value = self.i64();
        assert!(
            value >= i8::MIN as i64 && value <= i8::MAX as i64,
            "floor out of range"
        );
        value as i8
    }

    pub(in crate::quest) const fn position(&mut self) -> Position {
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

    pub(in crate::quest) const fn positions<const N: usize>(&mut self) -> [Position; N] {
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
