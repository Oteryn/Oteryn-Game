//! Every creature of the game that can be hunted.
pub(in crate::bevy_shell) struct Species {
    pub key: &'static str,
    pub name: &'static str,
    pub object: bool,
    pub look: u32,
}

pub(in crate::bevy_shell) const SPECIES: &[Species] =
    include!(concat!(env!("OUT_DIR"), "/prey_species.rs"));

pub(in crate::bevy_shell) fn species(key: &str) -> Option<&'static Species> {
    SPECIES
        .binary_search_by_key(&key, |s| s.key)
        .ok()
        .map(|i| &SPECIES[i])
}

pub(in crate::bevy_shell) fn species_names() -> impl Iterator<Item = (&'static str, &'static str)> {
    SPECIES.iter().map(|species| (species.key, species.name))
}

/// The name of a creature by its key in the shipped species list.
pub(in crate::bevy_shell) fn species_name(key: &str) -> Option<&'static str> {
    species(key).map(|species| species.name)
}
