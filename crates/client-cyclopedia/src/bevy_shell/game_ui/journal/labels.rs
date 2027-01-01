//! Translate fixed journal chrome only. Quest titles and story text come from the server.
pub(super) fn polish() -> bool {
    use oteryn_client_ui::localization::{Language, current};
    current() == Language::Pl
}

pub fn caption(label: &str) -> &str {
    if !polish() {
        return label;
    }
    match label {
        "Quest Log" => "Dziennik zadań",
        "Spells" => "Zaklęcia",
        "Quest Lines" => "Zadania",
        "Missions" => "Misje",
        "Journal entry" => "Opis misji",
        "Select Spell" => "Wybierz zaklęcie",
        "Remove" => "Usuń",
        "Remove all quests" => "Usuń wszystkie zadania",
        "Remove completed quests" => "Usuń ukończone zadania",
        "Search" => "Szukaj",
        "Quest number ascending" => "Numer rosnąco",
        "Quest number descending" => "Numer malejąco",
        "Active first" => "Nieukończone na górze",
        "Completed first" => "Ukończone na górze",
        "Quest name A–Z" => "Nazwa A–Z",
        "Quest name Z–A" => "Nazwa Z–A",
        "Refresh" => "Odśwież",
        "Show completed: on" => "Ukończone: tak",
        "Show completed: off" => "Ukończone: nie",
        "Pin / unpin selected quest" => "Przypnij / odepnij",
        "Hide / restore selected quest" => "Ukryj / przywróć",
        "Toggle hidden quests" => "Pokaż / ukryj ukryte",
        "Remove completed tracked missions" => "Usuń ukończone misje",
        "Remove completed tracked quests" => "Usuń ukończone zadania",
        "Clear tracker" => "Wyczyść śledzenie",
        "Search quest ID or known mission text" => "Wpisz numer zadania lub fragment opisu misji",
        "Track / Untrack mission" => "Włącz / wyłącz śledzenie misji",
        "Track / Untrack quest" => "Włącz / wyłącz śledzenie zadania",
        "Previous" => "Wstecz",
        "Next" => "Dalej",
        "Close" => "Zamknij",
        "Cast" => "Rzuć",
        " (completed)" => " (ukończono)",
        " (marked for removal)" => " (do usunięcia)",
        " (tracked)" => " (śledzona)",
        "Quest log unavailable in this session." => "Dziennik zadań jest niedostępny w tej sesji.",
        "Select a mission to read its journal entry." => "Wybierz misję, aby przeczytać jej opis.",
        "Select a quest to read its missions." => "Wybierz zadanie, aby zobaczyć jego misje.",
        "Waiting for server confirmation…" => "Oczekiwanie na potwierdzenie serwera…",
        "Applying staged removals…" => "Usuwanie zaznaczonych misji…",
        "Quest tracker" => "Zadania",
        "Show hidden quests" => "Pokaż ukryte",
        "No tracked missions match these filters" => "Brak śledzonych misji pasujących do filtrów",
        "No tracked quests match these filters" => "Brak śledzonych zadań pasujących do filtrów",
        "Search is too long." => "Tekst wyszukiwania jest za długi.",
        "No tracked entries" => "Brak śledzonych wpisów",
        "My vocation" => "Moja profesja",
        "All accounts" => "Wszystkie konta",
        "Free spells" => "Zaklęcia darmowe",
        "Premium spells" => "Zaklęcia premium",
        "All Vocations" => "Wszystkie profesje",
        "All groups" => "Wszystkie grupy",
        "Learned only" => "Tylko poznane",
        "Loading spells…" => "Wczytywanie zaklęć…",
        "Spell / Rune Information" => "Informacje o zaklęciu / runie",
        "select a spell to view detailed information." => {
            "wybierz zaklęcie, aby zobaczyć szczegóły."
        }
        "Vocation" => "Profesja",
        "Group" => "Grupa",
        "Other" => "Inna",
        "Type" => "Rodzaj",
        "Rune" => "Runa",
        "Instant" => "Zaklęcie",
        "Cooldown" => "Odnowienie",
        "Level" => "Poziom",
        "Mana / Soul" => "Mana / Dusza",
        "Magic level" => "Poziom magii",
        "Premium" => "Premium",
        "Learned" => "Poznane",
        "Available now" => "Dostępne teraz",
        "yes" => "tak",
        "no" => "nie",
        "Only castable level" => "Dostępne na moim poziomie",
        "Any recovery category" => "Wszystkie grupy odnowienia",
        "Spell catalogue unavailable in this session." => {
            "Katalog zaklęć jest niedostępny w tej sesji."
        }
        "Check search and maximum level." => "Sprawdź wyszukiwaną frazę i maksymalny poziom.",
        "Offense" => "Atak",
        "Healing" => "Leczenie",
        "Utility" => "Użytkowe",
        "Special" => "Specjalne",
        "Nature bursts" => "Wybuchy natury",
        "Crippling" => "Osłabienie",
        "Focus" => "Skupienie",
        "Heavy beams" => "Silne promienie",
        "Stances" => "Postawy",
        "Finishing strikes" => "Ciosy kończące",
        "Virtues" => "Cnoty",
        "Untrained" => "Bez profesji",
        "Druid" => "Druid",
        "Elder Druid" => "Starszy druid",
        "Sorcerer" => "Mag",
        "Master Sorcerer" => "Mistrz magii",
        "Knight" => "Rycerz",
        "Elite Knight" => "Elitarny rycerz",
        "Paladin" => "Paladyn",
        "Royal Paladin" => "Królewski paladyn",
        "Monk" => "Mnich",
        "Exalted Monk" => "Wzniosły mnich",
        "The session has ended" => "Sesja zakończona",
        "The spellbook query failed; the last confirmed page is retained." => {
            "Nie udało się pobrać zaklęć. Wyświetlam ostatnią potwierdzoną stronę."
        }
        _ => label,
    }
}

pub fn summary(panel: &oteryn_client_ui::quest_log::QuestPanel) -> String {
    use oteryn_client_ui::quest_log::*;
    if polish() {
        format!(
            "Śledzone misje: {}  •  Limit: {} / {} premium",
            panel.state.log.tracked.len(),
            MAX_FREE_TRACKED_MISSIONS,
            MAX_PREMIUM_TRACKED_MISSIONS
        )
    } else {
        mission_tracking_summary(panel)
    }
}

pub(super) fn tracker_text(panel: &oteryn_client_ui::quest_log::QuestPanel) -> String {
    use oteryn_client_ui::quest_log;
    if !polish() {
        return quest_log::tracker_text(panel);
    }
    let mut text = quest_log::tracker_text(panel);
    if panel.state.mission_tracking {
        text = text.replacen(
            &quest_log::mission_tracking_summary(panel),
            &summary(panel),
            1,
        );
    }
    text.lines().map(caption).collect::<Vec<_>>().join("\n")
}

#[cfg(test)]
#[test]
fn journal_server_titles_remain_intact() {
    assert_eq!(caption("The First Dragon"), "The First Dragon");
}
