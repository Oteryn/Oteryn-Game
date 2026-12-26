//! Public quest constants are also used in patterns and array lengths outside this crate.
//! Serde cannot run in const evaluation. For those tables only, read a fixed sequence
//! of named JSON fields at compile time. Missing, repeated, unknown or reordered fields
//! fail the build. Strings are nonempty and unescaped, numbers are decimal integers.
pub(super) struct Reader(pub(super) &'static str);

impl Reader {
    const fn space(&mut self) {
        while matches!(
            self.0.as_bytes().first(),
            Some(b' ' | b'\n' | b'\t' | b'\r')
        ) {
            self.0 = self.0.split_at(1).1;
        }
    }

    pub(super) const fn token(&mut self, token: &str) {
        self.space();
        let (head, rest) = self.0.split_at(token.len());
        let mut i = 0;
        while i < token.len() {
            assert!(
                head.as_bytes()[i] == token.as_bytes()[i],
                "unexpected quest field or delimiter"
            );
            i += 1;
        }
        self.0 = rest;
    }

    pub(super) const fn field(&mut self, name: &str) {
        self.space();
        let field = self.text();
        assert!(field.len() == name.len(), "unexpected quest field");
        let mut check = Self(field);
        check.token(name);
        self.token(":");
    }

    pub(super) const fn finish(self) {
        let mut rest = self;
        rest.token("}");
        rest.space();
        assert!(rest.0.is_empty());
    }

    pub(super) const fn text(&mut self) -> &'static str {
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

    pub(super) const fn boolean(&mut self) -> bool {
        self.space();
        let value = matches!(self.0.as_bytes().first(), Some(b't'));
        self.token(if value { "true" } else { "false" });
        value
    }

    pub(super) const fn number(&mut self) -> &'static str {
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

macro_rules! read {
    ($r:ident, bool) => { $r.boolean() };
    ($r:ident, Key) => { $r.text() };
    ($r:ident, Position) => {{
        let (x,y,floor) = $crate::quest::const_facts::read!($r, (u16,u16,i8));
        Position { x, y, floor }
    }};
    ($r:ident, ($first:tt, $($next:tt),+)) => {{
        $r.token("[");
        let values = ($crate::quest::const_facts::read!($r, $first), $({
            $r.token(",");
            $crate::quest::const_facts::read!($r, $next)
        }),+);
        $r.token("]");
        values
    }};
    ($r:ident, [$ty:tt; $n:literal]) => {{
        $r.token("[");
        let mut values = [$crate::quest::const_facts::read!($r, $ty); $n];
        let mut i = 1;
        while i < $n {
            $r.token(",");
            values[i] = $crate::quest::const_facts::read!($r, $ty);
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
pub(super) use read;

macro_rules! facts {
    ($json:expr, $first:ident: $first_ty:tt, $($name:ident: $ty:tt),+ $(,)?) => {
        type Key = &'static str;
        struct Facts { $first: $first_ty, $($name: $ty),+ }
        const DATA: Facts = {
            let mut reader = $crate::quest::const_facts::Reader($json);
            reader.token("{");
            reader.field(stringify!($first));
            let $first = $crate::quest::const_facts::read!(reader, $first_ty);
            $(
                reader.token(",");
                reader.field(stringify!($name));
                let $name = $crate::quest::const_facts::read!(reader, $ty);
            )+
            reader.finish();
            Facts { $first, $($name),+ }
        };
    };
}
pub(super) use facts;

#[cfg(test)]
mod tests {
    use super::Reader;

    #[test]
    #[should_panic(expected = "unexpected quest field")]
    fn duplicate_field_cannot_replace_the_next_field() {
        let mut reader = Reader(r#"{"first":1,"first":2}"#);
        reader.token("{");
        reader.field("first");
        reader.number();
        reader.token(",");
        reader.field("other");
    }
}
