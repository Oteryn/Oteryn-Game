//! Public quest constants are also used in patterns and const expressions by other crates.
//! Read their small profiles during const evaluation. Only ordered objects, non-empty
//! unescaped ASCII strings, bounded integers and fixed arrays are accepted. Consuming
//! each named field once and requiring EOF rejects missing, extra and duplicate fields.
//! Ordinary runtime documents use serde.
use super::world_callbacks::Position;

pub(super) struct Json(oteryn_gameplay_domain::domain::const_json::ConstJson);

impl Json {
    pub const fn new(input: &'static str) -> Self {
        Self(oteryn_gameplay_domain::domain::const_json::ConstJson::new(
            input,
        ))
    }
    pub const fn token(&mut self, byte: u8) {
        self.0.token(byte);
    }
    pub const fn field(&mut self, name: &str) {
        self.0.field(name);
    }
    pub const fn finish(self) {
        self.0.finish_object();
    }
    pub const fn text(&mut self) -> &'static str {
        let text = self.0.nonempty_text();
        let mut i = 0;
        while i < text.len() {
            assert!(text.as_bytes()[i] <= 126);
            i += 1;
        }
        text
    }
    pub const fn number(&mut self) -> i64 {
        let Ok(value) = i64::from_str_radix(self.0.integer(), 10) else {
            unreachable!()
        };
        value
    }

    pub const fn word(&mut self) -> u16 {
        let n = self.number();
        assert!(n >= 0 && n <= u16::MAX as i64);
        n as u16
    }

    pub const fn position(&mut self) -> Position {
        self.token(b'{');
        self.field("x");
        let x = self.word();
        self.token(b',');
        self.field("y");
        let y = self.word();
        self.token(b',');
        self.field("floor");
        let floor = self.floor();
        self.token(b'}');
        Position { x, y, floor }
    }

    pub const fn tile(&mut self) -> (u16, u16, i8) {
        let p = self.position();
        (p.x, p.y, p.floor)
    }

    pub const fn pair(&mut self) -> (u16, u16) {
        self.token(b'[');
        let x = self.word();
        self.token(b',');
        let y = self.word();
        self.token(b']');
        (x, y)
    }

    pub const fn triple(&mut self) -> (u16, u16, u16) {
        self.token(b'[');
        let x = self.word();
        self.token(b',');
        let y = self.word();
        self.token(b',');
        let z = self.word();
        self.token(b']');
        (x, y, z)
    }

    pub const fn unsigned(&mut self) -> u32 {
        let n = self.number();
        assert!(n >= 0 && n <= u32::MAX as i64);
        n as u32
    }

    pub const fn signed(&mut self) -> i32 {
        let n = self.number();
        assert!(n >= i32::MIN as i64 && n <= i32::MAX as i64);
        n as i32
    }

    pub const fn floor(&mut self) -> i8 {
        let n = self.number();
        assert!(n >= -15 && n <= 0);
        n as i8
    }

    pub const fn byte(&mut self) -> u8 {
        let n = self.word();
        assert!(n <= u8::MAX as u16);
        n as u8
    }
}

// The Rust declaration supplies the field names, scalar readers and fixed array lengths.
macro_rules! profile {
    ($file:literal; $($vis:vis $constant:ident: $ty:ty = $name:ident : $read:ident $( [ $len:literal ] )? ),+ $(,)?) => {
        struct Profile { $($name: $ty),+ }
        const PROFILE: Profile = {
            let mut json = $crate::quest::const_profile::Json::new(include_str!(concat!(
                env!("CARGO_MANIFEST_DIR"), "/../../../content/quests/native-mechanics/", $file
            )));
            let delimiter = b'{';
            $(
                json.token(delimiter);
                json.field(stringify!($name));
                let $name = $crate::quest::const_profile::profile!(@value json $read $($len)?);
                let delimiter = b',';
            )+
            let _ = delimiter;
            json.finish();
            Profile { $($name),+ }
        };
        $($vis const $constant: $ty = PROFILE.$name;)+
    };
    (@value $json:ident $read:ident) => { $json.$read() };
    (@value $json:ident $read:ident $len:literal) => {{
        $json.token(b'[');
        let mut values = [$json.$read(); $len];
        let mut i = 1;
        while i < $len {
            $json.token(b',');
            values[i] = $json.$read();
            i += 1;
        }
        $json.token(b']');
        values
    }};
}
pub(super) use profile;

crate::quest::const_profile::profile! { "key-families.json";
    pub(super) QUEST_PREFIX: &'static str = quest_prefix: text,
    pub(super) PROGRESS_PREFIX: &'static str = progress_prefix: text,
}

#[cfg(test)]
mod tests {
    use super::Json;

    #[test]
    fn malformed_constant_profiles_are_refused() {
        fn read(input: &'static str) -> u16 {
            let mut json = Json::new(input);
            json.token(b'{');
            json.field("tile");
            let value = json.word();
            json.finish();
            value
        }
        assert_eq!(read(r#"{"tile": 10}"#), 10);
        for bad in [
            r#"{"tile":1,"tile":2}"#,
            r#"{"tile":01}"#,
            r#"{"tile":65536}"#,
            r#"{"tile":-1}"#,
            r#"{"name":1}"#,
            r#"{"tile":1}[]"#,
        ] {
            assert!(std::panic::catch_unwind(|| read(bad)).is_err(), "{bad}");
        }
    }
}
