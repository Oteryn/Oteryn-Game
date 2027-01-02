//! Compile-time reader of embedded JSON tables.
//!
//! A table that callers use as a constant (slice constants, array sizes, movement lookups) is
//! decoded while its crate compiles. A malformed document stops the build, so the server has no
//! decode step at start and no first use inside a tick, and a lookup reads plain constant data.
//! The grammar is strict: the declared fields in the declared order, exact array lengths,
//! unescaped strings and decimal integers within the destination type.

/// A copy keeps its own position, so a caller can count an array before it reads the rows.
#[derive(Clone, Copy)]
pub struct ConstJson {
    json: &'static str,
    at: usize,
}

impl ConstJson {
    pub const fn new(json: &'static str) -> Self {
        Self { json, at: 0 }
    }

    /// The next byte that is not white space; it is not consumed.
    const fn peek(&mut self) -> u8 {
        let bytes = self.json.as_bytes();
        while matches!(bytes[self.at], b' ' | b'\n' | b'\r' | b'\t') {
            self.at += 1;
        }
        bytes[self.at]
    }

    pub const fn token(&mut self, token: u8) {
        assert!(self.peek() == token, "unexpected JSON delimiter");
        self.at += 1;
    }

    const fn word(&mut self, word: &str) {
        let bytes = self.json.as_bytes();
        let word = word.as_bytes();
        let mut index = 0;
        while index < word.len() {
            assert!(
                bytes[self.at + index] == word[index],
                "unexpected JSON word"
            );
            index += 1;
        }
        self.at += word.len();
    }

