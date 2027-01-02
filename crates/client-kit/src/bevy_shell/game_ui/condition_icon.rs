//! The picture and the count of one character condition.
use oteryn_client_ui::condition_status::icon_key;
#[derive(Clone, PartialEq, Eq)]
pub struct Icon {
    pub key: String,
    pub label: String,
    pub count: usize,
    pub capacity: Option<String>,
    pub hidden_on_bar: bool,
    pub cell: Option<u8>,
}

impl Icon {
    pub fn new(key: &str, label: &str, count: usize) -> Self {
        Self {
            key: key.into(),
            label: label.into(),
            count,
            capacity: None,
            hidden_on_bar: false,
            cell: state_cell(key),
        }
    }

    /// Whether Tibia has a picture of this state. Its bars show no other ones.
    pub fn has_picture(&self) -> bool {
        self.cell.is_some() || self.key == RESTING || SKULLS.contains(&self.key.as_str())
    }

    /// The character's own skull, by its number on the wire.
    pub fn skull(value: u8) -> Option<Self> {
        let key = SKULLS.get(usize::from(value).checked_sub(1)?)?;
        Some(Self::new(key, key, 1))
    }
}

/// The state with a picture outside the strip.
const RESTING: &str = "Resting Area";

/// The skulls in the order of the wire and of Tibia's strip.
const SKULLS: [&str; 6] = [
    "Skull yellow",
    "Skull green",
    "Skull white",
    "Skull red",
    "Skull black",
    "Skull orange",
];

/// The cell of a condition in the Tibia `player-state-flags` strip, by its player-state bit
/// (Poison 1 -> 0 ... Feared 1048576 -> 20; the new mana shield, Agony and Powerless sit at
/// 26-28), and the hunger cell 31. The taints pick their cell by level. The other conditions
/// have no picture in Tibia, whose bar does not show them.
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
        // Tibia calls both of them "strengthened".
        "Attributes" | "Skill bonus" => 12,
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
pub fn slot_key(icon: &Icon) -> String {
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

/// What a state does, `Icons` in modules/gamelib/player.lua of the reference client.
pub fn state_sentence(key: &str) -> Option<&'static str> {
    let (en, pl) = match key {
        "Poison" => ("You are poisoned", "Trucizna działa na ciebie"),
        "Burning" => ("You are burning", "Płoniesz"),
        "Energy" => ("You are electrified", "Razi cię prąd"),
        "Bleeding" => ("You are bleeding", "Krwawisz"),
        "Agony" => ("You are in agony", "Cierpisz agonię"),
        "Powerless" => ("You are powerless", "Nie masz mocy"),
        "Rooted" => ("You are rooted", "Nie możesz ruszyć się z miejsca"),
        "Feared" => ("You are feared", "Ogarnia cię strach"),
        "Drunk" => ("You are drunk", "Alkohol działa na ciebie"),
        "Mana Shield" => (
            "You are protected by a magic shield",
            "Chroni cię magiczna tarcza",
        ),
        "Paralysed" => ("You are paralysed", "Paraliż cię spowalnia"),
        "Haste" => ("You are hasted", "Poruszasz się szybciej"),
        "In Fight" => (
            "You may not logout during a fight",
            "Nie możesz wylogować się podczas walki",
        ),
        "Drowning" => ("You are drowning", "Toniesz"),
        "Freezing" => ("You are freezing", "Zamarzasz"),
        "Dazzled" => ("You are dazzled", "Oślepia cię światło"),
        "Cursed" => ("You are cursed", "Ciąży na tobie klątwa"),
        "Attributes" | "Skill bonus" => ("You are strengthened", "Masz wzmocnienie"),
        "Resting Area" => (
            "You are within a resting area",
            "Jesteś w strefie odpoczynku",
        ),
        "Hungry" => ("You are hungry", "Dokucza ci głód"),
        "Skull yellow" => ("You have a yellow skull", "Masz żółtą czaszkę"),
        "Skull green" => ("You are a member of a party", "Należysz do drużyny"),
        "Skull white" => (
            "You have attacked an unmarked player",
            "Zaatakowałeś(-aś) nieoznaczonego gracza",
        ),
        "Skull red" => (
            "You have killed too many unmarked players",
            "Zabiłeś(-aś) zbyt wielu nieoznaczonych graczy",
        ),
        "Skull black" => ("You have a black skull", "Masz czarną czaszkę"),
        "Skull orange" => ("You have an orange skull", "Masz pomarańczową czaszkę"),
        _ => return None,
    };
    Some(crate::bevy_shell::gameplay_dialogs::popup::context_caption(
        en, pl,
    ))
}

/// The art slot of a condition by its number in the server's catalogue, when Tibia has a picture
/// of it.
pub fn condition_art(icon: u8) -> Option<&'static str> {
    static SLOTS: std::sync::LazyLock<Vec<Option<String>>> = std::sync::LazyLock::new(|| {
        (0..=27)
            .map(|icon| {
                let key = icon_key(icon);
                let icon = Icon::new(key, key, 1);
                icon.has_picture().then(|| slot_key(&icon))
            })
            .collect()
    });
    SLOTS.get(usize::from(icon))?.as_deref()
}
