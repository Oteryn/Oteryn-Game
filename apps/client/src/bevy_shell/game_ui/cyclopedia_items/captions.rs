use oteryn_client_ui::{
    analyser::PriceSource,
    localization::{Language, current},
};

pub(super) fn polish() -> bool {
    current() == Language::Pl
}

pub(super) fn caption(key: &str) -> &str {
    if !polish() {
        return key;
    }
    match key {
        "Cyclopedia Items" => "Cyklopedia — Przedmioty",
        "Browse" => "Przeglądaj",
        "Next page" => "Następna strona",
        "Previous category" => "Poprzednia kategoria",
        "Next category" => "Następna kategoria",
        "Item details" => "Szczegóły przedmiotu",
        "Drop sources" => "Źródła łupu",
        "Next drop sources" => "Kolejne źródła łupu",
        "Stop tracking drops" => "Przestań śledzić łup",
        "Track drops" => "Śledź łup",
        "Allow quick selling" => "Włącz szybką sprzedaż",
        "Exclude from quick selling" => "Wyklucz ze szybkiej sprzedaży",
        "Use market average" => "Użyj średniej ceny z rynku",
        "Use merchant buy price" => "Użyj ceny skupu u kupca",
        "Use own value" => "Użyj własnej ceny",
        "Market prices" => "Ceny rynkowe",
        "Hands: all" => "Broń: wszystkie rodzaje",
        "One-handed weapons" => "Broń jednoręczna",
        "Two-handed weapons" => "Broń dwuręczna",
        "Class: all" => "Klasa: wszystkie",
        "Unclassified" => "Bez klasy",
        "Class 1" => "Klasa 1",
        "Class 2" => "Klasa 2",
        "Class 3" => "Klasa 3",
        "Class 4" => "Klasa 4",
        "Own level only" => "Tylko mój poziom",
        "All levels" => "Wszystkie poziomy",
        "Own vocation only" => "Tylko moja profesja",
        "All vocations" => "Wszystkie profesje",
        "Manage loot containers" => "Zarządzaj pojemnikami na łup",
        "Remove from skip list" => "Usuń z listy pomijanych",
        "Add to skip list" => "Dodaj do pomijanych",
        "Remove from accept list" => "Usuń z listy zbieranych",
        "Add to accept list" => "Dodaj do zbieranych",
        "Close" => "Zamknij",
        "Category" => "Kategoria",
        "All" => "Wszystkie",
        "Waiting for the server" => "Oczekiwanie na serwer…",
        "Loot unit value" => "Wartość sztuki łupu",
        "Items — confirmed catalogue templates" => "Przedmioty z katalogu serwera",
        "Browse and search: Ctrl+Alt+Shift+I" => "Przeglądanie i wyszukiwanie: Ctrl+Alt+Shift+I",
        "Selected item details:" => "Szczegóły wybranego przedmiotu:",
        "Creature loot sources for the selected item:" => {
            "Stworzenia, z których wypada ten przedmiot:"
        }
        "No matching creatures on this page." => "Brak pasujących stworzeń na tej stronie.",
        "Next loot sources continues the creature scan." => {
            "Wybierz „Kolejne źródła łupu”, aby kontynuować wyszukiwanie."
        }
        "End of known creature loot sources." => "Koniec listy znanych źródeł łupu.",
        "Next catalogue page available (continues the filtered scan)."
        | "Next catalogue page available" => "Dostępna jest kolejna strona katalogu.",
        "End of catalogue." => "Koniec katalogu.",
        "No items match the selected name and category." => {
            "Brak przedmiotów o tej nazwie w wybranej kategorii."
        }
        "Browse the catalogue to load public item statistics and sources." => {
            "Wybierz „Przeglądaj”, aby pobrać statystyki i źródła przedmiotów."
        }
        "Browse the server catalogue to load item names, categories and sources." => {
            "Katalog serwera zawiera nazwy, kategorie i źródła przedmiotów."
        }
        "More drop sources available" => "Dostępne są kolejne źródła łupu.",
        "Related market offers:" => "Powiązane oferty rynkowe:",
        "Loaded page side: buy" => "Oferty kupna",
        "Loaded page side: sell" => "Oferty sprzedaży",
        "Loaded page side: all" => "Wszystkie oferty",
        _ => key,
    }
}

pub(super) fn unit_price(source: PriceSource, value: u64) -> String {
    if !polish() {
        return format!("Loot unit value: {value} gold ({source:?})");
    }
    let origin = match source {
        PriceSource::Market => "średnia rynkowa",
        PriceSource::Merchant => "cena skupu",
        PriceSource::Own => "własna cena",
    };
    format!("Wartość sztuki łupu: {value} szt. złota ({origin})")
}

pub(super) fn details_text(text: &str) -> String {
    let normalized = text.replace("\r\n", "\n");
    if !polish() {
        return normalized;
    }
    normalized
        .split('\n')
        .map(|line| {
            if let Some(name) = line.strip_prefix("  Dropped by: ") {
                return format!("  Wypada z: {name}");
            }
            for (prefix, verb) in [
                ("Current merchant buys ", "kupuje"),
                ("Current merchant sells ", "sprzedaje"),
            ] {
                if let Some((count, price)) = line
                    .strip_prefix(prefix)
                    .and_then(|s| s.strip_suffix(" gold"))
                    .and_then(|s| s.split_once(" for "))
                {
                    return format!("Kupiec {verb} {count} szt. za {price} szt. złota");
                }
            }
            if let Some((key, value)) = line.strip_prefix("  ").and_then(|s| s.split_once(": ")) {
                let translated = match key {
                    "Attack" => "Atak",
                    "Defense" => "Obrona",
                    "Armor" => "Pancerz",
                    "Weight" => "Waga",
                    "Body Position" => "Miejsce wyposażenia",
                    "Classification" => "Klasyfikacja",
                    "Required Level" => "Wymagany poziom",
                    "Professions" => "Profesje",
                    "Range" => "Zasięg",
                    "Description" => "Opis",
                    _ => key,
                };
                return format!("  {translated}: {value}");
            }
            caption(line).to_owned()
        })
        .collect::<Vec<_>>()
        .join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;
    use oteryn_client_ui::localization::with_language;
    #[test]
    fn polish_labels_preserve_names_and_prices_and_english_text() {
        let details = "  Dropped by: Close\r\n  Attack: 30\r\nCurrent merchant buys 1 for 32 gold";
        with_language(Language::Pl, || {
            assert_eq!(caption("Next drop sources"), "Kolejne źródła łupu");
            assert_eq!(
                details_text(details),
                "  Wypada z: Close\n  Atak: 30\nKupiec kupuje 1 szt. za 32 szt. złota"
            );
            assert!(unit_price(PriceSource::Own, 123).contains("123 szt. złota"));
        });
        with_language(Language::En, || {
            assert_eq!(caption("Close"), "Close");
            assert_eq!(details_text(details), details.replace("\r\n", "\n"));
        });
    }
}
