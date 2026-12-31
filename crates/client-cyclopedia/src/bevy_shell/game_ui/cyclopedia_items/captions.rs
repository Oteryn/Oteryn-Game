use oteryn_client_ui::localization::{Language, current};

/// The words of the tab and of the item facts the server names in English.
pub fn caption(key: &str) -> &str {
    if current() != Language::Pl {
        return key;
    }
    match key {
        "Categories" => "Kategorie",
        "Level" => "Poziom",
        "Voc." => "Prof.",
        "Items" => "Przedmioty",
        "All" => "Wszystkie",
        "None" => "Bez klasy",
        "Class 1" => "Klasa 1",
        "Class 2" => "Klasa 2",
        "Class 3" => "Klasa 3",
        "Class 4" => "Klasa 4",
        "Search" => "Szukaj",
        "The list is full. Type more of the name to see the other items" => {
            "Lista jest pełna. Wpisz więcej z nazwy, aby zobaczyć pozostałe przedmioty"
        }
        "No items found" => "Nie znaleziono przedmiotów",
        "The list is full. Search for a name to find the other items." => {
            "Lista jest pełna. Wyszukaj nazwę, aby znaleźć pozostałe przedmioty."
        }
        "Waiting for the server" => "Oczekiwanie na serwer…",
        "The item catalogue is unavailable in this session" => {
            "Katalog przedmiotów jest niedostępny w tej sesji"
        }
        "Loot Value Source" => "Źródło wartości łupu",
        "NPC Buy Value" => "Cena skupu NPC",
        "Market Average Value" => "Średnia cena rynkowa",
        "Manage Containers" => "Pojemniki na łup",
        "Please select an item from the list to see its details here." => {
            "Wybierz przedmiot z listy, aby zobaczyć jego szczegóły."
        }
        "Basic Item Details" => "Szczegóły przedmiotu",
        "Status: Loading, please wait..." => "Wczytywanie, proszę czekać…",
        "Sell To" => "Sprzedaj",
        "Buy From" => "Kup od",
        "gold" => "szt. złota",
        "this merchant" => "ten kupiec",
        "Average Market Value" => "Średnia wartość rynkowa",
        "Own Value" => "Własna wartość",
        "Resulting Value" => "Wartość wynikowa",
        "Track drops of this item" => "Śledź łup tego przedmiotu",
        "Skip when Quick Selling" => "Pomiń przy szybkiej sprzedaży",
        "Skip when Quick Looting" => "Pomiń przy szybkim zbieraniu",
        "Loot when Quick Looting" => "Zbieraj przy szybkim zbieraniu",
        "Dropped by" => "Wypada z",
        "Attack" => "Atak",
        "Defence" => "Obrona",
        "Armor" => "Pancerz",
        "Weight" => "Waga",
        "Capacity" => "Pojemność",
        "Body Position" => "Miejsce wyposażenia",
        "Classification" => "Klasyfikacja",
        "Required Level" => "Wymagany poziom",
        "Required Magic Level" => "Wymagany poziom magiczny",
        "Professions" => "Profesje",
        "Range" => "Zasięg",
        "Description" => "Opis",
        "Weapon Type" => "Rodzaj broni",
        "Imbuement Slots" => "Miejsca na wzmocnienia",
        "Charges" => "Ładunki",
        _ => key,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use oteryn_client_ui::localization::with_language;
    #[test]
    fn polish_names_the_facts_and_keeps_what_it_does_not_know() {
        with_language(Language::Pl, || {
            assert_eq!(caption("Dropped by"), "Wypada z");
            assert_eq!(caption("Perfect Shot"), "Perfect Shot");
        });
        with_language(Language::En, || {
            assert_eq!(caption("Dropped by"), "Dropped by");
        });
    }
}
