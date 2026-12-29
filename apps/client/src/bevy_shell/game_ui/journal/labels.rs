//! Translate fixed journal chrome only. Quest titles and story text come from the server.
pub(super) fn polish() -> bool {
    use oteryn_client_ui::localization::{Language, current};
    current() == Language::Pl
}

pub(super) fn caption(label: &str) -> &str {
    if !polish() {
        return label;
    }
    match label {
        "Quest Log" => "Dziennik zadań",
        "Spellbook — Magical Archive" => "Księga zaklęć — Archiwum magii",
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
        "Quest number ascending" => "Numer rosnąco",
        "Quest number descending" => "Numer malejąco",
        "Active first" => "Najpierw aktywne",
        "Completed first" => "Najpierw ukończone",
        "Quest name A–Z" => "Nazwa A–Z",
        "Quest name Z–A" => "Nazwa Z–A",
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
        "Quest tracker" => "Śledzenie zadań",
        "Show hidden quests" => "Pokaż ukryte",
        "No tracked missions match these filters" => "Brak śledzonych misji pasujących do filtrów",
        "No tracked quests match these filters" => "Brak śledzonych zadań pasujących do filtrów",
        "Search is too long." => "Tekst wyszukiwania jest za długi.",
        "No tracked entries" => "Brak śledzonych wpisów",
        "My vocation" => "Moja profesja",
        "Any vocation" => "Dowolna profesja",
        "All accounts" => "Wszystkie konta",
        "Free spells" => "Zaklęcia darmowe",
        "Premium spells" => "Zaklęcia premium",
        "Only castable level" => "Dostępne na moim poziomie",
        "Any recovery category" => "Wszystkie grupy odnowienia",
        "Learned only: on" => "Tylko poznane: tak",
        "Learned only: off" => "Tylko poznane: nie",
        "Level range (0 = any)" => "Zakres poziomów (0 = dowolny)",
        "Maximum level (blank = any)" => "Poziom maksymalny (puste = dowolny)",
        "Loading spells; the last confirmed page is retained." => {
            "Wczytywanie zaklęć. Wyświetlam ostatnią potwierdzoną stronę."
        }
        "No spellbook page received." => "Nie otrzymano jeszcze strony księgi zaklęć.",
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

pub(super) fn summary(panel: &oteryn_client_ui::quest_log::QuestPanel) -> String {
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

pub(super) fn yes_no(flag: bool) -> &'static str {
    if flag { "tak" } else { "nie" }
}

pub(super) fn spell_info(info: &oteryn_client_ui::server_info::SpellInfo) -> String {
    if !polish() {
        return oteryn_client_ui::server_info::spell_text(info);
    }
    use std::fmt::Write;
    let mut text = format!(
        "\n{}\nBazowy czas odnowienia: {} ms",
        info.description.as_deref().unwrap_or("Brak opisu."),
        info.cooldown_ms
    );
    for (group, duration) in &info.group_cooldowns_ms {
        let _ = write!(text, "\nCzas odnowienia grupy {group}: {duration} ms");
    }
    text
}

pub(super) fn spell_detail(
    book: &crate::play::feature_0287_actor_spell_catalog::view::SpellbookState,
    selected: Option<(
        usize,
        &oteryn_client_runtime::spell_catalog::spellbook_details::DetailedSpell,
    )>,
    status: &str,
) -> String {
    use crate::play::feature_0287_actor_spell_catalog::view::{
        SPELLBOOK_GROUPS, SPELLBOOK_VOCATIONS,
    };
    use std::fmt::Write;
    if !polish() {
        return book.text(selected.map_or(0, |(row, _)| row));
    }
    let mut text = status.to_owned();
    if book.pending.is_some() && !book.feedback.is_empty() {
        let _ = write!(text, "\n{}", caption(&book.feedback));
    }
    if book.page.is_some() && book.confirmed_filter.as_ref() != Some(&book.filter) {
        text.push_str("\nWyniki dotyczą poprzednich filtrów.");
    }
    let Some((_, entry)) = selected else {
        return text;
    };
    let spell = &entry.spell;
    if let Some(info) = book.info.get(&spell.cast_index) {
        text.push_str(&spell_info(info));
    }
    let groups = spell
        .cooldown_groups
        .iter()
        .map(|&g| {
            usize::try_from(g)
                .ok()
                .and_then(|i| SPELLBOOK_GROUPS.get(i))
                .map_or("Inna grupa", |label| caption(label))
        })
        .collect::<Vec<_>>()
        .join(", ");
    let vocations = SPELLBOOK_VOCATIONS
        .iter()
        .skip(1)
        .enumerate()
        .filter(|&(i, _)| entry.vocations & (1 << i) != 0)
        .map(|(_, label)| caption(label))
        .collect::<Vec<_>>()
        .join(", ");
    let _ = write!(
        text,
        "\n\n{} / {}\nPoziom {} · Mana {}{} · Dusza {} · Poziom magii runy {}\nWymaga premium: {} · Poznane: {} · Dostępne: {}\nGrupy odnowienia: {}\nProfesje: {}\nSprawdź cel i czas odnowienia przed rzuceniem zaklęcia.",
        spell.name,
        spell.words,
        spell.level,
        spell.mana,
        if spell.mana_percent { "%" } else { "" },
        spell.soul,
        entry.magic_level,
        yes_no(entry.premium),
        yes_no(spell.learned),
        yes_no(spell.available),
        groups,
        vocations
    );
    text
}
