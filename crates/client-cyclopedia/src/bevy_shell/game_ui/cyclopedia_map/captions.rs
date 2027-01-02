//! The texts of the Map tab. The names of areas and marks stay as they are.
use super::*;

pub(super) fn caption(en: &'static str) -> &'static str {
    if current() != Language::Pl {
        return oteryn_client_ui::localization::translate(current(), en);
    }
    match en {
        "Display" => "Widok",
        "Filter Marks" => "Filtr znaczników",
        "Show All" => "Pokaż wszystkie",
        "Views" => "Rodzaj mapy",
        "Surface View" => "Widok terenu",
        "Map View" => "Widok mapy",
        "Level separator" => "Widoczność pięter",
        "Navigation" => "Nawigacja",
        "Exploration" => "Eksploracja",
        "Quest marks" => "Znaki zadań",
        "Own quest marks" => "Własne znaki zadań",
        "NPCs you have met" => "Spotkani NPC",
        "Houses" => "Domy",
        "All regions" => "Wszystkie regiony",
        "All subareas" => "Wszystkie podobszary",
        "Show every area" => "Pokaż wszystkie obszary",
        "Points of interest" => "Punkty zainteresowania",
        "Point of interest" => "Punkt zainteresowania",
        "Area explored" => "Zbadany obszar",
        "Gold pool" => "Pula złota",
        "Discovered" => "Odkryty",
        "Improved" => "Ulepszony",
        "yes" => "tak",
        "no" => "nie",
        "Discovery speed" => "Szybkość odkrywania",
        "Status" => "Stan",
        "Start" => "Zacznij",
        "Find POI" => "Znajdź punkt",
        "Reset POIs" => "Zresetuj",
        "Donate" => "Przekaż złoto",
        "Raid Warnings" => "Najazdy",
        "gold" => "złota",
        "Raids" => "Najazdy",
        _ => feedback(en),
    }
}

/// The answers and refusals of the client and the server.
pub(super) fn feedback(text: &str) -> &str {
    if current() != Language::Pl {
        return text;
    }
    match text {
        "Unavailable in this session" => "Niedostępne w tej sesji",
        "The server refused the raid warning query" => "Serwer odrzucił zapytanie o najazdy",
        "Invalid raid warning reply" => "Nieprawidłowa odpowiedź o najazdach",
        "No active raid warnings" => "Brak ostrzeżeń o najazdach",
        "Atlas unavailable in this scope" => "Atlas jest tu niedostępny",
        "Invalid atlas selection" => "Nieprawidłowy wybór w atlasie",
        "Invalid atlas reply" | "Mismatched atlas reply" => "Nieprawidłowa odpowiedź atlasu",
        "Invalid atlas continuation" | "Stale atlas cursor" => {
            "Atlas się zmienił, wybierz obszar jeszcze raz"
        }
        "No mapped footprint on this floor" => "Na tym piętrze nie ma mapy obszaru",
        "Atlas geometry limit exceeded" => "Przekroczono limit rozmiaru mapy",
        "Exploration unavailable at the current position" => "Eksploracja jest tu niedostępna",
        "You moved. Donate again for the area you are in" => {
            "To już inne miejsce. Przekaż złoto ponownie dla obecnego obszaru"
        }
        "Enter donation gold (1-10000000)" => "Podaj, ile złota przekazujesz (1–10 000 000)",
        "Set the asset directory to load the world map" => {
            "Wskaż katalog zasobów, aby wczytać mapę świata"
        }
        "The map files could not be read" => "Nie udało się odczytać plików mapy",
        "No map artwork for this area and floor" => "Brak mapy tego obszaru na wybranym piętrze",
        _ => text,
    }
}
