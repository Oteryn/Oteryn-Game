//! Public quest constants are also used in patterns and array lengths outside this crate.
//! Serde cannot run in const evaluation. For those tables only, read a fixed sequence
//! of named JSON fields at compile time. Missing, repeated, unknown or reordered fields
//! fail the build. Strings are nonempty and unescaped, numbers are decimal integers.
pub(super) use oteryn_gameplay_domain::domain::const_json::ConstJson as Reader;

macro_rules! read {
    ($r:ident, bool) => { $r.boolean() };
    ($r:ident, Key) => { $r.nonempty_text() };
    ($r:ident, Position) => {{
        let (x,y,floor) = $crate::quest::const_facts::read!($r, (u16,u16,i8));
        Position { x, y, floor }
    }};
    ($r:ident, ($first:tt, $($next:tt),+)) => {{
        $r.token(b'[');
        let values = ($crate::quest::const_facts::read!($r, $first), $({
            $r.token(b',');
            $crate::quest::const_facts::read!($r, $next)
        }),+);
        $r.token(b']');
        values
    }};
    ($r:ident, [$ty:tt; $n:literal]) => {{
        $r.token(b'[');
        let mut values = [$crate::quest::const_facts::read!($r, $ty); $n];
        let mut i = 1;
        while i < $n {
            $r.token(b',');
            values[i] = $crate::quest::const_facts::read!($r, $ty);
            i += 1;
        }
        $r.token(b']');
        values
    }};
    ($r:ident, $ty:ident) => {{
        let Ok(value) = <$ty>::from_str_radix($r.integer(), 10) else {
            unreachable!()
        };
        value
    }};
}
pub(super) use read;

macro_rules! facts {
    ($json:expr, $first:ident: $first_ty:tt, $($name:ident: $ty:tt),+ $(,)?) => {
        type Key = &'static str;
        struct Facts { $first: $first_ty, $($name: $ty),+ }
        const DATA: Facts = {
            let mut reader = $crate::quest::const_facts::Reader::new($json);
            reader.token(b'{');
            reader.field(stringify!($first));
            let $first = $crate::quest::const_facts::read!(reader, $first_ty);
            $(
                reader.token(b',');
                reader.field(stringify!($name));
                let $name = $crate::quest::const_facts::read!(reader, $ty);
            )+
            reader.finish_object();
            Facts { $first, $($name),+ }
        };
    };
}
pub(super) use facts;

#[cfg(test)]
mod tests {
    use super::Reader;

    #[test]
    #[should_panic(expected = "unexpected JSON word")]
    fn duplicate_field_cannot_replace_the_next_field() {
        let mut reader = Reader::new(r#"{"first":1,"first":2}"#);
        reader.token(b'{');
        reader.field("first");
        reader.integer();
        reader.token(b',');
        reader.field("other");
    }
}
