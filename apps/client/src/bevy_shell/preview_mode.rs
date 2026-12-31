//! The mark of the offline HUD preview.
use bevy::prelude::*;
#[derive(Resource)]
pub(in crate::bevy_shell) struct Preview;

/// The fixture is independent of every saved character. All IDs are native actions.
pub(in crate::bevy_shell) const COMPACT: [&str; 8] = [
    "shell.skills",
    "battle",
    "shell.spells",
    "vip",
    "shell.quests",
    "tibia.quest_tracker",
    "prey",
    "shell.analysers",
];
