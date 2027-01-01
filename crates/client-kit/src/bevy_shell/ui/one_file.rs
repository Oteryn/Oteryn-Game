//! The one configuration file of the interface: `ui.json`. Its section `sizes` holds the window
//! sizes, `look` the look of named nodes, `windows` the structure of windows and `icons` the
//! picture of every icon. It is compiled in; a `live-ui` build also follows its edits.
//!
//! The file is cut into the raw text of its sections, so each has a parser of its own and a
//! mistake in one of them does not stop the others.
use serde::de::IgnoredAny;
use std::{collections::BTreeMap, ops::Range, sync::LazyLock};
#[cfg(test)]
mod tests;

#[cfg(any(test, feature = "live-ui"))]
pub const NAME: &str = "ui.json";
const FILE: &str = include_str!("ui.json");

/// A part of the file that is read on its own.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Section {
    Sizes,
    Look,
    Windows,
    Icons,
}
const SECTIONS: [Section; 4] = [
    Section::Sizes,
    Section::Look,
    Section::Windows,
    Section::Icons,
];

/// The place of each section in a file, in the order of [`SECTIONS`].
type Places = [Option<Range<usize>>; 4];

impl Section {
    pub const fn name(self) -> &'static str {
        match self {
            Self::Sizes => "sizes",
            Self::Look => "look",
            Self::Windows => "windows",
            Self::Icons => "icons",
        }
    }

    /// The text of the section in the checked-in file. A test proves that it has all of them.
    pub fn compiled(self) -> &'static str {
        static PLACES: LazyLock<Places> = LazyLock::new(|| split(FILE).unwrap_or_default());
        PLACES
            .get(self as usize)
            .cloned()
            .flatten()
            .and_then(|place| FILE.get(place))
            .unwrap_or("{}")
    }

    /// Where the section stands in `raw`, or `None` when `raw` leaves it out.
    #[cfg(any(test, feature = "live-ui"))]
    pub fn place(self, raw: &str) -> Result<Option<Range<usize>>, String> {
        Ok(split(raw)?.get(self as usize).cloned().flatten())
    }

    /// `raw` with `text` as this section; every other byte stays.
    #[cfg(any(test, feature = "live-ui"))]
    pub fn replaced(self, raw: &str, text: &str) -> Result<String, String> {
        match self.place(raw)? {
            Some(place) => Ok(splice(raw, place, text)),
            None => add_entry(raw, "", self.name(), text),
        }
    }

    /// The name that the section had as a file of its own.
    #[cfg(any(test, feature = "live-ui"))]
    fn old_file(self) -> Option<&'static str> {
        match self {
            Self::Sizes => Some("window_sizes.json"),
            Self::Look => Some("widget_defaults.json"),
            Self::Windows => Some("windows.json"),
            Self::Icons => None,
        }
    }

    #[cfg(any(test, feature = "live-ui"))]
    fn check(self, raw: &str) -> Result<(), String> {
        use super::{toolbar::widget_styles, window_layout::sizes, window_tree};
        match self {
            Self::Sizes => sizes::parse(raw).map(drop),
            Self::Look => widget_styles::read(raw).map(drop),
            Self::Windows => window_tree::read(raw).map(drop),
            Self::Icons => crate::bevy_shell::local_art::icons::read(raw).map(drop),
        }
    }
}

/// The sections of a whole file. An unknown or repeated one is a mistake of the whole file.
fn split(raw: &str) -> Result<Places, String> {
    let mut places = Places::default();
    for (name, place) in entries(raw)? {
        let found = SECTIONS
            .iter()
            .position(|section| section.name() == name)
            .and_then(|index| places.get_mut(index))
            .ok_or_else(|| format!("there is no section {name}"))?;
        if found.replace(place).is_some() {
            return Err(format!("the section {name} stands twice"));
        }
    }
    Ok(places)
}

