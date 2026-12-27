//! Generates the species damage-reflection lookup from the qualified creature profiles.
//! The dispatch build script stays std-only (`tools/repository/check_dispatch_pg_shards.py`
//! compiles it with plain `rustc`), so this module carries a minimal JSON reader.
use super::build_mechanics::emit_cargo_directive;
use std::collections::BTreeMap;
use std::error::Error;
use std::fmt::Write as _;
use std::path::Path;

enum Json {
    Null,
    Bool,
    Number(String),
    String(String),
    Array(Vec<Json>),
    Object(BTreeMap<String, Json>),
}

impl Json {
    fn get(&self, key: &str) -> Option<&Json> {
        match self {
            Json::Object(map) => map.get(key),
            _ => None,
        }
    }

    fn as_str(&self) -> Option<&str> {
        match self {
            Json::String(text) => Some(text),
            _ => None,
        }
    }

    fn as_array(&self) -> Option<&[Json]> {
        match self {
            Json::Array(items) => Some(items),
            _ => None,
        }
    }

    fn as_u64(&self) -> Option<u64> {
        match self {
            Json::Number(text) => text.parse().ok(),
            _ => None,
        }
    }

    fn path(&self, keys: &[&str]) -> Option<&Json> {
        keys.iter().try_fold(self, |value, key| value.get(key))
    }
}

struct Reader<'a> {
    bytes: &'a [u8],
    at: usize,
}

impl Reader<'_> {
    fn skip_space(&mut self) {
        while self.bytes.get(self.at).is_some_and(u8::is_ascii_whitespace) {
            self.at += 1;
        }
    }

    fn expect(&mut self, byte: u8) -> Result<(), Box<dyn Error>> {
        self.skip_space();
        if self.bytes.get(self.at) != Some(&byte) {
            return Err(format!("expected {:?} at byte {}", byte as char, self.at).into());
        }
        self.at += 1;
        Ok(())
    }

    fn literal(&mut self, text: &str, value: Json) -> Result<Json, Box<dyn Error>> {
        if !self.bytes[self.at..].starts_with(text.as_bytes()) {
            return Err(format!("invalid literal at byte {}", self.at).into());
        }
        self.at += text.len();
        Ok(value)
    }

    fn value(&mut self) -> Result<Json, Box<dyn Error>> {
        self.skip_space();
        match self.bytes.get(self.at).copied() {
            Some(b'{') => {
                self.at += 1;
                let mut map = BTreeMap::new();
                self.skip_space();
                if self.bytes.get(self.at) == Some(&b'}') {
                    self.at += 1;
                    return Ok(Json::Object(map));
                }
                loop {
                    self.skip_space();
                    let key = self.string()?;
                    self.expect(b':')?;
                    map.insert(key, self.value()?);
                    self.skip_space();
                    match self.bytes.get(self.at) {
                        Some(b',') => self.at += 1,
                        Some(b'}') => {
                            self.at += 1;
                            return Ok(Json::Object(map));
                        }
                        _ => return Err(format!("invalid object at byte {}", self.at).into()),
                    }
                }
            }
            Some(b'[') => {
                self.at += 1;
                let mut items = Vec::new();
                self.skip_space();
                if self.bytes.get(self.at) == Some(&b']') {
                    self.at += 1;
                    return Ok(Json::Array(items));
                }
                loop {
                    items.push(self.value()?);
                    self.skip_space();
                    match self.bytes.get(self.at) {
                        Some(b',') => self.at += 1,
                        Some(b']') => {
                            self.at += 1;
                            return Ok(Json::Array(items));
                        }
                        _ => return Err(format!("invalid array at byte {}", self.at).into()),
                    }
                }
            }
            Some(b'"') => Ok(Json::String(self.string()?)),
            Some(b't') => self.literal("true", Json::Bool),
            Some(b'f') => self.literal("false", Json::Bool),
            Some(b'n') => self.literal("null", Json::Null),
            Some(b'-' | b'0'..=b'9') => {
                let start = self.at;
                while self.bytes.get(self.at).is_some_and(|b| {
                    b.is_ascii_digit() || matches!(b, b'-' | b'+' | b'.' | b'e' | b'E')
                }) {
                    self.at += 1;
                }
                Ok(Json::Number(String::from_utf8(
                    self.bytes[start..self.at].to_vec(),
                )?))
            }
            _ => Err(format!("invalid value at byte {}", self.at).into()),
        }
    }

    fn string(&mut self) -> Result<String, Box<dyn Error>> {
        self.expect(b'"')?;
        let mut text = Vec::new();
        loop {
            let byte = *self.bytes.get(self.at).ok_or("unterminated string")?;
            self.at += 1;
            match byte {
                b'"' => return Ok(String::from_utf8(text)?),
                b'\\' => {
                    let escape = *self.bytes.get(self.at).ok_or("unterminated escape")?;
                    self.at += 1;
                    match escape {
                        b'"' | b'\\' | b'/' => text.push(escape),
                        b'b' => text.push(8),
                        b'f' => text.push(12),
                        b'n' => text.push(b'\n'),
                        b'r' => text.push(b'\r'),
                        b't' => text.push(b'\t'),
                        b'u' => {
                            let hex = self.bytes.get(self.at..self.at + 4).ok_or("short escape")?;
                            self.at += 4;
                            let unit = u32::from_str_radix(std::str::from_utf8(hex)?, 16)?;
                            // Surrogate pairs never occur in creature keys; keep the
                            // replacement character so other text still parses.
                            let ch = char::from_u32(unit).unwrap_or(char::REPLACEMENT_CHARACTER);
                            text.extend_from_slice(ch.to_string().as_bytes());
                        }
                        _ => return Err(format!("invalid escape at byte {}", self.at).into()),
                    }
                }
                _ => text.push(byte),
            }
        }
    }
}

