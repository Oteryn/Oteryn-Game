use super::*;
use crate::bevy_shell::ui::sheet;

pub(super) fn caption(binding: &PreferenceBinding) -> String {
    if polish() {
        if let Some(slot) = binding
            .id
            .strip_prefix("local-spell-action-bar-spell-")
            .and_then(|n| n.parse::<usize>().ok())
            .and_then(|n| n.checked_sub(1))
        {
            return format!("Pasek {}, pole {}", slot / 50 + 1, slot % 50 + 1);
        }
        let name = match binding.id {
            "0003-npc-service-open" => "Usługi NPC",
            "0007-chat-default-channel" => "Domyślny kanał czatu",
            "0007-chat-keybindings" => "Skróty czatu",
            "0007-chat-temporary-on" => "Włącz czat",
            "0008-achievement-notices-open" => "Powiadomienia o osiągnięciach",
            "0009-highscores-open" => "Ranking",
            "0010-analyser-open" => "Analizator",
            "0013-paced-movement-keypad-east" => "Idź na wschód (klawiatura numeryczna)",
            "0013-paced-movement-keypad-north" => "Idź na północ (klawiatura numeryczna)",
            "0013-paced-movement-keypad-south" => "Idź na południe (klawiatura numeryczna)",
            "0013-paced-movement-keypad-west" => "Idź na zachód (klawiatura numeryczna)",
            "0013-paced-movement-move-east" => "Idź na wschód",
            "0013-paced-movement-move-north" => "Idź na północ",
            "0013-paced-movement-move-south" => "Idź na południe",
            "0013-paced-movement-move-west" => "Idź na zachód",
            "0014-container-tree-ground-open" => "Otwórz pojemnik na ziemi",
            "0016-quest-log-open" => "Dziennik zadań",
            "0016-quest-log-tracker-open" => "Śledzenie zadań",
            "0017-battle-toggle" => "Pokaż lub ukryj listę walki",
            "0021-logout-logout-l" => "Wyloguj się (L)",
            "0021-logout-logout-q" => "Wyloguj się (Q)",
            "0025-appearance-open" => "Wygląd postaci",
            "0031-tutorial-notices-open" => "Wskazówki samouczka",
            "0037-depot-open" => "Depozyt",
            "0039-timed-item-open" => "Przedmioty czasowe",
            "0040-guild-open" => "Gildia",
            "0042-party-open" => "Drużyna",
            "0043-vip-open" => "Lista VIP",
            "0053-world-event-open" => "Wydarzenie światowe",
            "0054-training-open" => "Trening",
            "0055-guild-bank-open" => "Bank gildii",
            "0057-cyclopedia-map-open" => "Mapa encyklopedii",
            "0059-house-move-out-open" => "Wyprowadzka z domu",
            "0060-player-trade-open" => "Handel z graczem",
            "0062-stash-open" => "Skrytka",
            "0063-coin-market-open" => "Rynek monet",
            "0063-market-open" => "Rynek",
            "0067-bestiary-charm-progression-open" => "Postęp talizmanów bestiariusza",
            "0068-imbue-open" => "Nasycanie przedmiotów",
            "0068-imbue-tracker-open" => "Śledzenie nasyceń",
            "0072-task-board-open" => "Tablica zadań",
            "0072-task-board-soulseals" => "Pieczęcie dusz",
            "0076-player-report-open" => "Zgłoś gracza",
            "0086-house-transfer-open" => "Przekazanie domu",
            "0087-pvp-expert-open" => "Zaawansowane ustawienia PvP",
            "0097-character-info-open" => "Informacje o postaci",
            "0097-character-info-titles-open" => "Tytuły postaci",
            "0098-quick-loot-nearby" => "Zbierz pobliskie łupy",
            "0098-quick-loot-open" => "Szybkie zbieranie łupów",
            "0099-guildhall-open" => "Siedziba gildii",
            "0103-guild-war-open" => "Wojna gildii",
            "0115-mail-open" => "Poczta",
            "0117-boss-encounter-cooldowns-open" => "Czas odnowienia walk z bossami",
            "0117-boss-encounter-open" => "Walki z bossami",
            "0132-inspection-open" => "Inspekcja",
            "0134-party-skull-open" => "Oznaczenia czaszek w drużynie",
            "0140-prey-open" => "Polowanie",
            "0146-container-sort-open" => "Sortowanie pojemników",
            "0147-exiva-settings-open" => "Ustawienia Exiva",
            "0148-wheel-allocation-open" => "Rozdzielanie punktów koła",
            "0149-raid-schedule-open" => "Harmonogram najazdów",
            "0150-house-podium-open" => "Podium w domu",
            "0151-daily-boost-open" => "Dzienna premia",
            "0152-item-forge-open" => "Kuźnia",
            "0153-depot-search-open" => "Wyszukaj w depozycie",
            "0154-store-open" => "Sklep",
            "0165-hireling-open" => "Najemnik",
            "0168-animus-mastery-open" => "Mistrzostwo Animus",
            "0170-arena-open" => "Arena",
            "0179-hotkey-equip-open" => "Zakładanie przedmiotów skrótem",
            "0182-daily-reward-open" => "Codzienna nagroda",
            "0195-weapon-proficiency-open" => "Biegłość w posługiwaniu się bronią",
            "0197-cyclopedia-tracker-open" => "Śledzenie w encyklopedii",
            "0199-blessings-open" => "Błogosławieństwa",
            "0199-cyclopedia-character-open" => "Postać w encyklopedii",
            "0207-house-furniture-wrap-open" => "Pakowanie mebli",
            "0224-boss-rewards-open" => "Nagrody za bossów",
            "0225-boss-difficulty-open" => "Poziom trudności bossa",
            "0230-browse-field-open" => "Przeglądaj pole",
            "0232-team-finder-members-open" => "Wyszukiwarka członków drużyny",
            "0233-player-typing-open" => "Wskaźnik pisania",
            "0240-chat-party-room-open" => "Czat drużynowy",
            "0258-vip-presence-open" => "Status VIP",
            "0259-chat-public-channels-open" => "Kanały publiczne",
            "0274-loyalty-skills-open" => "Umiejętności lojalnościowe",
            "0276-condition-status-open" => "Stany postaci",
            "0277-rest-status-open" => "Stan wypoczynku",
            "0278-battle-instinct-status-open" => "Instynkt bojowy",
            "0279-skill-progress-open" => "Postęp umiejętności",
            "0280-party-effects-open" => "Efekty drużyny",
            "0285-store-purchase-history-open" => "Historia zakupów",
            "0287-actor-spell-catalog-open" => "Katalog zaklęć",
            "0287-actor-spell-catalog-toggle" => "Pokaż lub ukryj katalog zaklęć",
            "0290-cast-control-open" => "Sterowanie transmisją",
            "0291-cast-chat-open" => "Czat transmisji",
            "0330-staff-tools-open" => "Narzędzia administracji",
            "0371-diagonal-movement-move-northeast" => "Idź na północny wschód",
            "0371-diagonal-movement-move-northwest" => "Idź na północny zachód",
            "0371-diagonal-movement-move-southeast" => "Idź na południowy wschód",
            "0371-diagonal-movement-move-southwest" => "Idź na południowy zachód",
            "0381-potion-durations-open" => "Czas działania mikstur",
            "0384-mechanics-status-open" => "Stan mechanik gry",
            "0445-house-furniture-rotation-open" => "Obracanie mebli",
            "local-account-achievements-keybindings" => "Osiągnięcia konta",
            "local-minimap-create-mark" => "Dodaj znacznik na minimapie",
            "local-minimap-editor-open" => "Edytor minimapy",
            "local-reference-preferences-open" => "Opcje",
            "local-spell-action-bar-open" => "Pasek zaklęć",
            "audio-mute" => "Wycisz dźwięk",
            "audio-up" => "Zwiększ głośność",
            "audio-down" => "Zmniejsz głośność",
            "utility-toggle-creature-huds" => "Pokaż lub ukryj nazwy i paski życia stworzeń",
            "utility-toggle-fps-lag-indicator" => "Pokaż lub ukryj wskaźnik FPS i opóźnienia",
            "utility-toggle-diagnostics-overlay" => "Pokaż lub ukryj diagnostykę",
            "utility-toggle-sound" => "Włącz lub wyłącz dźwięk",
            "utility-toggle-fullscreen" => "Pełny ekran lub okno",
            "utility-next-hotkey-preset" => "Następny zestaw skrótów",
            "utility-clear-oldest-message" => "Usuń najstarszą wiadomość czatu",
            "utility-show-ignore-list" => "Pokaż listy ignorowanych i zaufanych",
            "utility-toggle-server-messages" => "Pokaż lub ukryj komunikaty serwera",
            "utility-change-character" => "Zmień postać",
            "utility-bug-report" => "Zgłoś błąd",
            "utility-quick-loot-area" => "Zbierz łupy wokół postaci",
            "utility-close-current-channel" => "Zamknij bieżący kanał",
            "utility-next-channel" => "Następny kanał",
            "utility-open-channel-list" => "Lista kanałów",
            "utility-open-help-channel" => "Kanał pomocy",
            "utility-previous-channel" => "Poprzedni kanał",
            "utility-toggle-lens-help" => "Pokaż lub ukryj pomoc",
            "utility-show-prey" => "Okno polowania",
            "utility-toggle-vip-widget" => "Pokaż lub ukryj listę VIP",
            "utility-toggle-skills-widget" => "Pokaż lub ukryj umiejętności",
            "utility-show-options-hotkeys" => "Opcje skrótów",
            "utility-toggle-manual-sort-mode" => "Ręczne sortowanie pojemników",
            _ => return binding.label(),
        };
        return name.into();
    }
    if on_action_bar_page(binding.id) {
        return binding.label();
    }
    english(binding.id)
}

