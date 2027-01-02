//! Every creature of the game that can be hunted.
pub struct Species {
    pub key: &'static str,
    pub name: &'static str,
    pub object: bool,
    pub look: u32,
}

pub const SPECIES: &[Species] = include!(concat!(env!("OUT_DIR"), "/prey_species.rs"));

pub fn species(key: &str) -> Option<&'static Species> {
    SPECIES
        .binary_search_by_key(&key, |s| s.key)
        .ok()
        .map(|i| &SPECIES[i])
}

pub fn species_names() -> impl Iterator<Item = (&'static str, &'static str)> {
    SPECIES.iter().map(|species| (species.key, species.name))
}

/// The name of a creature as the player reads it, also of one that the list does not hold.
pub fn race_name(key: &str) -> String {
    if let Some(name) = species_name(key) {
        return name.to_owned();
    }
    let words = key.strip_prefix("oteryn:creature.").unwrap_or(key);
    let words = words.split(['_', ' ']).filter(|word| !word.is_empty());
    let words: Vec<String> = words
        .map(|word| {
            let mut letters = word.chars();
            letters.next().map_or_else(String::new, |first| {
                first.to_uppercase().chain(letters).collect()
            })
        })
        .collect();
    words.join(" ")
}

/// The name of a creature by its key in the shipped species list.
pub fn species_name(key: &str) -> Option<&'static str> {
    species(key).map(|species| species.name)
}
