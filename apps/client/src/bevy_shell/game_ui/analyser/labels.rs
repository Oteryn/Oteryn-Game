//! Translation keys here are fixed UI strings, never player or report text.
use super::*;

#[derive(Component)]
pub(super) struct Label(pub &'static str);

pub(super) fn polish() -> bool {
    oteryn_client_ui::localization::current() == oteryn_client_ui::localization::Language::Pl
}

pub(super) fn translate(key: &'static str) -> &'static str {
    if polish() { pl(key) } else { key }
}

fn pl(key: &'static str) -> &'static str {
    match key {
        "XP still needed" => "Brakuj\u{105}ce PD",
        "Item number" => "Numer przedmiotu",
        "Unit price" => "Cena za sztuk\u{119}",
        "Paste party hunt log" => "Wklej raport dru\u{17c}yny",
        "Member name" => "Imi\u{119} gracza",
        "Extra supply cost" => "Dodatkowy koszt",
        "Rate target" => "Warto\u{15b}\u{107} docelowa",
        "New report file path" => "\u{15a}cie\u{17c}ka do raportu",
        "Boss name" => "Nazwa bossa",
        "Creature race number" => "Numer gatunku",
        "Kill target" => "Liczba zab\u{f3}jstw",
        "Set XP goal" => "Ustaw cel PD",
        "Set loot value" => "Wyce\u{144} \u{142}up",
        "Set supply cost" => "Ustaw koszt zapas\u{f3}w",
        "Calculate split" => "Podziel \u{142}up",
        "Apply extra cost" => "Dodaj koszt",
        "Exclude member" => "Pomi\u{144} gracza",
        "Include member" => "Uwzgl\u{119}dnij gracza",
        "Copy report" => "Kopiuj raport",
        "Save hunt report" => "Zapisz raport",
        "Export hunt JSON" => "Eksportuj JSON",
        "Send to Loot Splitter" => "Przeka\u{17c} do podzia\u{142}u",
        "Copy settlement instructions" => "Kopiuj rozliczenia",
        "Use market prices" => "Ceny rynkowe",
        "Use leader prices" => "Ceny lidera",
        "NPC mean buy prices" => "\u{15a}rednie ceny skupu",
        "Remove" => "Usu\u{144}",
        "Remove All" => "Usu\u{144} wszystkie",
        "Sort by name" => "Wed\u{142}ug nazwy",
        "Sort by cooldown" => "Wed\u{142}ug czasu",
        "Set kill goal" => "Ustaw cel zab\u{f3}jstw",
        "Remove kill goal" => "Usu\u{144} cel zab\u{f3}jstw",
        "Refresh hunting tasks" => "Od\u{15b}wie\u{17c} zadania",
        "Switch current/session rate" => "Teraz / ca\u{142}a sesja",
        "Reset all-time high" => "Wyzeruj rekord",
        "Refresh party" => "Od\u{15b}wie\u{17c} dru\u{17c}yn\u{119}",
        "Refresh cooldowns" => "Od\u{15b}wie\u{17c} czasy",
        "Next cooldowns" => "Kolejne czasy",
        "Refresh rewards" => "Od\u{15b}wie\u{17c} nagrody",
        "Next rewards" => "Kolejne nagrody",
        "Start new session" => "Zacznij now\u{105} sesj\u{119}",
        "Reset party interval" => "Wyzeruj okres grupy",
        "Reset session" => "Wyzeruj sesj\u{119}",
        "Close" => "Zamknij",
        "DPS gauge" => "Wska\u{17a}nik DPS",
        "DPS graph" => "Wykres DPS",
        "Outgoing damage types" => "Typy obra\u{17c}e\u{144}",
        "HPS gauge" => "Wska\u{17a}nik HPS",
        "HPS graph" => "Wykres HPS",
        "Incoming damage graph" => "Wykres obra\u{17c}e\u{144}",
        "Incoming damage types" => "Rodzaje obra\u{17c}e\u{144}",
        "Incoming damage sources" => "\u{179}r\u{f3}d\u{142}a obra\u{17c}e\u{144}",
        "Loot rate gauge" => "Wska\u{17a}nik \u{142}up\u{f3}w",
        "Loot rate graph" => "Wykres \u{142}up\u{f3}w",
        "Supply rate gauge" => "Wska\u{17a}nik koszt\u{f3}w",
        "Supply rate graph" => "Wykres koszt\u{f3}w",
        "XP rate gauge" => "Wska\u{17a}nik PD",
        "XP rate graph" => "Wykres PD",
        "Raw XP" => "PD bez premii",
        "Set DPS target" => "Ustaw cel DPS",
        "Set HPS target" => "Ustaw cel HPS",
        "Set loot/h target" => "Ustaw cel \u{142}up\u{f3}w/h",
        "Set supply/h target" => "Ustaw cel koszt\u{f3}w/h",
        "Set XP/h target" => "Ustaw cel PD/h",
        "Item number or auto-track unit value" => "Numer lub cena sztuki",
        "Track item" => "\u{15a}led\u{17a} przedmiot",
        "Untrack item" => "Przesta\u{144} \u{15b}ledzi\u{107}",
        "Set auto-track value" => "Ustaw pr\u{f3}g ceny",
        "Remove all tracked items" => "Wyczy\u{15b}\u{107} \u{15b}ledzone",
        "Item Cyclopedia" => "Encyklopedia",
        "Show tracked only" => "Tylko \u{15b}ledzone",
        "Show all drops" => "Wszystkie \u{142}upy",
        "Report" => "Raport",
        "Options" => "Opcje",
        "Saving hunt report" => "Zapisywanie raportu",
        "A hunt report is being saved" => "Trwa zapis raportu",
        "No complete settlement to copy" => "Brak pe\u{142}nego rozliczenia do skopiowania",
        "Report copied" => "Skopiowano raport",
        "Clipboard unavailable" => "Schowek jest niedost\u{119}pny",
        "Hunt report saved" => "Zapisano raport",
        "Choose a new writable file path" => {
            "Wybierz now\u{105} \u{15b}cie\u{17c}k\u{119} z prawem zapisu"
        }
        _ => key,
    }
}

pub(super) fn refresh(mut labels: Query<(&Label, &mut Text)>, mut previous: Local<Option<bool>>) {
    let current = polish();
    if *previous == Some(current) {
        return;
    }
    *previous = Some(current);
    for (key, mut text) in &mut labels {
        let next = translate(key.0);
        if text.0 != next {
            text.0 = next.into();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn all_metric_controls_have_polish_captions() {
        for key in Section::CONTROLS
            .iter()
            .map(|(_, _, key)| *key)
            .chain(Rate::CONTROLS.iter().map(|(_, _, key)| *key))
        {
            assert_ne!(pl(key), key);
        }
        assert_eq!(pl("Set XP goal"), "Ustaw cel PD");
    }
}