/// The name of an action from its id: "0154-store-open" is "Open Store".
fn english(id: &str) -> String {
    let raw = id
        .split_once('-')
        .filter(|(number, _)| number.chars().all(|c| c.is_ascii_digit()))
        .map_or(id, |(_, name)| name);
    let raw = raw
        .strip_prefix("utility-")
        .or_else(|| raw.strip_prefix("local-"))
        .unwrap_or(raw);
    let words = |text: &str| {
        text.split('-')
            .map(|word| match word {
                "npc" | "vip" | "pvp" | "fps" | "hud" => word.to_uppercase(),
                "huds" => "HUDs".into(),
                _ => {
                    let mut letters = word.chars();
                    letters.next().map_or_else(String::new, |first| {
                        first.to_uppercase().chain(letters).collect()
                    })
                }
            })
            .collect::<Vec<_>>()
            .join(" ")
    };
    if let Some(way) = raw.strip_prefix("paced-movement-keypad-") {
        return format!("Go {} (Keypad)", words(way));
    }
    if let Some(way) = raw
        .strip_prefix("paced-movement-move-")
        .or_else(|| raw.strip_prefix("diagonal-movement-move-"))
    {
        return format!("Go {}", words(way));
    }
    for (end, verb) in [("-open", "Open"), ("-toggle", "Show/Hide")] {
        if let Some(name) = raw.strip_suffix(end) {
            return format!("{verb} {}", words(name));
        }
    }
    words(raw)
}

