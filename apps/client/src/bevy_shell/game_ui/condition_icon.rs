//! The picture and the count of one character condition.
use oteryn_client_ui::condition_status::icon_key;
#[derive(Clone, PartialEq, Eq)]
pub(in crate::bevy_shell) struct Icon {
    pub(in crate::bevy_shell) key: String,
    pub(in crate::bevy_shell) label: String,
    pub(in crate::bevy_shell) count: usize,
    pub(in crate::bevy_shell) capacity: Option<String>,
    pub(in crate::bevy_shell) hidden_on_bar: bool,
    pub(in crate::bevy_shell) cell: Option<u8>,
}

impl Icon {
    pub(in crate::bevy_shell) fn new(key: &str, label: &str, count: usize) -> Self {
        Self {
            key: key.into(),
            label: label.into(),
            count,
            capacity: None,
            hidden_on_bar: false,
            cell: state_cell(key),
        }
    }
}

/// The cell of a condition in the Tibia `player-state-flags` strip, by its player-state bit
/// (Poison 1 -> 0 ... Feared 1048576 -> 20; the new mana shield, Agony and Powerless sit at
/// 26-28), and the hunger cell 31. The taints pick their cell by level. The other conditions
/// have no cell and show a glyph.
fn state_cell(key: &str) -> Option<u8> {
    Some(match key {
        "Poison" => 0,
        "Burning" => 1,
        "Energy" => 2,
        "Drunk" => 3,
        "Paralysed" => 5,
        "Haste" => 6,
        "In Fight" => 7,
        "Drowning" => 8,
        "Freezing" => 9,
        "Dazzled" => 10,
        "Cursed" => 11,
        "Bleeding" => 15,
        "Intense Hex" => 17,
        "Rooted" => 19,
        "Feared" => 20,
        "Mana Shield" => 26,
        "Agony" => 27,
        "Powerless" => 28,
        "Hungry" => 31,
        _ => return None,
    })
}

/// The art slot key of a state: its `player-state-flags-<cell>` strip cell, else `condition-`
/// and the lowercase key with every other character turned into a dash.
pub(in crate::bevy_shell) fn slot_key(icon: &Icon) -> String {
    if let Some(cell) = icon.cell {
        return format!("player-state-flags-{cell}");
    }
    let slug: String = icon
        .key
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() {
                c.to_ascii_lowercase()
            } else {
                '-'
            }
        })
        .collect();
    format!("condition-{}", slug.trim_matches('-'))
}

/// The art slot of a condition by its number in the server's catalogue.
pub(in crate::bevy_shell) fn condition_art(icon: u8) -> &'static str {
    static SLOTS: std::sync::LazyLock<Vec<String>> = std::sync::LazyLock::new(|| {
        (0..=27)
            .map(|icon| {
                let key = icon_key(icon);
                slot_key(&Icon::new(key, key, 1))
            })
            .collect()
    });
    // The first one stands for a condition the client does not know.
    SLOTS
        .get(usize::from(icon))
        .or_else(|| SLOTS.first())
        .map_or("", String::as_str)
}
