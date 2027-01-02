//! The section `icons` of `ui.json`: which file of the player's folder is drawn for each picture
//! that the code names. A name stands for itself by default, and "" leaves the built-in look.
//! `slot/<key>` is an icon without a picture in the original client; a file there is drawn in it.
use crate::bevy_shell::ui::one_file::Section;
use std::{
    collections::BTreeMap,
    path::{Component, Path},
    sync::LazyLock,
};
#[cfg(test)]
pub(in crate::bevy_shell) mod tests;

pub type Map = BTreeMap<String, String>;
/// The start of a name that stands for an icon instead of a picture.
pub const SLOT: &str = "slot/";

static COMPILED: LazyLock<Map> =
    LazyLock::new(|| checked(Section::Icons.compiled()).unwrap_or_default());

/// The checked-in map. A test proves that it is valid.
pub fn compiled() -> &'static Map {
    &COMPILED
}

/// An edited section. What it leaves out stays as it is compiled in.
pub fn read(raw: &str) -> Result<Map, String> {
    let mut map = COMPILED.clone();
    map.extend(checked(raw)?);
    Ok(map)
}

fn checked(raw: &str) -> Result<Map, String> {
    let map: Map = serde_json::from_str(raw).map_err(|error| error.to_string())?;
    match map.iter().find(|(_, file)| !safe(file)) {
        Some((name, file)) => Err(format!(
            "{name}: {file:?} is no relative name of a .png file inside the folder"
        )),
        None => Ok(map),
    }
}

/// The reader of the folder also follows links and refuses a file outside of it.
fn safe(file: &str) -> bool {
    file.is_empty()
        || file.len() <= 256
            && file.to_ascii_lowercase().ends_with(".png")
            && !file.contains(|c: char| c == '\\' || c == ':' || c.is_control())
            && Path::new(file)
                .components()
                .all(|part| matches!(part, Component::Normal(_)))
}