#[test]
fn the_actions_have_names_for_the_player() {
    for (id, name) in [
        ("0003-npc-service-open", "Open NPC Service"),
        ("0007-chat-default-channel", "Chat Default Channel"),
        ("0013-paced-movement-keypad-east", "Go East (Keypad)"),
        ("0371-diagonal-movement-move-northeast", "Go Northeast"),
        ("0017-battle-toggle", "Show/Hide Battle"),
        ("utility-show-prey", "Show Prey"),
        ("local-minimap-create-mark", "Minimap Create Mark"),
    ] {
        assert_eq!(english(id), name);
    }
}

fn row(commands: &mut Commands, parent: Entity, fill: Color) -> Entity {
    commands
        .spawn((
            sheet::named("hotkeys.row"),
            BackgroundColor(fill),
            ChildOf(parent),
        ))
        .id()
}

fn cells(
    commands: &mut Commands,
    parent: Entity,
    skins: &Skins,
    values: [&str; 3],
    highlight: bool,
) {
    for (value, width) in values.into_iter().zip([46., 27., 27.]) {
        let color = if value.is_empty() {
            Color::srgb_u8(132, 132, 132)
        } else if highlight {
            Color::srgb_u8(249, 231, 184)
        } else {
            source::TEXT_COLOR
        };
        commands
            .spawn((
                source::text(
                    if value.is_empty() { "—" } else { value },
                    source::font(skins.font.clone(), false),
                ),
                sheet::styled(
                    "hotkeys.cell",
                    Node {
                        width: percent(width),
                        ..default()
                    },
                ),
                ChildOf(parent),
            ))
            .try_insert((TextLayout::default(), TextColor(color)));
    }
}

pub(super) fn build(
    commands: &mut Commands,
    parent: Entity,
    skins: &Skins,
    draft: &ReferencePreferences,
    bindings: &[PreferenceBinding],
    selected: Option<&str>,
) {
    let panel = commands
        .spawn((
            source::frame(skins.inset.clone(), [1.; 4]),
            sheet::named("hotkeys.table"),
            ChildOf(parent),
        ))
        .id();
    let header = row(commands, panel, Color::srgb_u8(63, 60, 55));
    cells(
        commands,
        header,
        skins,
        [
            localized("Action", "Akcja"),
            localized("First Key", "Pierwszy klawisz"),
            localized("Second Key", "Drugi klawisz"),
        ],
        true,
    );
    let area = commands
        .spawn((sheet::named("hotkeys.rows_area"), ChildOf(panel)))
        .id();
    let list = commands
        .spawn((
            bevy::ui_widgets::ScrollArea,
            sheet::named("hotkeys.rows"),
            ChildOf(area),
        ))
        .id();
    crate::bevy_shell::game_ui::parts::scrollbar(commands, area, list);
    for (index, binding) in bindings.iter().enumerate() {
        let picked = selected == Some(binding.id);
        let fill = if picked {
            Color::srgb_u8(74, 85, 101)
        } else if index % 2 == 0 {
            Color::srgb_u8(34, 34, 34)
        } else {
            Color::srgb_u8(42, 42, 42)
        };
        let button = row(commands, list, fill);
        let label = caption(binding);
        let first = draft.binding_chord(binding);
        let second = draft.binding_secondary(binding).unwrap_or_default();
        commands
            .entity(button)
            .try_insert((
                bevy::ui_widgets::Button,
                bevy::input_focus::tab_navigation::TabIndex(0),
                Name::new(format!("hotkeys.binding.{}", binding.id)),
                SearchLabel(format!("{label}\n{first}\n{second}").to_lowercase()),
                Action::Pick(binding.id),
            ))
            .observe(activate);
        if picked {
            commands.entity(button).try_insert(bevy::ui::Checked);
        }
        cells(commands, button, skins, [&label, first, second], picked);
    }
}