/// The names of a JSON object with the place of each value, in the order of the text.
pub fn entries(raw: &str) -> Result<Vec<(String, Range<usize>)>, String> {
    let wrong = |error: serde_json::Error| error.to_string();
    // The rest relies on valid JSON with an object on the outside.
    serde_json::from_str::<BTreeMap<String, IgnoredAny>>(raw).map_err(wrong)?;
    let bytes = raw.as_bytes();
    let mut entries = Vec::new();
    let mut at = after_space(bytes, 0) + 1;
    loop {
        at = after_space(bytes, at);
        if bytes.get(at) != Some(&b'"') {
            return Ok(entries);
        }
        let end = value_end(bytes, at);
        let name = serde_json::from_str(raw.get(at..end).unwrap_or_default()).map_err(wrong)?;
        let colon = after_space(bytes, end);
        let start = after_space(bytes, colon + 1);
        let end = value_end(bytes, start);
        entries.push((name, start..end));
        // The comma, or the closing brace, after which no name follows.
        at = after_space(bytes, end) + 1;
    }
}

fn after_space(bytes: &[u8], from: usize) -> usize {
    bytes
        .iter()
        .skip(from)
        .position(|byte| !byte.is_ascii_whitespace())
        .map_or(bytes.len(), |skipped| from + skipped)
}

/// The end of the valid JSON value that starts at `from`.
fn value_end(bytes: &[u8], from: usize) -> usize {
    let mut depth = 0_usize;
    let mut text = false;
    let mut escaped = false;
    for (at, byte) in bytes.iter().enumerate().skip(from) {
        if text {
            match byte {
                _ if escaped => escaped = false,
                b'\\' => escaped = true,
                b'"' => {
                    text = false;
                    if depth == 0 {
                        return at + 1;
                    }
                }
                _ => {}
            }
            continue;
        }
        match byte {
            b'"' => text = true,
            b'{' | b'[' => depth += 1,
            b'}' | b']' if depth > 0 => {
                depth -= 1;
                if depth == 0 {
                    return at + 1;
                }
            }
            b'}' | b']' | b',' | b' ' | b'\t' | b'\r' | b'\n' if depth == 0 => return at,
            _ => {}
        }
    }
    bytes.len()
}

#[cfg(any(test, feature = "live-ui"))]
pub fn splice(raw: &str, place: Range<usize>, text: &str) -> String {
    let before = raw.get(..place.start).unwrap_or_default();
    let after = raw.get(place.end..).unwrap_or_default();
    format!("{before}{text}{after}")
}

/// The object `raw` with one more entry on a line of its own, after the present ones.
#[cfg(any(test, feature = "live-ui"))]
pub fn add_entry(raw: &str, indent: &str, name: &str, text: &str) -> Result<String, String> {
    let name = serde_json::to_string(name).map_err(|error| error.to_string())?;
    let entry = format!("\n{indent}{name}: {text}");
    Ok(match entries(raw)?.pop() {
        Some((_, last)) => splice(raw, last.end..last.end, &format!(",{entry}")),
        None => format!("{{{entry}\n}}"),
    })
}

/// A whole file for `folder`: the compiled sections, or those of the separate files that an
/// older client left there, as long as they are still valid. Those files stay as they are.
#[cfg(any(test, feature = "live-ui"))]
pub fn compose(folder: &std::path::Path) -> String {
    let old = |section: Section| {
        let path = folder.join(section.old_file()?);
        let raw = match super::live_file::read_bounded(&path) {
            Err(_) if !path.exists() => return None,
            raw => raw,
        };
        match raw.and_then(|raw| section.check(&raw).map(|()| raw.trim().to_owned())) {
            Ok(raw) => Some(raw),
            Err(error) => {
                bevy::log::warn!("Cannot take over {}: {error}", path.display());
                None
            }
        }
    };
    let sections: Vec<_> = SECTIONS
        .iter()
        .map(|section| {
            let text = old(*section).unwrap_or_else(|| section.compiled().to_owned());
            format!("\"{}\": {text}", section.name())
        })
        .collect();
    format!("{{\n{}\n}}\n", sections.join(",\n\n"))
}
