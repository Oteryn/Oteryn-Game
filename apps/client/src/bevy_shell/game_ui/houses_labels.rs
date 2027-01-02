//! House window labels and localized presentation of confirmed catalogue rows.
use super::*;
use oteryn_client_ui::house::{self, HouseOrder};
use std::fmt::Write;

pub(super) fn polish() -> bool {
    oteryn_client_ui::localization::current() == oteryn_client_ui::localization::Language::Pl
}

pub(super) fn label_for(en: &'static str) -> &'static str {
    if !polish() {
        return oteryn_client_ui::localization::tr(en);
    }
    match en {
        "World UUID" => "UUID świata",
        "Town key" => "Identyfikator miasta",
        "House row (1 onwards)" => "Numer pozycji na liście (od 1)",
        "Maximum auction bid / transfer price (gold)" => {
            "Maksymalna oferta lub cena przekazania (w złocie)"
        }
        "Enter one character name or UUID per line." => {
            "Wpisz jedną nazwę postaci lub UUID w każdym wierszu."
        }
        "Door: x y floor / transfer date: YYYY-MM-DD HH:MM:SS UTC" => {
            "Drzwi (x y piętro) lub data przekazania (RRRR-MM-DD GG:MM:SS UTC)"
        }
        "Type CONFIRM for changes" => "Aby zatwierdzić zmiany, wpisz CONFIRM",
        "Guild access list" => "Lista dostępu gildii",
        "Query" => "Wyszukaj",
        "Next" => "Następna strona",
        "Guildhalls" => "Siedziby gildii",
        "Houses and flats" => "Domy i mieszkania",
        "All buildings" => "Wszystkie budynki",
        "Rented" => "Wynajęte",
        "Auctioned" => "Na aukcji",
        "All statuses" => "Wszystkie stany",
        "Sort by name" => "Według nazwy",
        "Sort by area" => "Według powierzchni",
        "Sort by auction end" => "Według końca aukcji",
        "Catalogue order" => "Kolejność katalogu",
        "Bid" => "Licytuj",
        "Show entrance map" => "Mapa wejść",
        "Owned / incoming" => "Moje domy i oferty",
        "Previous owned" => "Poprzednie domy",
        "Next owned" => "Następne domy",
        "Review move-out" => "Zaplanuj wyprowadzkę",
        "Review cancel move-out" => "Anuluj wyprowadzkę",
        "Review transfer" => "Zaplanuj przekazanie",
        "Review cancel transfer" => "Anuluj przekazanie",
        "Review accept transfer" => "Przyjmij ofertę",
        "Review reject transfer" => "Odrzuć ofertę",
        "Confirm reviewed action" => "Potwierdź operację",
        "Cancel review" => "Wróć bez zmian",
        "Load guests" => "Wczytaj gości",
        "Load subowners" => "Wczytaj współwłaścicieli",
        "Load door" => "Wczytaj dostęp do drzwi",
        "Save guests" => "Zapisz gości",
        "Save subowners" => "Zapisz współwłaścicieli",
        "Save door members" => "Zapisz dostęp graczy",
        "Save door guilds" => "Zapisz dostęp gildii",
        "Save guild guests" => "Zapisz gości z gildii",
        "Save guild subowners" => "Zapisz współwłaścicieli z gildii",
        "Close" => "Zamknij",
        "Close map" => "Zamknij mapę",
        "House ownership is unavailable in this session" => {
            "Zarządzanie domami jest niedostępne w tej sesji."
        }
        "Select an ownership row" => "Wybierz pozycję z listy swoich domów.",
        "Select a house shown by the current filters" => {
            "Wybierz dom widoczny po zastosowaniu filtrów."
        }
        _ => oteryn_client_ui::localization::tr(en),
    }
}

pub(super) fn catalogue(
    model: &Panel,
    guildhalls: Option<bool>,
    rented: Option<bool>,
    order: Option<HouseOrder>,
) -> String {
    if !polish() {
        return house::browser_text(model, guildhalls, rented, order);
    }
    let mut rows: Vec<_> = model
        .page
        .rows
        .iter()
        .enumerate()
        .filter(|(_, r)| house::matches_filters(r, guildhalls, rented))
        .collect();
    match order {
        Some(HouseOrder::Name) => {
            rows.sort_by(|(_, a), (_, b)| a.name.cmp(&b.name).then_with(|| a.house.cmp(&b.house)))
        }
        Some(HouseOrder::Area) => rows.sort_by_key(|(_, r)| r.size),
        None => {}
    }
    let mut out = format!("Domy\n{}\n", model.feedback);
    if model.auction_order {
        out.push_str("Kolejność według końca aukcji\n");
    }
    if rows.is_empty() {
        out.push_str("Brak wyników. Sprawdź filtry, wybierz miasto i kliknij „Wyszukaj”.\n");
    }
    for (i, r) in rows {
        let kind = match r.kind {
            2 => "sklep",
            3 => "siedziba gildii",
            _ => "dom",
        };
        let owner = if r.owned {
            "należy do Ciebie"
        } else {
            "nie należy do Ciebie"
        };
        let _ = writeln!(out, "{}. {} [{} · {}]", i + 1, r.house, kind, owner);
        let _ = writeln!(out, "{} · {} m² · łóżka {}", r.name, r.size, r.beds);
        if let Some((x, y, z)) = r.entrance {
            let _ = writeln!(out, "Wejście {x}, {y}, {z}");
        }
        let _ = writeln!(out, "Czynsz {} · cena {} szt. złota", r.rent, r.price);
        if let Some(end) = r.ends {
            let time = i64::try_from(end)
                .map(house::format_ownership_date)
                .unwrap_or_else(|_| end.to_string());
            let _ = writeln!(out, "Koniec aukcji {time}");
        }
        if let Some(max) = r.maximum {
            let _ = writeln!(out, "Twoja maksymalna oferta {max} szt. złota");
        }
        if let Some(notice) = r.notice {
            let _ = writeln!(out, "Powiadomienie {notice}");
        }
    }
    out.push_str(if model.page.cursor.is_some() {
        "Dostępna następna strona"
    } else {
        "Koniec katalogu"
    });
    out
}

pub(super) fn ownership(model: &house::sale::OwnershipPanel) -> String {
    if !polish() {
        return house::ownership_text(model);
    }
    let mut out = String::new();
    if let Some(r) = model.row() {
        let recipient = if r.recipient.is_empty() {
            "Brak oferty"
        } else {
            r.recipient.as_str()
        };
        let _ = writeln!(
            out,
            "{}\nWłaściciel {}\nOdbiorca {}\nCena {} · czynsz {} · łącznie {} szt. złota",
            r.name,
            r.owner,
            recipient,
            r.price,
            r.rent,
            r.price + r.rent
        );
        if r.due_at_unix_ms > 0 {
            let _ = writeln!(
                out,
                "Termin {}",
                house::format_ownership_date(r.due_at_unix_ms)
            );
        }
        out.push_str(match r.transfer_state {
            1 => "Oferta wysłana. Złoto nie zostało jeszcze zarezerwowane.\n",
            2 => "Oferta przyjęta. Zarezerwowano cenę i czynsz.\n",
            _ => "",
        });
        if r.move_out_state != 0 {
            out.push_str("Wyprowadzka jest zaplanowana lub w toku.\n");
        }
    } else {
        out.push_str("Wybierz „Moje domy i oferty”, aby wczytać listę.\n");
    }
    out.push_str("Odbiorca musi mieć profesję i uprawnienia Premium. Aktywna licytacja lub inny dom na tym koncie w tym samym świecie blokuje przyjęcie oferty. Przenośne przedmioty trafią do skrzynki w depozycie, a przypisane wrócą do właścicieli. Nabywca otrzyma pusty dom.\n");
    out.push_str(&model.feedback);
    out
}
#[cfg(test)]
#[test]
fn polish_catalogue_and_controls_keep_confirmation_token_and_empty_page_hint() {
    oteryn_client_ui::localization::with_language(
        oteryn_client_ui::localization::Language::Pl,
        || {
            assert_eq!(label_for("Review transfer"), "Zaplanuj przekazanie");
            assert!(label_for("Type CONFIRM for changes").contains("CONFIRM"));
            let text = catalogue(&Panel::default(), None, None, None);
            assert!(text.contains("Wyszukaj"));
            assert!(text.ends_with("Koniec katalogu"));
        },
    );
}
