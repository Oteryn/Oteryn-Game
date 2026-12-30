//! Atlas UI strings. Keep user flags and region names unchanged.
use super::*;

pub(super) fn caption(en: &'static str) -> &'static str {
    if current() != Language::Pl {
        return oteryn_client_ui::localization::translate(current(), en);
    }
    match en {
        "Cyclopedia Map" => "Cyklopedia · Mapa świata",
        "Map view" => "Widok mapy",
        "Surface view" => "Widok terenu",
        "Background floors: 100%" => "Piętra w tle 100%",
        "Background floors: 75%" => "Piętra w tle 75%",
        "Background floors: 50%" => "Piętra w tle 50%",
        "Background floors: 25%" => "Piętra w tle 25%",
        "Background floors: 0%" => "Piętra w tle 0%",
        "Red squares" => "Czerwone kwadraty",
        "Blue squares" => "Niebieskie kwadraty",
        "Green squares" => "Zielone kwadraty",
        "Yellow squares" => "Żółte kwadraty",
        "Quest crosses" => "Znaki zadań",
        "Personal crosses" => "Własne znaki",
        "Show all flags" => "Pokaż wszystkie flagi",
        "Regions" => "Regiony",
        "Previous area" => "Poprzedni obszar",
        "Next area" => "Następny obszar",
        "Subareas" => "Podobszary",
        "Load footprint" => "Wczytaj mapę",
        "Previous floor" => "Poprzednie piętro",
        "Next floor" => "Następne piętro",
        "Previous exploration floor" => "Eksploracja · piętro −",
        "Next exploration floor" => "Eksploracja · piętro +",
        "Previous page" => "Poprzednia strona",
        "Next page" => "Następna strona",
        "Exploration status" => "Stan eksploracji",
        "Start exploration" => "Zacznij eksplorację",
        "Find POI" => "Znajdź punkt",
        "Reset POIs" => "Zresetuj punkty",
        "Donate" => "Przekaż złoto",
        "Region atlas" => "Atlas regionów",
        "Next atlas page" => "Kolejna strona atlasu",
        "Raid warnings" => "Ostrzeżenia o najazdach",
        "Close" => "Zamknij",
        "Donation gold (1-10000000)" => "Ile złota chcesz przekazać? (1–10 000 000)",
        "Unavailable in this session" => "Niedostępne w tej sesji",
        "No active raid warnings" => "Brak ostrzeżeń o najazdach",
        "Raid warnings: orange for areas, red for subareas" => {
            "Najazdy oznaczono pomarańczowym kolorem dla obszarów i czerwonym dla podobszarów."
        }
        "Yellow diamonds: server-visible POIs. Exploration status refers to your current location, independently of the selected area." => {
            "Żółte romby oznaczają widoczne punkty zainteresowania. Stan eksploracji dotyczy miejsca, w którym jesteś, niezależnie od wybranego obszaru."
        }
        _ => oteryn_client_ui::localization::translate(Language::Pl, en),
    }
}

pub(super) fn feedback(text: &str) -> &str {
    if current() != Language::Pl {
        return text;
    }
    match text {
        "The server refused the raid warning query" => "Serwer odrzucił zapytanie o najazdy",
        "Invalid raid warning reply" => "Nieprawidłowa odpowiedź o najazdach",
        "Invalid atlas selection" => "Nieprawidłowy wybór w atlasie",
        "This is already a subarea" => "To już jest podobszar",
        "Choose an area first" => "Najpierw wybierz obszar",
        "End of area list" => "Koniec listy obszarów",
        "Atlas unavailable in this scope" => "Atlas jest tu niedostępny",
        "Invalid atlas request" => "Nieprawidłowe zapytanie atlasu",
        "Invalid atlas reply" | "Mismatched atlas reply" | "Different atlas view returned" => {
            "Nieprawidłowa odpowiedź atlasu"
        }
        "No mapped areas in this group" => "Brak obszarów na mapie tej grupy",
        "Choose an area, then Load map" => "Wybierz obszar i kliknij „Wczytaj mapę”",
        "Invalid atlas continuation" | "Stale atlas cursor" => {
            "Odśwież atlas przed wczytaniem kolejnej strony"
        }
        "No mapped footprint on this floor" => "Na tym piętrze nie ma mapy obszaru",
        "Loading area geometry" => "Wczytywanie mapy obszaru…",
        "Area geometry loaded" => "Wczytano mapę obszaru",
        "Load an area to view its footprint" => "Wczytaj obszar, aby zobaczyć jego zasięg",
        "Atlas updated" => "Zaktualizowano atlas",
        "Atlas geometry limit exceeded" => "Przekroczono limit rozmiaru mapy",
        "Exploration unavailable at the current position" => "Eksploracja jest tu niedostępna",
        "Set the asset directory to load the world map" => {
            "Wskaż katalog zasobów, aby wczytać mapę świata"
        }
        "No map artwork for this area and floor" => "Brak mapy tego obszaru na wybranym piętrze",
        _ => text,
    }
}

pub(super) fn details(panel: &Panel) -> String {
    use std::fmt::Write;
    let a = &panel.geometry;
    let mut out = format!(
        "Atlas świata · piętro {}\n{}\n",
        a.floor,
        feedback(&a.feedback)
    );
    for area in &a.areas {
        let marker = if a.selected == Some(area.id) {
            "> "
        } else {
            ""
        };
        let _ = writeln!(out, "{marker}{} · {}", area.id, area.name);
    }
    let layer = |hidden| if hidden { "ukryte" } else { "widoczne" };
    let _ = writeln!(
        out,
        "Odcinki mapy {}/{} · regiony {} · punkty {}",
        a.runs.len(),
        a.total,
        layer(a.hide_geometry),
        layer(panel.hide_pois)
    );
    if panel.pending {
        out.push_str("Oczekiwanie na odpowiedź serwera…\n");
    }
    if let Some(state) = &panel.map {
        let _ = writeln!(
            out,
            "Bieżąca lokalizacja · znaleziono {}/7 punktów · obszar {}%",
            state.found, state.area_percent
        );
        let _ = writeln!(
            out,
            "Odkrycie {} · pula złota {} · ulepszenie {}",
            if state.discovered { "tak" } else { "nie" },
            state.pool,
            if state.improved { "tak" } else { "nie" }
        );
        let _ = writeln!(
            out,
            "Wersja {} · cykl {} · widoczne punkty {:?}",
            state.revision, state.epoch, state.visible
        );
    } else {
        let _ = writeln!(out, "{}", feedback(&panel.summary));
    }
    if let Some(atlas) = &panel.region_atlas {
        let _ = writeln!(
            out,
            "Atlas regionów · piętro {} · wczytano {} odcinków ({})",
            panel.floor,
            atlas.runs.len(),
            if atlas.next.is_some() {
                "dalsze strony"
            } else {
                "całość"
            }
        );
        // Retain the canonical per-floor list and all server-provided names.
        if let Some((_, areas)) = region_atlas_text(panel).split_once('\n') {
            out.push_str(areas);
        }
    } else {
        out.push_str("Wczytaj atlas regionów, aby przejrzeć obszary.\n");
    }
    out.push_str(feedback(&panel.feedback));
    out
}

pub(super) fn map_heading(panel: &Panel, original: String) -> String {
    if current() != Language::Pl {
        return original;
    }
    let a = &panel.geometry;
    format!(
        "{} · piętro {} · północ u góry · odcinki mapy {}/{}{}",
        a.area().map_or("Wybierz obszar", |area| area.name.as_str()),
        a.floor,
        a.runs.len(),
        a.total,
        if a.bounds.is_none() {
            " · Wczytaj mapę"
        } else {
            ""
        }
    )
}