    pub const fn text(&mut self) -> &'static str {
        self.token(b'"');
        let bytes = self.json.as_bytes();
        let start = self.at;
        while bytes[self.at] != b'"' {
            assert!(
                bytes[self.at] >= b' ' && bytes[self.at] != b'\\',
                "escaped JSON text"
            );
            self.at += 1;
        }
        let value = self.json.split_at(self.at).0.split_at(start).1;
        self.at += 1;
        value
    }

    /// Exactly this text, such as a schema name.
    pub const fn literal(&mut self, text: &str) {
        self.token(b'"');
        self.word(text);
        self.word("\"");
    }

    /// The first field of an object, up to its value.
    pub const fn field(&mut self, name: &str) {
        self.literal(name);
        self.token(b':');
    }

    /// A later field of an object, up to its value.
    pub const fn next_field(&mut self, name: &str) {
        self.token(b',');
        self.field(name);
    }

    /// Move to array element `index`; every element but the first follows a comma.
    pub const fn element(&mut self, index: usize) {
        if index > 0 {
            self.token(b',');
        }
    }

    /// Skip an array and return its length.
    pub const fn skip_array(&mut self) -> usize {
        self.token(b'[');
        if self.peek() == b']' {
            self.at += 1;
            return 0;
        }
        let mut length = 1;
        let mut depth = 0;
        loop {
            match self.peek() {
                b'"' => {
                    self.text();
                    continue;
                }
                b'[' | b'{' => depth += 1,
                b']' if depth == 0 => {
                    self.at += 1;
                    return length;
                }
                b']' | b'}' => depth -= 1,
                b',' if depth == 0 => length += 1,
                _ => {}
            }
            self.at += 1;
        }
    }

    pub const fn nonempty_text(&mut self) -> &'static str {
        let value = self.text();
        assert!(!value.is_empty(), "empty JSON text");
        value
    }

    pub const fn integer(&mut self) -> &'static str {
        let negative = self.peek() == b'-';
        let start = self.at;
        if negative {
            self.at += 1;
        }
        let digits = self.at;
        let bytes = self.json.as_bytes();
        while self.at < bytes.len() && bytes[self.at].is_ascii_digit() {
            self.at += 1;
        }
        assert!(
            self.at > digits && (bytes[digits] != b'0' || self.at == digits + 1),
            "decimal JSON integer expected"
        );
        self.json.split_at(self.at).0.split_at(start).1
    }

    pub const fn i128(&mut self) -> i128 {
        let Ok(value) = i128::from_str_radix(self.integer(), 10) else {
            unreachable!()
        };
        value
    }

    const fn unsigned(&mut self, maximum: u64) -> u64 {
        let Ok(value) = u64::from_str_radix(self.integer(), 10) else {
            unreachable!()
        };
        assert!(value <= maximum, "JSON integer out of range");
        value
    }

    pub const fn finish_object(mut self) {
        self.token(b'}');
        self.finish();
    }

    pub const fn u8(&mut self) -> u8 {
        self.unsigned(u8::MAX as u64) as u8
    }

    pub const fn u16(&mut self) -> u16 {
        self.unsigned(u16::MAX as u64) as u16
    }

    pub const fn u32(&mut self) -> u32 {
        self.unsigned(u32::MAX as u64) as u32
    }

    pub const fn u64(&mut self) -> u64 {
        self.unsigned(u64::MAX)
    }

    pub const fn optional_u16(&mut self) -> Option<u16> {
        if self.peek() == b'n' {
            self.word("null");
            None
        } else {
            Some(self.u16())
        }
    }

    pub const fn boolean(&mut self) -> bool {
        if self.peek() == b't' {
            self.word("true");
            true
        } else {
            self.word("false");
            false
        }
    }

    /// Require that only white space follows the document.
    pub const fn finish(self) {
        let bytes = self.json.as_bytes();
        let mut at = self.at;
        while at < bytes.len() {
            assert!(
                matches!(bytes[at], b' ' | b'\n' | b'\r' | b'\t'),
                "text after the JSON document"
            );
            at += 1;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::ConstJson;

    #[test]
    fn signed_and_unsigned_numbers_consume_exactly_one_integer() {
        let mut input = ConstJson::new("[-15,0,18446744073709551615]");
        input.token(b'[');
        assert_eq!(input.i128(), -15);
        input.token(b',');
        assert_eq!(input.u8(), 0);
        input.token(b',');
        assert_eq!(input.u64(), u64::MAX);
        input.token(b']');
        input.finish();
        for bad in ["01", "-01", "- 1", "1.0", "1e2", "+3", "-"] {
            assert!(
                std::panic::catch_unwind(|| {
                    let mut input = ConstJson::new(bad);
                    input.i128();
                    input.finish();
                })
                .is_err(),
                "{bad}"
            );
        }
    }

    #[test]
    fn reads_the_declared_document() {
        let mut json = ConstJson::new(
            "{ \"name\": \"Ünit\",\n \"rows\": [[1, null], [255, 7]], \"flag\": false }\n",
        );
        json.token(b'{');
        json.field("name");
        assert_eq!(json.text(), "Ünit");
        json.next_field("rows");
        json.token(b'[');
        for (index, expected) in [(1, None), (255, Some(7))].into_iter().enumerate() {
            json.element(index);
            json.token(b'[');
            let number = json.u8();
            json.token(b',');
            assert_eq!((number, json.optional_u16()), expected);
            json.token(b']');
        }
        json.token(b']');
        json.next_field("flag");
        assert!(!json.boolean());
        json.token(b'}');
        json.finish();
    }

    #[test]
    fn counts_the_elements_of_a_skipped_array() {
        for (document, length) in [
            ("[]", 0),
            ("[[1, 2], [3, 4]]", 2),
            ("[{\"a\": \"],\"}, 5]", 2),
        ] {
            let mut json = ConstJson::new(document);
            assert_eq!(json.skip_array(), length);
            json.finish();
        }
    }

    #[test]
    #[should_panic(expected = "JSON integer out of range")]
    fn refuses_a_number_outside_its_type() {
        ConstJson::new("256 ").u8();
    }

    #[test]
    #[should_panic(expected = "unexpected JSON word")]
    fn refuses_an_unknown_field() {
        ConstJson::new("\"other\": 1").field("names");
    }

    #[test]
    #[should_panic(expected = "text after the JSON document")]
    fn refuses_a_second_document() {
        let mut json = ConstJson::new("1 2");
        json.u8();
        json.finish();
    }
}
