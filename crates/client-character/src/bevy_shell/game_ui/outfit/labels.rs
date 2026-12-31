//! Player-facing names of outfits, mounts and controls.
use super::*;

// Only format the label. The original catalogue key is required for server edits.
pub fn appearance_name(key: &str) -> String {
    if !key.starts_with("oteryn:") {
        return key.to_owned();
    }
    let slug = key.rsplit(['.', ':', '/']).next().unwrap_or_default();
    let slug = slug
        .strip_suffix("_outfits")
        .or_else(|| slug.strip_suffix("_outfit"))
        .unwrap_or(slug);
    let name = slug
        .split(['_', '-'])
        .filter_map(|word| {
            let mut chars = word.chars();
            Some(format!(
                "{}{}",
                chars.next()?.to_uppercase(),
                chars.as_str()
            ))
        })
        .collect::<Vec<_>>()
        .join(" ");
    caption(&name).to_owned()
}

// Aliases can represent different allowed addons. Number collisions in catalogue order,
// before filtering, so the preview and list keep the same names after a search.
pub fn outfit_labels(panel: &Panel) -> std::collections::BTreeMap<&str, String> {
    let mut groups = std::collections::BTreeMap::<String, Vec<&str>>::new();
    for key in outfits(panel) {
        groups.entry(appearance_name(key)).or_default().push(key);
    }
    let mut labels = std::collections::BTreeMap::new();
    for (name, keys) in groups {
        for (index, key) in keys.iter().enumerate() {
            labels.insert(
                *key,
                if keys.len() > 1 {
                    format!("{} ({})", name, index + 1)
                } else {
                    name.clone()
                },
            );
        }
    }
    labels
}

pub fn caption(label: &str) -> &str {
    use oteryn_client_ui::localization::{Language, current};
    if current() != Language::Pl {
        return label;
    }
    match label {
        "Local outfit artwork unavailable" => "Brak lokalnej grafiki stroju",
        "Barbarian" => "Barbarzyńca",
        "Citizen" => "Mieszczanin",
        "Knight" => "Rycerz",
        "Hunter" => "Łowca",
        "Mage" => "Mag",
        "Monk" => "Mnich",
        "Wizard" => "Czarodziej",
        "Oriental" => "Strój orientalny",
        "Assassin" => "Zabójca",
        "Pirate" => "Pirat",
        "Shaman" => "Szaman",
        "Norseman" => "Nord",
        "Nightmare" => "Koszmar",
        "Jester" => "Błazen",
        "Brotherhood" => "Bractwo",
        "Demon Hunter" => "Łowca demonów",
        "Noblewoman" => "Szlachcianka",
        "Newly Wed" => "Nowożeńcy",
        "Horse" => "Koń",
        "Druid" => "Druid",
        "Warrior" => "Wojownik",
        "Nobleman" => "Szlachcic",
        "Summoner" => "Przywoływacz",
        "Sorcerer" => "Czarnoksiężnik",
        "Paladin" => "Paladyn",
        "Mount: on" => "Jazda: tak",
        "Mount: off" => "Jazda: nie",
        "Addon" => "Dodatek",
        "on" => "tak",
        "off" => "nie",
        "Create preset" => "Utwórz zestaw",
        "Update preset" => "Aktualizuj zestaw",
        "Rename preset" => "Zmień nazwę zestawu",
        "Delete preset" => "Usuń zestaw",
        "Reload familiars" => "Odśwież towarzyszy",
        "Saving familiar…" => "Zapisywanie towarzysza…",
        "Loading owned familiars…" => "Wczytywanie towarzyszy…",
        "The server refused the familiar change" => "Serwer odrzucił zmianę towarzysza",
        "Owned familiars are unavailable" => "Towarzysze są niedostępni",
        "Invalid familiar appearance reply" => "Nieprawidłowa odpowiedź o wyglądzie towarzysza",
        "No owned familiars" => "Brak towarzyszy",
        "Owned familiars" => "Twoi towarzysze",
        "Show owned appearances" => "Pokaż posiadane",
        "Show all appearances" => "Pokaż wszystkie",
        "Hide title" => "Ukryj tytuł",
        "Show title" => "Pokaż tytuł",
        "Previous gallery page" => "Poprzednia strona",
        "Next gallery page" => "Następna strona",
        "Browse owned appearances" => "Przeglądaj posiadane",
        "Browse familiars" => "Przeglądaj towarzyszy",
        "Hide familiar" => "Ukryj towarzysza",
        "Show familiar" => "Pokaż towarzysza",
        "No owned appearances found" => "Brak posiadanych wyglądów",
        "Full appearance catalogue unavailable" => "Pełny katalog jest niedostępny",
        "Source" => "Źródło",
        "All" => "Wszystkie",
        "Starter" => "Początkowe",
        "Store" => "Sklep",
        "Quest" => "Misja",
        "Item" => "Przedmiot",
        "Task Board" => "Tablica zadań",
        "Taming" => "Oswajanie",
        "Familiar Grant" => "Przyznany towarzysz",
        "Owned" => "Posiadane",
        "not owned" => "nieposiadane",
        "saved" => "zapisano",
        "selected" => "wybrano",
        "Customise Character" => "Wygląd postaci",
        "Preview" => "Podgląd",
        "Search" => "Szukaj",
        "Outfit" => "Strój",
        "Mount" => "Wierzchowiec",
        "Ride" => "Jazda",
        "Familiar" => "Towarzysz",
        "Presets" => "Zestawy",
        "Change Appearance" => "Zmiana wyglądu",
        "Configure" => "Ustawienia",
        "Filter" => "Filtr",
        "Only mine" => "Tylko moje",
        "Preset" => "Zestaw",
        "Show bars" => "Pokaż paski",
        "Head" => "Głowa",
        "Primary" => "Podstawowy",
        "Secondary" => "Dodatkowy",
        "Detail" => "Detale",
        "No mount" => "Bez wierzchowca",
        "Hide floor" => "Ukryj podłogę",
        "Show floor" => "Pokaż podłogę",
        "Hide character" => "Ukryj postać",
        "Show character" => "Pokaż postać",
        "Hide mount" => "Ukryj wierzchowca",
        "Show mount" => "Pokaż wierzchowca",
        "Turn left" => "Obróć w lewo",
        "Turn right" => "Obróć w prawo",
        "Movement on" => "Włącz ruch",
        "Movement off" => "Wyłącz ruch",
        "Cancel" => "Anuluj",
        "This character cannot wear that preset." => "Ta postać nie może założyć tego zestawu.",
        "You cannot keep more than 64 presets." => "Nie możesz mieć więcej niż 64 zestawy.",
        "Enter a name for the preset." => "Podaj nazwę zestawu.",
        "This name is too long or has forbidden characters." => {
            "Nazwa jest za długa albo ma niedozwolone znaki."
        }
        "Another preset already has this name." => "Inny zestaw ma już taką nazwę.",
        _ => label,
    }
}