fn parse(bytes: &[u8]) -> Result<Json, Box<dyn Error>> {
    let mut reader = Reader { bytes, at: 0 };
    let value = reader.value()?;
    reader.skip_space();
    if reader.at != bytes.len() {
        return Err(format!("trailing data at byte {}", reader.at).into());
    }
    Ok(value)
}

pub fn generate(root: &Path, out: &Path) -> Result<(), Box<dyn Error>> {
    let repo = root.join("../../..");
    let read = |path: &str| -> Result<Json, Box<dyn Error>> {
        let path = repo.join(path);
        emit_cargo_directive("rerun-if-changed", path.display());
        parse(&std::fs::read(path)?)
    };

    let manifest = read("content/spells.manifest.json")?;
    let profiles_path = manifest
        .path(&["creature_profiles", "path"])
        .and_then(Json::as_str)
        .ok_or("missing qualified creature profiles path")?;
    let profiles = read(&format!("content/{profiles_path}"))?;
    let mut lookup = String::from("match (definition, element) {\n");
    for record in profiles
        .get("records")
        .and_then(Json::as_array)
        .ok_or("missing creature profiles")?
    {
        let profile = record.get("profile").ok_or("missing creature profile")?;
        let creature = profile
            .path(&["target", "key"])
            .and_then(Json::as_str)
            .ok_or("missing creature key")?;
        let Some(rules) = profile
            .path(&["data", "profile", "details", "damage_reflection"])
            .and_then(Json::as_array)
        else {
            continue;
        };
        for rule in rules {
            let element = rule
                .get("damage_type")
                .and_then(Json::as_str)
                .ok_or("missing reflection element")?;
            let kind = match element {
                "physical" => "Physical",
                "fire" => "Fire",
                "earth" => "Earth",
                "energy" => "Energy",
                "ice" => "Ice",
                "holy" => "Holy",
                "death" => "Death",
                "life_drain" => "LifeDrain",
                "mana_drain" => "ManaDrain",
                "drowning" => "Drowning",
                _ => {
                    return Err(
                        format!("unknown reflection element {element} for {creature}").into(),
                    );
                }
            };
            let ratio = rule.get("percent").ok_or("missing reflection percent")?;
            let percent = ratio
                .get("numerator")
                .and_then(Json::as_u64)
                .ok_or("invalid reflection percent")?;
            if ratio.get("denominator").and_then(Json::as_u64) != Some(1) {
                return Err(format!("non-integral reflection percent for {creature}").into());
            }
            let percent = u32::try_from(percent)?;
            writeln!(
                lookup,
                "    (b{creature:?}, PlayerHitKind::{kind}) => {percent},"
            )?;
        }
    }
    lookup.push_str("    _ => 0,\n}\n");
    std::fs::write(out.join("monster_reflection_lookup.rs"), lookup)?;
    Ok(())
}
